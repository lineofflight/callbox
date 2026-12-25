//! Default output device playback, resampled to the device rate, with
//! interruption. Speech is queued to one output stream, which stays open
//! while there is more to play and for a short while after, so the
//! sentences of a reply, and replies that follow closely, play back to back
//! without the device reopening between them. Every channel of the device
//! carries the same mono speech.

use crate::audio::resample::resample;
use crate::engine::Output;
use anyhow::{Context, Result, bail};
use common::level::Level;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// How long the stream stays open with nothing to play.
const IDLE: Duration = Duration::from_secs(2);
/// No progress for this long, with audio still to play, is a stalled
/// stream, so a dead device can never hang the speech queue.
const STALL: Duration = Duration::from_secs(1);
/// The frames over which an interrupted chunk falls silent, about 5 ms.
const FADE: usize = 256;
/// Chunks a stream holds queued before more must wait for room.
const QUEUE: usize = 64;

/// Looks up the default output device and its config, failing unless the
/// device's native format is f32. Called to see whether there is one, and
/// whenever a stream opens (the default device can change, e.g. a
/// Bluetooth speaker connects or a monitor is unplugged).
fn default_f32_output() -> Result<(cpal::Device, cpal::SupportedStreamConfig)> {
    let device = host()
        .default_output_device()
        .context("no default output device")?;
    let config = device.default_output_config()?;
    if config.sample_format() != cpal::SampleFormat::F32 {
        bail!("output device {device} is not f32; unsupported in v1");
    }
    Ok((device, config))
}

/// The host speech plays through: on Linux ALSA, though PulseAudio, which
/// listen records through, is the default there. PulseAudio's default
/// buffer holds about 2 s, which an interrupt could not cut short.
fn host() -> cpal::Host {
    #[cfg(target_os = "linux")]
    if let Ok(host) = cpal::host_from_id(cpal::HostId::Alsa) {
        return host;
    }
    cpal::default_host()
}

/// Samples at the stream's rate, queued under generation `since`, to play
/// at `gain`, the user's volume.
struct Chunk {
    since: u64,
    samples: Vec<f32>,
    gain: f32,
}

/// A stream's first error that it cannot play on through, recorded by its
/// error callback for the player's threads to log and act on.
#[derive(Default)]
struct Fault(OnceLock<cpal::Error>);

impl Fault {
    /// Records `err`, unless the stream plays on through it: a route change
    /// it followed, a glitch, or real-time scheduling refused. Allocates
    /// nothing, so it may run on the real-time thread.
    fn report(&self, err: cpal::Error) {
        use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
        if !matches!(err.kind(), DeviceChanged | Xrun | RealtimeDenied) {
            let _ = self.0.set(err);
        }
    }

    fn get(&self) -> Option<&cpal::Error> {
        self.0.get()
    }
}

/// The mean square of the samples it hears, their offset taken out, as
/// `common::level::loudest` reads a buffer. Allocates nothing.
#[derive(Default)]
struct Meter {
    heard: usize,
    sum: f32,
    squares: f32,
}

impl Meter {
    fn hear(&mut self, sample: f32) {
        self.heard += 1;
        self.sum += sample;
        self.squares += sample * sample;
    }

    fn mean_square(&self) -> f32 {
        let n = self.heard.max(1) as f32;
        let mean = self.sum / n;
        (self.squares / n - mean * mean).max(0.0)
    }
}

/// What a stream's callback plays: the chunks queued to it, back to back,
/// and silence when there are none. A chunk queued before an interrupt is
/// dropped, fading out if it was playing. It neither allocates nor frees:
/// its channels are bounded, so preallocated, and each chunk it is done
/// with goes back to the player to free. What it plays is heard in
/// `level`, while a client listens.
struct Feed {
    chunks: Receiver<Chunk>,
    /// Played chunks, handed back to be freed off the real-time thread.
    spent: SyncSender<Chunk>,
    playing: Option<Chunk>,
    at: usize,
    /// The fade of an interrupted chunk, once it has begun.
    fading: Option<usize>,
    generation: Arc<AtomicU64>,
    /// Frames played or dropped, published to `consumed` after each fill.
    count: u64,
    consumed: Arc<AtomicU64>,
    level: Level,
}

impl Feed {
    fn new(
        chunks: Receiver<Chunk>,
        spent: SyncSender<Chunk>,
        generation: Arc<AtomicU64>,
        level: Level,
    ) -> (Self, Arc<AtomicU64>) {
        let consumed = Arc::new(AtomicU64::new(0));
        let feed = Self {
            chunks,
            spent,
            playing: None,
            at: 0,
            fading: None,
            generation,
            count: 0,
            consumed: consumed.clone(),
            level,
        };
        (feed, consumed)
    }

    /// Fills `out`, `channels` samples to a frame, each channel alike.
    /// Speech is metered before its gain, so its level is the same at any
    /// volume.
    fn fill(&mut self, out: &mut [f32], channels: usize) {
        let now = self.generation.load(Ordering::SeqCst);
        let before = self.count;
        let mut meter = self.level.listened().then(Meter::default);
        for frame in out.chunks_mut(channels.max(1)) {
            let (sample, gain) = self.next(now);
            if let Some(meter) = &mut meter {
                meter.hear(sample);
            }
            frame.fill(sample * gain);
        }
        self.consumed.store(self.count, Ordering::SeqCst);
        // Only what plays is heard: a stream left open with nothing to
        // play is quiet.
        if let Some(meter) = meter
            && self.count != before
        {
            self.level.played(meter.mean_square());
        }
    }

    /// The next sample and the gain to play it at.
    fn next(&mut self, now: u64) -> (f32, f32) {
        loop {
            let Some(chunk) = &mut self.playing else {
                match self.chunks.try_recv() {
                    Ok(chunk) => {
                        self.playing = Some(chunk);
                        self.at = 0;
                        self.fading = None;
                        continue;
                    }
                    Err(_) => return (0.0, 1.0),
                }
            };
            // Older than the generation this fill began in: interrupted, so
            // what is playing fades out and the rest is dropped. A newer one
            // was queued after an interrupt the fill has not seen, and plays.
            if chunk.since < now && self.fading.is_none() {
                let left = chunk.samples.len() - self.at;
                let fade = if self.at == 0 { 0 } else { FADE.min(left) };
                self.count += (left - fade) as u64;
                chunk.samples.truncate(self.at + fade);
                self.fading = Some(fade);
            }
            if self.at < chunk.samples.len() {
                let mut sample = chunk.samples[self.at];
                if let Some(fade) = self.fading {
                    let left = chunk.samples.len() - self.at;
                    sample *= left as f32 / (fade + 1) as f32;
                }
                self.at += 1;
                self.count += 1;
                return (sample, chunk.gain);
            }
            if let Some(chunk) = self.playing.take() {
                // Never full: it holds one more than can be queued, and the
                // player empties it before queuing more.
                let _ = self.spent.try_send(chunk);
            }
        }
    }
}

/// Where streams are opened: the default output device, or a fake in tests.
trait Device: Send + Sync {
    /// Fails, saying why, when there is no device to open a stream on.
    fn find(&self) -> Result<()>;

    /// Starts a stream that plays what `feed` gives it until the returned
    /// handle is dropped, reporting its errors to `fault`. Returns the
    /// handle and the stream's rate.
    fn open(&self, feed: Feed, fault: Arc<Fault>) -> Result<(Box<dyn Send>, u32)>;
}

struct DefaultOutput;

impl Device for DefaultOutput {
    fn find(&self) -> Result<()> {
        default_f32_output().map(drop)
    }

    fn open(&self, mut feed: Feed, fault: Arc<Fault>) -> Result<(Box<dyn Send>, u32)> {
        let (device, supported) = default_f32_output()?;
        let rate = supported.sample_rate();
        let channels = supported.channels() as usize;
        let stream = device.build_output_stream(
            supported.into(),
            move |out: &mut [f32], _: &cpal::OutputCallbackInfo| feed.fill(out, channels),
            move |err| fault.report(err),
            None,
        )?;
        stream.play()?;
        Ok((Box::new(stream), rate))
    }
}

/// An open stream and what it has been given.
struct Stream {
    _handle: Box<dyn Send>,
    rate: u32,
    chunks: SyncSender<Chunk>,
    spent: Receiver<Chunk>,
    /// Frames queued since it opened.
    queued: u64,
    /// Frames it has played or dropped since it opened.
    consumed: Arc<AtomicU64>,
    fault: Arc<Fault>,
}

impl Stream {
    fn idle(&self) -> bool {
        self.consumed.load(Ordering::SeqCst) >= self.queued
    }

    fn failed(&self) -> bool {
        self.fault.get().is_some()
    }

    /// Frees the chunks the callback has played.
    fn recycle(&self) {
        while self.spent.try_recv().is_ok() {}
    }

    /// Hands `chunk` to the callback, waiting for room if it has a queue's
    /// worth already. True when an interrupt comes first.
    fn send(&mut self, chunk: Chunk, interrupted: impl Fn() -> bool) -> Result<bool> {
        let frames = chunk.samples.len() as u64;
        let mut pending = Some(chunk);
        let mut sent = false;
        let consumed = self.consumed.clone();
        let fault = self.fault.clone();
        wait_for(&consumed, &fault, STALL, || {
            self.recycle();
            if interrupted() {
                return Ok(true);
            }
            let chunk = pending.take().context("chunk already sent")?;
            match self.chunks.try_send(chunk) {
                Ok(()) => sent = true,
                Err(TrySendError::Full(chunk)) => pending = Some(chunk),
                Err(TrySendError::Disconnected(_)) => bail!("output stream closed"),
            }
            Ok(sent)
        })?;
        if sent {
            self.queued += frames;
        }
        Ok(!sent)
    }
}

/// Drops `stream`, logging the error that broke it, if one did.
fn close(stream: &mut Option<Stream>) {
    if let Some(err) = stream.take().as_ref().and_then(|s| s.fault.get()) {
        tracing::warn!("output stream error: {err}");
    }
}

struct Inner {
    device: Box<dyn Device>,
    generation: Arc<AtomicU64>,
    stream: Mutex<Option<Stream>>,
    idle: Duration,
    /// Whether the device was there when last looked for or opened.
    /// `check` looks again while it was not.
    found: AtomicBool,
    /// Where what plays is heard.
    level: Level,
}

impl Inner {
    fn stream(&self) -> MutexGuard<'_, Option<Stream>> {
        self.stream.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// Closes the stream if it has nothing left to play. False while it
    /// still has.
    fn close_if_idle(&self) -> bool {
        let mut stream = self.stream();
        if stream.as_ref().is_some_and(|s| !s.idle() && !s.failed()) {
            return false;
        }
        close(&mut stream);
        true
    }
}

/// Closes the stream once `idle` has passed with nothing queued or played,
/// each touch starting the wait again. Ends when the player is dropped.
fn close_when_idle(inner: Arc<Inner>, touches: Receiver<()>) {
    while touches.recv().is_ok() {
        loop {
            match touches.recv_timeout(inner.idle) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) if inner.close_if_idle() => break,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// Waits until `consumed` reaches `total` or `interrupted` says so. A
/// stream error, or no progress for `stall`, is an error.
fn wait_for_playback(
    consumed: &AtomicU64,
    total: u64,
    interrupted: impl Fn() -> bool,
    fault: &Fault,
    stall: Duration,
) -> Result<()> {
    wait_for(consumed, fault, stall, || {
        Ok(consumed.load(Ordering::SeqCst) >= total || interrupted())
    })
}

/// Waits until `done`, asking every 5 ms. The stream's fault, or no
/// progress in `consumed` for `stall`, is an error, so a dead device can
/// never hang the speech queue.
fn wait_for(
    consumed: &AtomicU64,
    fault: &Fault,
    stall: Duration,
    mut done: impl FnMut() -> Result<bool>,
) -> Result<()> {
    let mut last = consumed.load(Ordering::SeqCst);
    let mut moved = Instant::now();
    while !done()? {
        if let Some(err) = fault.get() {
            bail!("output stream failed: {err}");
        }
        if moved.elapsed() >= stall {
            bail!("output stream stalled");
        }
        std::thread::sleep(Duration::from_millis(5));
        let now = consumed.load(Ordering::SeqCst);
        if now != last {
            (last, moved) = (now, Instant::now());
        }
    }
    Ok(())
}

pub struct Player {
    inner: Arc<Inner>,
    /// Restarts the wait before the stream closes.
    touch: Sender<()>,
}

impl Player {
    /// A player on the default output device, what it plays heard in
    /// `level`. Without one it starts all the same, with a warning: a
    /// stream finds its device as it opens, so speech plays once there is
    /// one.
    pub fn new(level: Level) -> Result<Self> {
        Ok(Self::starting(Box::new(DefaultOutput), IDLE, level))
    }

    /// As `on`, warning if `device` has nothing to open a stream on.
    fn starting(device: Box<dyn Device>, idle: Duration, level: Level) -> Self {
        let player = Self::on(device, idle, level);
        if let Err(e) = player.check() {
            tracing::warn!("{e:#}; speech is off until it has");
        }
        player
    }

    /// A player whose streams come from `device` and close after `idle`,
    /// what they play heard in `level`.
    fn on(device: Box<dyn Device>, idle: Duration, level: Level) -> Self {
        let inner = Arc::new(Inner {
            device,
            generation: Arc::default(),
            stream: Mutex::default(),
            idle,
            found: AtomicBool::new(false),
            level,
        });
        let (touch, touches) = mpsc::channel();
        let closer = inner.clone();
        std::thread::Builder::new()
            .name("say-output".into())
            .spawn(move || close_when_idle(closer, touches))
            .expect("spawn output closer");
        Self { inner, touch }
    }

    /// Opens a stream if none is open or the last one broke.
    fn open(&self, stream: &mut Option<Stream>) -> Result<()> {
        if stream.as_ref().is_some_and(|s| !s.failed()) {
            return Ok(());
        }
        close(stream);
        let (chunks, pulled) = mpsc::sync_channel(QUEUE);
        let (handed, spent) = mpsc::sync_channel(QUEUE + 1);
        let level = self.inner.level.clone();
        let (feed, consumed) = Feed::new(pulled, handed, self.inner.generation.clone(), level);
        let fault = Arc::new(Fault::default());
        let opened = self.inner.device.open(feed, fault.clone());
        self.inner.found.store(opened.is_ok(), Ordering::SeqCst);
        let (handle, rate) = opened?;
        *stream = Some(Stream {
            _handle: handle,
            rate,
            chunks,
            spent,
            queued: 0,
            consumed,
            fault,
        });
        Ok(())
    }
}

impl Output for Player {
    fn play_since(&self, since: u64, samples: &[f32], rate: u32) -> Result<bool> {
        if self.queue_since(since, samples, rate, 1.0)? {
            return Ok(true);
        }
        self.drain_since(since)
    }

    fn queue_since(&self, since: u64, samples: &[f32], rate: u32, gain: f32) -> Result<bool> {
        if self.generation() != since {
            return Ok(true);
        }
        let mut guard = self.inner.stream();
        self.open(&mut guard)?;
        let stream = guard.as_mut().context("no output stream")?;
        let samples = resample(samples, rate, stream.rate)?;
        let interrupted = || self.generation() != since;
        let sent = stream.send(
            Chunk {
                since,
                samples,
                gain,
            },
            interrupted,
        );
        if sent.is_err() {
            // Nothing more plays on it; the next queue opens a fresh one.
            guard.take();
        }
        drop(guard);
        let _ = self.touch.send(());
        Ok(sent? || interrupted())
    }

    fn drain_since(&self, since: u64) -> Result<bool> {
        let Some((queued, consumed, fault)) = self.inner.stream().as_ref().map(|s| {
            s.recycle();
            (s.queued, s.consumed.clone(), s.fault.clone())
        }) else {
            return Ok(self.generation() != since);
        };
        let interrupted = || self.generation() != since;
        let waited = wait_for_playback(&consumed, queued, interrupted, &fault, STALL);
        if waited.is_err() {
            // Stopped at once, as the utterance it was playing is over; the
            // next queue opens a fresh stream.
            let mut stream = self.inner.stream();
            if stream
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(&s.fault, &fault))
            {
                stream.take();
            }
        }
        let _ = self.touch.send(());
        waited.map(|()| interrupted())
    }

    fn interrupt(&self) {
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
    }

    fn generation(&self) -> u64 {
        self.inner.generation()
    }

    /// Fails, saying why, when there is nothing to speak through: no
    /// output device, or one say cannot play on. For telling an agent
    /// so, where queuing its speech would leave it unheard. Looks for
    /// the device only if it was missing, or would not open, last time.
    fn check(&self) -> Result<()> {
        let Inner { device, found, .. } = &*self.inner;
        if !found.load(Ordering::SeqCst) {
            let looked = device.find();
            looked.context("speech has nothing to speak through")?;
            found.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Tts;
    use common::level::{self, Level};
    use std::sync::atomic::AtomicUsize;

    use cpal::ErrorKind;
    use std::sync::atomic::AtomicBool;

    /// A fault that has seen an error of `kind`.
    fn fault(kind: ErrorKind) -> Fault {
        let fault = Fault::default();
        fault.report(cpal::Error::new(kind));
        fault
    }

    fn wait(
        consumed: u64,
        interrupted: bool,
        failed: bool,
        stall: Duration,
    ) -> (Result<()>, Duration) {
        let started = Instant::now();
        let fault = if failed {
            fault(ErrorKind::DeviceNotAvailable)
        } else {
            Fault::default()
        };
        let result = wait_for_playback(
            &AtomicU64::new(consumed),
            100,
            || interrupted,
            &fault,
            stall,
        );
        (result, started.elapsed())
    }

    #[test]
    fn a_route_change_a_glitch_or_no_real_time_scheduling_is_played_through() {
        for kind in [
            ErrorKind::DeviceChanged,
            ErrorKind::Xrun,
            ErrorKind::RealtimeDenied,
        ] {
            assert!(fault(kind).get().is_none(), "{kind:?}");
        }
        for kind in [
            ErrorKind::DeviceNotAvailable,
            ErrorKind::StreamInvalidated,
            ErrorKind::BackendError,
        ] {
            assert_eq!(fault(kind).get().map(cpal::Error::kind), Some(kind));
        }
    }

    #[test]
    fn wait_ends_when_the_audio_is_consumed_or_interrupted() {
        assert!(wait(100, false, false, Duration::from_secs(5)).0.is_ok());
        assert!(wait(10, true, false, Duration::from_secs(5)).0.is_ok());
    }

    #[test]
    fn a_stream_error_ends_the_wait_with_an_error() {
        let (result, took) = wait(10, false, true, Duration::from_secs(5));
        assert!(result.is_err());
        assert!(took < Duration::from_secs(1));
    }

    #[test]
    fn a_stalled_stream_times_out() {
        let (result, took) = wait(10, false, false, Duration::from_millis(100));
        assert!(result.unwrap_err().to_string().contains("stalled"));
        assert!(took >= Duration::from_millis(100) && took < Duration::from_secs(2));
    }

    #[test]
    fn a_stream_still_playing_is_not_stalled() {
        let consumed = Arc::new(AtomicU64::new(0));
        let playing = consumed.clone();
        let player = std::thread::spawn(move || {
            for _ in 0..30 {
                std::thread::sleep(Duration::from_millis(10));
                playing.fetch_add(1, Ordering::SeqCst);
            }
        });
        let stall = Duration::from_millis(100);
        let waited = wait_for_playback(&consumed, 30, || false, &Fault::default(), stall);
        assert!(waited.is_ok(), "{waited:?}");
        player.join().unwrap();
    }

    fn ramp(from: usize, n: usize) -> Vec<f32> {
        (from..from + n).map(|i| 0.001 * (i + 1) as f32).collect()
    }

    struct Fed {
        chunks: SyncSender<Chunk>,
        spent: Receiver<Chunk>,
        generation: Arc<AtomicU64>,
        consumed: Arc<AtomicU64>,
        level: Level,
    }

    fn feed() -> (Feed, Fed) {
        let (chunks, pulled) = mpsc::sync_channel(QUEUE);
        let (handed, spent) = mpsc::sync_channel(QUEUE + 1);
        let generation = Arc::new(AtomicU64::new(0));
        let level = Level::default();
        let (feed, consumed) = Feed::new(pulled, handed, generation.clone(), level.clone());
        let fed = Fed {
            chunks,
            spent,
            generation,
            consumed,
            level,
        };
        (feed, fed)
    }

    /// `frames` frames of one channel, filled `period` frames at a time.
    fn pull(feed: &mut Feed, frames: usize, period: usize) -> Vec<f32> {
        let mut heard = Vec::new();
        while heard.len() < frames {
            let mut out = vec![f32::NAN; period.min(frames - heard.len())];
            feed.fill(&mut out, 1);
            heard.extend(out);
        }
        heard
    }

    #[test]
    fn chunks_play_back_to_back_then_silence() {
        let (mut feed, fed) = feed();
        let (a, b) = (ramp(0, 300), ramp(300, 200));
        for samples in [a.clone(), b.clone()] {
            fed.chunks
                .send(Chunk {
                    since: 0,
                    samples,
                    gain: 1.0,
                })
                .unwrap();
        }
        let heard = pull(&mut feed, 600, 128);
        assert_eq!(heard[..500], [a, b].concat()[..], "no gap between them");
        assert!(heard[500..].iter().all(|&s| s == 0.0));
        assert_eq!(fed.consumed.load(Ordering::SeqCst), 500);
    }

    #[test]
    fn played_chunks_are_handed_back_to_be_freed_off_the_audio_thread() {
        let (mut feed, fed) = feed();
        for _ in 0..3 {
            let samples = vec![0.5; 4 * FADE];
            fed.chunks
                .send(Chunk {
                    since: 0,
                    samples,
                    gain: 1.0,
                })
                .unwrap();
        }
        pull(&mut feed, 5 * FADE, 128);
        let first = fed.spent.try_recv().expect("the played one");
        assert_eq!(first.samples.len(), 4 * FADE);
        assert!(fed.spent.try_recv().is_err(), "one still playing");
        fed.generation.fetch_add(1, Ordering::SeqCst);
        pull(&mut feed, 2 * FADE, 128);
        let dropped: Vec<Chunk> = fed.spent.try_iter().collect();
        assert_eq!(dropped.len(), 2, "interrupted ones too");
    }

    #[test]
    fn every_channel_carries_the_same_speech() {
        let (mut feed, fed) = feed();
        let samples = ramp(0, 64);
        fed.chunks
            .send(Chunk {
                since: 0,
                samples: samples.clone(),
                gain: 1.0,
            })
            .unwrap();
        let mut out = vec![f32::NAN; 8 * 64];
        feed.fill(&mut out, 8);
        for (frame, &s) in out.chunks(8).zip(&samples) {
            assert_eq!(frame, [s; 8]);
        }
    }

    #[test]
    fn what_plays_is_heard_while_a_client_listens_and_nothing_else_is() {
        let (mut feed, fed) = feed();
        let send = |n| {
            let samples = ramp(0, n);
            fed.chunks
                .send(Chunk {
                    since: 0,
                    samples,
                    gain: 1.0,
                })
                .unwrap();
        };
        send(256);
        pull(&mut feed, 128, 128);
        assert_eq!(fed.level.last(), (0, 0.0), "nobody listens");
        let listening = fed.level.listen();
        pull(&mut feed, 128, 128);
        let (count, loudness) = fed.level.last();
        assert_eq!(count, 1);
        assert!(loudness > 0.5, "{loudness}");
        pull(&mut feed, 512, 128);
        assert_eq!(fed.level.last().0, 1, "nothing to play is not heard");
        drop(listening);
        send(128);
        pull(&mut feed, 128, 128);
        assert_eq!(fed.level.last().0, 1, "nor speech once nobody listens");
    }

    /// How loud speech reads is its own, whatever the user's volume, even
    /// as an interrupt fades it; only what plays is scaled.
    #[test]
    fn the_level_is_the_speechs_own_at_any_volume() {
        // Over an offset, which the level leaves out.
        let tone: Vec<f32> = (0..1024)
            .map(|i| 0.1 * (i as f32 * 0.3).sin() + 0.05)
            .collect();
        // What plays at `gain` on two channels, and the level after each
        // buffer, the last two an interrupt's fade.
        let play = |gain| {
            let (mut feed, fed) = feed();
            let _listening = fed.level.listen();
            let samples = tone.clone();
            fed.chunks
                .send(Chunk {
                    since: 0,
                    samples,
                    gain,
                })
                .unwrap();
            let (mut heard, mut levels) = (Vec::new(), Vec::new());
            for buffer in 0..4 {
                if buffer == 2 {
                    fed.generation.fetch_add(1, Ordering::SeqCst);
                }
                let mut out = vec![f32::NAN; 2 * 128];
                feed.fill(&mut out, 2);
                heard.extend(out);
                levels.push(fed.level.last());
            }
            (heard, levels)
        };
        let (full, levels) = play(1.0);
        let own = level::loudness(0.005);
        assert!((levels[0].1 - own).abs() < 0.01, "{levels:?} for {own}");
        assert!(levels[3].1 < levels[2].1 && levels[2].1 < levels[1].1);
        for gain in [0.1, 0.8] {
            let (heard, at) = play(gain);
            assert_eq!(at, levels, "at {gain}");
            for (&s, &f) in heard.iter().zip(&full) {
                assert!((s - f * gain).abs() < 1e-6, "{s} for {f} at {gain}");
            }
        }
    }

    #[test]
    fn a_chunk_that_comes_late_plays_after_silence() {
        let (mut feed, fed) = feed();
        assert!(pull(&mut feed, 256, 128).iter().all(|&s| s == 0.0));
        let samples = ramp(0, 100);
        fed.chunks
            .send(Chunk {
                since: 0,
                samples: samples.clone(),
                gain: 1.0,
            })
            .unwrap();
        assert_eq!(pull(&mut feed, 100, 128), samples);
    }

    #[test]
    fn an_interrupt_fades_out_what_is_playing_and_drops_the_rest() {
        let (mut feed, fed) = feed();
        for _ in 0..2 {
            let samples = vec![0.5; 4 * FADE];
            fed.chunks
                .send(Chunk {
                    since: 0,
                    samples,
                    gain: 1.0,
                })
                .unwrap();
        }
        let before = pull(&mut feed, 100, 100);
        assert!(before.iter().all(|&s| s == 0.5));
        fed.generation.fetch_add(1, Ordering::SeqCst);
        let after = pull(&mut feed, 2 * FADE, 64);
        assert!(
            after[0] < 0.5 && after[0] > 0.45,
            "it fades from where it was"
        );
        assert!(after.windows(2).all(|w| w[1] <= w[0]), "falling");
        assert!(after[FADE..].iter().all(|&s| s == 0.0), "silent at once");
        assert_eq!(
            fed.consumed.load(Ordering::SeqCst),
            8 * FADE as u64,
            "all of it"
        );

        let samples = ramp(0, 50);
        fed.chunks
            .send(Chunk {
                since: 1,
                samples: samples.clone(),
                gain: 1.0,
            })
            .unwrap();
        assert_eq!(pull(&mut feed, 50, 64), samples, "speech after it plays");
    }

    #[test]
    fn a_chunk_queued_after_an_interrupt_the_fill_has_not_seen_still_plays() {
        let (mut feed, fed) = feed();
        let samples = ramp(0, 50);
        fed.chunks
            .send(Chunk {
                since: 1,
                samples: samples.clone(),
                gain: 1.0,
            })
            .unwrap();
        assert_eq!(pull(&mut feed, 50, 64), samples);
    }

    /// Opens streams that pull a period of frames each millisecond, like
    /// a fast speaker, keeping what channel 0 plays.
    #[derive(Default)]
    struct Fake {
        channels: usize,
        opened: AtomicUsize,
        open: Arc<AtomicUsize>,
        heard: Arc<Mutex<Vec<f32>>>,
        /// The last stream's fault, to report errors to.
        fault: Mutex<Option<Arc<Fault>>>,
        /// Whether there is no device to find or open.
        absent: AtomicBool,
        /// How often it was looked for.
        looks: AtomicUsize,
    }

    impl Fake {
        /// As the default output answers with nothing plugged in.
        fn there(&self) -> Result<()> {
            if self.absent.load(Ordering::SeqCst) {
                bail!("no default output device");
            }
            Ok(())
        }
    }

    struct Running {
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            self.thread.take().unwrap().join().unwrap();
        }
    }

    impl Device for Arc<Fake> {
        fn find(&self) -> Result<()> {
            self.looks.fetch_add(1, Ordering::SeqCst);
            self.there()
        }

        fn open(&self, mut feed: Feed, fault: Arc<Fault>) -> Result<(Box<dyn Send>, u32)> {
            self.there()?;
            self.opened.fetch_add(1, Ordering::SeqCst);
            self.open.fetch_add(1, Ordering::SeqCst);
            *self.fault.lock().unwrap() = Some(fault);
            let stop = Arc::new(AtomicBool::new(false));
            let (fake, stopped) = (self.clone(), stop.clone());
            let thread = std::thread::spawn(move || {
                let channels = fake.channels.max(1);
                while !stopped.load(Ordering::SeqCst) {
                    let mut out = vec![0.0; 240 * channels];
                    feed.fill(&mut out, channels);
                    let mut heard = fake.heard.lock().unwrap();
                    heard.extend(out.chunks(channels).map(|frame| frame[0]));
                    drop(heard);
                    std::thread::sleep(Duration::from_millis(1));
                }
                fake.open.fetch_sub(1, Ordering::SeqCst);
            });
            let running = Running {
                stop,
                thread: Some(thread),
            };
            Ok((Box::new(running), 24_000))
        }
    }

    fn player(idle: Duration) -> (Player, Arc<Fake>) {
        let fake = Arc::new(Fake {
            channels: 2,
            ..Fake::default()
        });
        (
            Player::on(Box::new(fake.clone()), idle, Level::default()),
            fake,
        )
    }

    fn eventually(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// What was heard from the first sound on.
    fn sound(fake: &Fake) -> Vec<f32> {
        let heard = fake.heard.lock().unwrap();
        let first = heard.iter().position(|&s| s != 0.0).unwrap_or(heard.len());
        heard[first..].to_vec()
    }

    #[test]
    fn a_reply_plays_through_one_stream_without_a_gap() {
        let (player, fake) = player(Duration::from_secs(5));
        let pieces = [ramp(0, 2_400), ramp(2_400, 1_200), ramp(3_600, 2_400)];
        for piece in &pieces {
            assert!(!player.queue_since(0, piece, 24_000, 1.0).unwrap());
        }
        assert!(!player.drain_since(0).unwrap(), "played to the end");
        assert_eq!(fake.opened.load(Ordering::SeqCst), 1);
        assert_eq!(sound(&fake)[..6_000], pieces.concat()[..]);
    }

    #[test]
    fn a_reply_changes_volume_from_piece_to_piece() {
        let (player, fake) = player(Duration::from_secs(5));
        let piece = ramp(0, 480);
        for gain in [1.0, 0.5] {
            assert!(!player.queue_since(0, &piece, 24_000, gain).unwrap());
        }
        assert!(!player.drain_since(0).unwrap());
        let half: Vec<f32> = piece.iter().map(|s| s * 0.5).collect();
        assert_eq!(sound(&fake)[..960], [piece, half].concat()[..]);
    }

    #[test]
    fn speech_that_follows_closely_keeps_the_stream_open() {
        let (player, fake) = player(Duration::from_millis(300));
        assert!(!player.play(&ramp(0, 480), 24_000).unwrap());
        std::thread::sleep(Duration::from_millis(50));
        assert!(!player.play(&ramp(0, 480), 24_000).unwrap());
        assert_eq!(fake.opened.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_stream_closes_once_idle_and_opens_again_for_more() {
        let (player, fake) = player(Duration::from_millis(50));
        assert!(!player.play(&ramp(0, 480), 24_000).unwrap());
        eventually("the stream to close", || {
            fake.open.load(Ordering::SeqCst) == 0
        });
        assert!(!player.play(&ramp(0, 480), 24_000).unwrap());
        assert_eq!(fake.opened.load(Ordering::SeqCst), 2);
        drop(player);
        eventually("the player's stream to close", || {
            fake.open.load(Ordering::SeqCst) == 0
        });
    }

    #[test]
    fn a_long_chunk_keeps_the_stream_open_while_it_plays() {
        let (player, fake) = player(Duration::from_millis(20));
        // 240 frames a millisecond: 24 000 take about 100 ms.
        assert!(
            !player
                .queue_since(0, &ramp(0, 24_000), 24_000, 1.0)
                .unwrap()
        );
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(fake.open.load(Ordering::SeqCst), 1, "still playing");
        assert!(!player.drain_since(0).unwrap());
        assert_eq!(fake.opened.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn an_interrupt_ends_the_wait_at_once_and_what_follows_plays() {
        let (player, fake) = player(Duration::from_secs(5));
        assert!(
            !player
                .queue_since(0, &vec![0.5; 240_000], 24_000, 1.0)
                .unwrap()
        );
        player.interrupt();
        let started = Instant::now();
        assert!(player.drain_since(0).unwrap(), "reported the interrupt");
        assert!(started.elapsed() < Duration::from_millis(50));
        assert!(
            player.queue_since(0, &[0.5; 10], 24_000, 1.0).unwrap(),
            "too late"
        );
        let after = ramp(0, 480);
        assert!(!player.play(&after, 24_000).unwrap());
        let heard = sound(&fake);
        assert!(heard.ends_with(&after) || heard.windows(480).any(|w| w == after));
        assert!(heard.len() < 240_000, "the rest was dropped");
        assert_eq!(fake.opened.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_broken_stream_is_opened_again() {
        let (player, fake) = player(Duration::from_secs(5));
        assert!(!player.play(&ramp(0, 480), 24_000).unwrap());
        fake.report(ErrorKind::DeviceNotAvailable);
        assert!(!player.play(&ramp(0, 480), 24_000).unwrap());
        assert_eq!(fake.opened.load(Ordering::SeqCst), 2);
    }

    impl Fake {
        /// Reports an error of `kind` from the last stream opened.
        fn report(&self, kind: ErrorKind) {
            let fault = self.fault.lock().unwrap().clone().unwrap();
            fault.report(cpal::Error::new(kind));
        }
    }

    #[test]
    fn a_route_change_or_a_glitch_while_speaking_does_not_cut_it_short() {
        let (player, fake) = player(Duration::from_secs(5));
        // 240 frames a millisecond: 24 000 take about 100 ms.
        let speech = ramp(0, 24_000);
        assert!(!player.queue_since(0, &speech, 24_000, 1.0).unwrap());
        fake.report(ErrorKind::DeviceChanged);
        fake.report(ErrorKind::Xrun);
        assert!(!player.drain_since(0).unwrap(), "played to the end");
        assert!(!player.play(&ramp(0, 480), 24_000).unwrap());
        assert_eq!(fake.opened.load(Ordering::SeqCst), 1, "never reopened");
        assert_eq!(sound(&fake)[..24_000], speech[..]);
    }

    #[test]
    fn a_stream_that_fails_while_speaking_is_closed_at_once() {
        let (player, fake) = player(Duration::from_secs(5));
        assert!(
            !player
                .queue_since(0, &ramp(0, 240_000), 24_000, 1.0)
                .unwrap()
        );
        fake.report(ErrorKind::DeviceNotAvailable);
        let started = Instant::now();
        let err = player.drain_since(0).unwrap_err().to_string();
        assert!(err.contains("failed"), "{err}");
        assert!(started.elapsed() < Duration::from_millis(100));
        assert_eq!(fake.open.load(Ordering::SeqCst), 0, "nothing plays on");
    }

    #[test]
    fn more_than_a_queue_of_pieces_waits_for_room_and_plays_in_order() {
        let (player, fake) = player(Duration::from_secs(5));
        let pieces: Vec<Vec<f32>> = (0..2 * QUEUE).map(|i| ramp(i * 480, 480)).collect();
        for piece in &pieces {
            assert!(!player.queue_since(0, piece, 24_000, 1.0).unwrap());
        }
        assert!(!player.drain_since(0).unwrap());
        assert_eq!(sound(&fake)[..pieces.len() * 480], pieces.concat()[..]);
    }

    #[test]
    fn audio_is_resampled_to_the_stream_rate() {
        let (player, fake) = player(Duration::from_secs(5));
        let tone: Vec<f32> = (1..=4_800).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        assert!(!player.play(&tone, 48_000).unwrap());
        let heard = fake.heard.lock().unwrap();
        let first = heard.iter().position(|&s| s != 0.0).unwrap();
        let last = heard.iter().rposition(|&s| s != 0.0).unwrap();
        let length = last + 1 - first;
        assert!(
            (2_390..=2_410).contains(&length),
            "{length} frames at 24 kHz"
        );
    }

    /// A player whose device is not there.
    fn player_without_a_device() -> (Player, Arc<Fake>) {
        let (player, fake) = player(Duration::from_secs(5));
        fake.absent.store(true, Ordering::SeqCst);
        (player, fake)
    }

    #[test]
    fn with_no_output_device_speech_fails_at_once_and_says_why() {
        let (player, fake) = player_without_a_device();
        let started = Instant::now();
        let err = player.play(&ramp(0, 480), 24_000).unwrap_err();
        assert_eq!(err.to_string(), "no default output device");
        assert!(started.elapsed() < Duration::from_millis(100), "no wait");
        assert_eq!(fake.opened.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_device_that_comes_later_is_spoken_through() {
        let (player, fake) = player_without_a_device();
        assert!(player.play(&ramp(0, 480), 24_000).is_err());
        fake.absent.store(false, Ordering::SeqCst);
        let speech = ramp(0, 480);
        assert!(!player.play(&speech, 24_000).unwrap());
        assert_eq!(sound(&fake)[..480], speech[..]);
    }

    #[test]
    fn a_player_with_nothing_to_speak_through_says_so_until_it_has() {
        let (player, fake) = player_without_a_device();
        let err = player.check().unwrap_err();
        assert_eq!(
            format!("{err:#}"),
            "speech has nothing to speak through: no default output device"
        );
        fake.absent.store(false, Ordering::SeqCst);
        assert!(player.check().is_ok());
    }

    #[test]
    fn the_device_is_looked_for_until_found_and_again_once_a_stream_will_not_open() {
        let (player, fake) = player(Duration::from_secs(5));
        let looks = || fake.looks.load(Ordering::SeqCst);
        assert!(player.check().is_ok() && player.check().is_ok());
        assert_eq!(looks(), 1, "found, so not asked again");
        assert!(!player.play(&ramp(0, 480), 24_000).unwrap());
        assert_eq!(looks(), 1, "nor to play");

        fake.absent.store(true, Ordering::SeqCst);
        fake.report(ErrorKind::DeviceNotAvailable);
        assert!(player.play(&ramp(0, 480), 24_000).is_err(), "unplugged");
        assert!(player.check().is_err() && player.check().is_err());
        assert_eq!(looks(), 3, "asked each time while there is none");

        fake.absent.store(false, Ordering::SeqCst);
        assert!(player.check().is_ok() && player.check().is_ok());
        assert_eq!(looks(), 4);
    }

    #[test]
    fn a_stream_that_opened_is_found_without_looking() {
        let (player, fake) = player(Duration::from_secs(5));
        assert!(!player.play(&ramp(0, 480), 24_000).unwrap());
        assert!(player.check().is_ok());
        assert_eq!(fake.looks.load(Ordering::SeqCst), 0);
    }

    /// A `tracing` writer into a shared buffer.
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Captured {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Captured {
        type Writer = Self;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    /// A player started on `fake`, and what starting it logged.
    fn started(fake: &Arc<Fake>) -> (Player, String) {
        let captured = Captured::default();
        crate::keep_every_line();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(captured.clone())
            .with_ansi(false)
            .finish();
        let player = tracing::subscriber::with_default(subscriber, || {
            Player::starting(
                Box::new(fake.clone()),
                Duration::from_secs(5),
                Level::default(),
            )
        });
        let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        (player, log)
    }

    #[test]
    fn a_player_starts_without_an_output_device_and_says_so_in_the_log() {
        let fake = Arc::new(Fake::default());
        fake.absent.store(true, Ordering::SeqCst);
        let (player, log) = started(&fake);
        assert!(log.contains("WARN"), "{log}");
        assert!(
            log.contains(
                "speech has nothing to speak through: no default output device; speech is off until it has"
            ),
            "{log}"
        );
        assert!(player.play(&ramp(0, 480), 24_000).is_err(), "nor speaks");
    }

    #[test]
    fn a_player_with_an_output_device_starts_without_a_word() {
        let fake = Arc::new(Fake::default());
        let (player, log) = started(&fake);
        assert_eq!(log, "");
        assert_eq!(fake.looks.load(Ordering::SeqCst), 1, "looked for once");
        assert_eq!(fake.opened.load(Ordering::SeqCst), 0, "and not opened");
        assert!(player.check().is_ok());
        assert_eq!(fake.looks.load(Ordering::SeqCst), 1, "nor looked for again");
        assert!(!player.play(&ramp(0, 480), 24_000).unwrap());
    }

    #[test]
    #[ignore = "needs a speaker"]
    fn plays_and_interrupts() {
        let player = Arc::new(Player::new(Level::default()).unwrap());
        let tone = crate::engine::ToneTts
            .synthesize("x".repeat(50).as_str(), crate::voices::default_voice())
            .unwrap(); // 1 s
        let started = std::time::Instant::now();
        assert!(!player.play(&tone.samples, tone.rate).unwrap());
        assert!(started.elapsed() >= Duration::from_millis(900));

        let p = player.clone();
        let handle = std::thread::spawn(move || p.play(&tone.samples, tone.rate).unwrap());
        std::thread::sleep(Duration::from_millis(200));
        player.interrupt();
        assert!(handle.join().unwrap(), "reported interruption");
    }
}
