//! Default input device capture into mono f32, at 16 kHz for a dictation
//! or at the rate asked.

use anyhow::{Context, Result, bail};
use common::level::Level;
use common::resample::StreamResampler;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const TARGET_RATE: u32 = 16_000;

enum Cmd {
    Take(Sender<Result<Vec<f32>>>),
    Stop(Sender<Result<Vec<f32>>>),
    Cancel,
}

pub struct Recording {
    cmd: Sender<Cmd>,
    zeros: Arc<Zeros>,
    /// Tells whether the device started, until that is known.
    opening: Option<Receiver<Result<()>>>,
}

/// Whether a recording's device has sent sound, exact zeros alone, or
/// nothing yet: told by its callback, read as the dictation ends.
struct Zeros(AtomicU8);

impl Zeros {
    const NOTHING: u8 = 0;
    const ZEROS: u8 = 1;
    const SOUND: u8 = 2;

    /// Notes what the device sent in `data`; once sound has come, nothing
    /// more is looked at.
    fn heard(&self, data: &[f32]) {
        if data.is_empty() || self.0.load(Ordering::Relaxed) == Self::SOUND {
            return;
        }
        let sent = if data.iter().any(|&s| s != 0.0) {
            Self::SOUND
        } else {
            Self::ZEROS
        };
        self.0.fetch_max(sent, Ordering::Relaxed);
    }

    /// Whether everything sent so far was exactly zero.
    fn only(&self) -> bool {
        self.0.load(Ordering::Relaxed) == Self::ZEROS
    }
}

impl Default for Zeros {
    fn default() -> Zeros {
        Zeros(AtomicU8::new(Zeros::NOTHING))
    }
}

/// The errors a recording's stream has reported. A sound card that loses
/// samples reports each gap, dozens a second while it does: the first is
/// logged as it comes, and the rest as one line once the recording ends.
#[derive(Default)]
struct Errors(AtomicUsize);

impl Errors {
    /// Counts one more. Whether it is the recording's first.
    fn first(&self) -> bool {
        self.0.fetch_add(1, Ordering::Relaxed) == 0
    }

    /// How many came after the first.
    fn more(&self) -> usize {
        self.0.load(Ordering::Relaxed).saturating_sub(1)
    }
}

/// What a recording's thread has once its device has started: what
/// hands over, raw, the samples captured since it last did, their
/// resampler, and what stops the device. The device closes as the last
/// is dropped, called or not.
type Opened = (
    Box<dyn FnMut() -> Vec<f32>>,
    StreamResampler,
    Box<dyn FnOnce()>,
);

/// Records the default input device at `TARGET_RATE`, as a dictation
/// hears it, each buffer heard in `level` as it comes, while a client
/// listens. Waits for the device to start.
pub fn start(level: Level) -> Result<Recording> {
    start_at(TARGET_RATE, level)
}

/// As `start`, resampled to `target` instead: a voice cloned of a 16 kHz
/// recording would sound dull.
pub fn start_at(target: u32, level: Level) -> Result<Recording> {
    let mut recording = open_at(target, level)?;
    recording.started(true)?;
    Ok(recording)
}

/// As `start`, without waiting for the device: a Mac's takes about half
/// a second to start. Until it has, the recording hands over nothing; if
/// it cannot, the first take after says why.
pub fn open(level: Level) -> Result<Recording> {
    open_at(TARGET_RATE, level)
}

fn open_at(target: u32, level: Level) -> Result<Recording> {
    let zeros = Arc::new(Zeros::default());
    let sent = zeros.clone();
    spawn(zeros, move || {
        let errors = Arc::new(Errors::default());
        let reported = errors.clone();
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .context("no default input device")?;
        let supported = device.default_input_config()?;
        if supported.sample_format() != cpal::SampleFormat::F32 {
            bail!("input device {device} is not f32; unsupported in v1");
        }
        let rate = supported.sample_rate();
        let channels = supported.channels() as usize;
        let mut config: cpal::StreamConfig = supported.into();
        config.buffer_size = buffer(host.id(), rate);
        let resampler = StreamResampler::new(rate, target)?;
        // Grows as needed; seeded with one second so the audio callback
        // rarely reallocates between polls. The callback only copies the
        // frames, and measures them while a client listens: they are
        // mixed down off its thread, as they are handed over.
        let buffer = Arc::new(Mutex::new(Vec::with_capacity(rate as usize * channels)));
        let b = buffer.clone();
        let stream = device.build_input_stream(
            config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                b.lock().unwrap().extend_from_slice(data);
                sent.heard(data);
                if level.listened() {
                    level.heard(common::level::loudest(data, channels));
                }
            },
            move |err| {
                if reported.first() {
                    tracing::warn!("input stream error: {err}");
                }
            },
            None,
        )?;
        stream.play()?;
        let device = Device {
            _stream: stream,
            errors,
        };
        Ok((
            Box::new(drainer(buffer, rate, channels)),
            resampler,
            Box::new(move || drop(device)),
        ))
    })
}

/// A recording whose device `open` starts, on a thread of its own, which
/// serves it from then on: returned at once, while the device starts.
fn spawn(
    zeros: Arc<Zeros>,
    open: impl FnOnce() -> Result<Opened> + Send + 'static,
) -> Result<Recording> {
    let (cmd_tx, cmd_rx) = channel::<Cmd>();
    let (ready_tx, ready_rx) = channel::<Result<()>>();
    let asked = Instant::now();
    std::thread::Builder::new()
        .name("listen-capture".into())
        .spawn(move || {
            let (drain, resampler, halt) = match open() {
                Ok(opened) => opened,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            tracing::info!("the microphone open in {} ms", asked.elapsed().as_millis());
            let _ = ready_tx.send(Ok(()));
            // Cancelled meanwhile, or let go, it ends at once, and the
            // device closes with it.
            serve(cmd_rx, drain, resampler, halt);
        })?;
    Ok(Recording {
        cmd: cmd_tx,
        zeros,
        opening: Some(ready_rx),
    })
}

/// A recording's stream, which closes as it is dropped, when the errors it
/// reported after the first are logged as one line.
struct Device {
    _stream: cpal::Stream,
    errors: Arc<Errors>,
}

impl Drop for Device {
    fn drop(&mut self) {
        let more = self.errors.more();
        if more > 0 {
            tracing::warn!("input stream error: {more} more while it recorded");
        }
    }
}

/// The buffer to ask of `host` for a recording at `rate`. On Linux the
/// default host is PulseAudio wherever its server runs, PipeWire's too:
/// through ALSA, cpal holds two periods, 43 ms on PipeWire, and audio
/// that arrives in bursts, as a virtual machine's does, overruns them.
/// PulseAudio's own default fragment is 2 s, which would hold back the
/// first words, so it is asked for 50 ms. Every other host keeps its own.
#[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
fn buffer(host: cpal::HostId, rate: u32) -> cpal::BufferSize {
    #[cfg(target_os = "linux")]
    if host == cpal::HostId::PulseAudio {
        return cpal::BufferSize::Fixed(rate / 20);
    }
    cpal::BufferSize::Default
}

/// Hands over, as mono, the frames of `channels` at `rate` the audio
/// callback has put in `buffer` since the last call. Swaps in an empty
/// buffer allocated here, not in the audio callback: the one handed over
/// the time before.
fn drainer(buffer: Arc<Mutex<Vec<f32>>>, rate: u32, channels: usize) -> impl FnMut() -> Vec<f32> {
    let mut spare = Vec::with_capacity(rate as usize * channels);
    // The channel this recording takes.
    let mut kept = None;
    move || {
        std::mem::swap(&mut *buffer.lock().unwrap(), &mut spare);
        let mono = downmix(&spare, channels, &mut kept);
        spare.clear();
        mono
    }
}

/// How many times the energy of the channel a recording takes another must
/// have for the recording to move to it: twice the amplitude.
const LOUDER: f32 = 4.0;

/// Mono from `raw`, interleaved frames of `channels`: the loudest channel,
/// not a mean of them all, which leaves a microphone on one input of an
/// interface with 18 at an 18th of its level. `kept` is the channel the
/// recording took last, taken again unless another is `LOUDER` now, so
/// two that carry much the same never trade places, which would click.
fn downmix(raw: &[f32], channels: usize, kept: &mut Option<usize>) -> Vec<f32> {
    let mut energy = vec![0.0f32; channels];
    for frame in raw.chunks_exact(channels) {
        for (sum, sample) in energy.iter_mut().zip(frame) {
            *sum += sample * sample;
        }
    }
    let loudest = (1..channels).fold(0, |best, channel| {
        if energy[channel] > energy[best] {
            channel
        } else {
            best
        }
    });
    let keep = match *kept {
        Some(kept) if energy[loudest] <= LOUDER * energy[kept] => kept,
        _ => loudest,
    };
    *kept = Some(keep);
    raw.chunks_exact(channels)
        .map(|frame| frame[keep])
        .collect()
}

/// Answers `Take` with the audio captured since the last answer and `Stop`
/// with the rest. `drain` hands over the raw samples captured so far;
/// `halt` stops the device before the final drain.
fn serve(
    cmds: Receiver<Cmd>,
    mut drain: impl FnMut() -> Vec<f32>,
    mut resampler: StreamResampler,
    halt: impl FnOnce(),
) {
    loop {
        match cmds.recv() {
            Ok(Cmd::Take(reply)) => {
                let _ = reply.send(resampler.push(&drain()));
            }
            Ok(Cmd::Stop(reply)) => {
                halt();
                let rest = resampler.push(&drain()).and_then(|mut out| {
                    out.extend(resampler.finish()?);
                    Ok(out)
                });
                let _ = reply.send(rest);
                return;
            }
            Ok(Cmd::Cancel) | Err(_) => return,
        }
    }
}

/// Whether the system has a default input device that records: a Mac mini
/// or Studio has none until a microphone or headset is connected.
pub fn connected() -> bool {
    cpal::default_host()
        .default_input_device()
        .is_some_and(|device| device.default_input_config().is_ok())
}

pub trait Recorded: Send {
    /// Audio captured since the last call, at the rate it was started at.
    fn take_new(&mut self) -> Result<Vec<f32>>;
    /// Stops and returns the audio not yet taken.
    fn stop(self: Box<Self>) -> Result<Vec<f32>>;
    fn cancel(self: Box<Self>);
    /// Whether every sample the device has sent was exactly zero: no room
    /// is that quiet, but a muted microphone, the wrong one, or one whose
    /// grant was taken back is. False where it cannot be told.
    fn zeros(&self) -> bool {
        false
    }
}

pub trait Capturer: Send + Sync {
    /// Records at `TARGET_RATE`, once the device has started.
    fn start(&self) -> Result<Box<dyn Recorded>>;
    /// As `start`, without waiting for the device: its recording hands
    /// over nothing until it has started, and fails at the first take
    /// after if it could not. Stopped, it waits for the device. One whose
    /// device starts at once waits, as `start` does.
    fn open(&self) -> Result<Box<dyn Recorded>> {
        self.start()
    }
    /// Records at `rate`: one that records at `TARGET_RATE` alone refuses
    /// any other.
    fn start_at(&self, rate: u32) -> Result<Box<dyn Recorded>> {
        if rate != TARGET_RATE {
            bail!("cannot record at {rate} Hz");
        }
        self.start()
    }
    /// Turn the speakers down to `to` of their volume, 0 to 1, while
    /// recording; a file hears nothing else anyway.
    fn lower(&self, _to: f32) -> super::Lowered {
        super::Lowered::none()
    }
}

/// The real microphone, what it hears heard in `level`: nowhere by
/// default.
#[derive(Default)]
pub struct Mic {
    pub level: Level,
}

impl Capturer for Mic {
    fn start(&self) -> Result<Box<dyn Recorded>> {
        Ok(Box::new(start(self.level.clone())?))
    }

    fn open(&self) -> Result<Box<dyn Recorded>> {
        Ok(Box::new(open(self.level.clone())?))
    }

    fn start_at(&self, rate: u32) -> Result<Box<dyn Recorded>> {
        Ok(Box::new(start_at(rate, self.level.clone())?))
    }

    fn lower(&self, to: f32) -> super::Lowered {
        super::speakers::lower(to)
    }
}

impl Recorded for Recording {
    fn take_new(&mut self) -> Result<Vec<f32>> {
        Recording::take_new(self)
    }

    fn stop(self: Box<Self>) -> Result<Vec<f32>> {
        Recording::stop(*self)
    }

    fn cancel(self: Box<Self>) {
        Recording::cancel(*self)
    }

    fn zeros(&self) -> bool {
        self.zeros.only()
    }
}

impl Recording {
    /// The audio captured since the last call: none while the device
    /// starts, and an error if it could not.
    pub fn take_new(&mut self) -> Result<Vec<f32>> {
        if !self.started(false)? {
            return Ok(Vec::new());
        }
        self.ask(Cmd::Take)
    }

    /// Stops, once the device has started, and returns the audio not yet
    /// taken.
    pub fn stop(mut self) -> Result<Vec<f32>> {
        self.started(true)?;
        self.ask(Cmd::Stop)
    }

    /// Whether the device has started, waited for if `wait`: an error if
    /// it never will.
    fn started(&mut self, wait: bool) -> Result<bool> {
        let Some(opening) = &self.opening else {
            return Ok(true);
        };
        let told = if wait {
            opening.recv().ok()
        } else {
            match opening.try_recv() {
                Ok(told) => Some(told),
                Err(TryRecvError::Empty) => return Ok(false),
                Err(TryRecvError::Disconnected) => None,
            }
        };
        self.opening = None;
        told.context("capture thread died")?
            .context("the microphone did not open")?;
        Ok(true)
    }

    pub fn cancel(self) {
        let _ = self.cmd.send(Cmd::Cancel);
    }

    fn ask(&self, cmd: fn(Sender<Result<Vec<f32>>>) -> Cmd) -> Result<Vec<f32>> {
        let (tx, rx) = channel();
        self.cmd
            .send(cmd(tx))
            .map_err(|_| anyhow::anyhow!("capture thread gone"))?;
        rx.recv().context("capture thread died before replying")?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::within_10s;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    /// Records at 16 kHz alone, as a dictation's capturer may.
    struct Sixteen;

    impl Capturer for Sixteen {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            Ok(Box::new(Silent))
        }
    }

    struct Silent;

    impl Recorded for Silent {
        fn take_new(&mut self) -> Result<Vec<f32>> {
            Ok(Vec::new())
        }

        fn stop(self: Box<Self>) -> Result<Vec<f32>> {
            Ok(Vec::new())
        }

        fn cancel(self: Box<Self>) {}
    }

    #[test]
    fn pulseaudio_alone_is_asked_for_a_buffer_of_its_own() {
        for &host in cpal::ALL_HOSTS {
            let asked = buffer(host, 48_000);
            #[cfg(target_os = "linux")]
            if host == cpal::HostId::PulseAudio {
                assert_eq!(asked, cpal::BufferSize::Fixed(2_400), "50 ms");
                continue;
            }
            assert_eq!(asked, cpal::BufferSize::Default, "{host:?}");
        }
    }

    /// Exact zeros alone are a microphone that sends nothing; the quietest
    /// room still sends something.
    #[test]
    fn a_recording_of_exact_zeros_alone_is_told_from_a_quiet_room() {
        let zeros = Zeros::default();
        assert!(!zeros.only(), "nothing sent yet");
        zeros.heard(&[0.0; 512]);
        zeros.heard(&[]);
        zeros.heard(&[-0.0; 4]);
        assert!(zeros.only());
        zeros.heard(&[0.0, 1e-7, 0.0]);
        assert!(!zeros.only(), "the quietest room");
        zeros.heard(&[0.0; 512]);
        assert!(!zeros.only(), "once sound, always");
    }

    /// A device that starts once `gate` is let go, or fails to if it is
    /// dropped, and then hands over 160 samples a take; `closed` once
    /// its recording is done with it.
    fn device(
        gate: Receiver<()>,
        closed: Arc<AtomicBool>,
    ) -> impl FnOnce() -> Result<Opened> + Send + 'static {
        /// Closes the device as it is dropped.
        struct Closes(Arc<AtomicBool>);
        impl Drop for Closes {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        move || {
            gate.recv().context("no default input device")?;
            let closes = Closes(closed);
            Ok((
                Box::new(|| vec![0.5; 160]),
                StreamResampler::new(TARGET_RATE, TARGET_RATE)?,
                Box::new(move || drop(closes)),
            ))
        }
    }

    /// A recording of `device`, with whether it is closed, and the gate
    /// that lets it start.
    fn opening() -> (Recording, Arc<AtomicBool>, Sender<()>) {
        let (gate, wait) = channel();
        let closed = Arc::new(AtomicBool::new(false));
        let recording = spawn(Arc::default(), device(wait, closed.clone())).unwrap();
        (recording, closed, gate)
    }

    /// A Mac's microphone takes half a second to start: a take meanwhile
    /// hands over nothing at once, and the audio once it has.
    #[test]
    fn a_recording_hands_over_nothing_at_once_while_its_device_starts() {
        let (mut recording, _, gate) = opening();
        let asked = Instant::now();
        assert_eq!(recording.take_new().unwrap(), Vec::<f32>::new());
        assert!(asked.elapsed() < Duration::from_millis(100));
        gate.send(()).unwrap();
        let mut taken = Vec::new();
        assert!(within_10s(|| {
            taken = recording.take_new().unwrap();
            !taken.is_empty()
        }));
        assert_eq!(taken.len(), 160);
    }

    /// A device that cannot start fails the first take after, as a
    /// recording that never opened would have.
    #[test]
    fn a_device_that_cannot_start_fails_the_take_after() {
        let (mut recording, _, gate) = opening();
        drop(gate);
        let mut taken = Ok(Vec::new());
        assert!(within_10s(|| {
            taken = recording.take_new();
            taken.is_err()
        }));
        let e = format!("{:#}", taken.unwrap_err());
        assert!(e.contains("the microphone did not open"), "{e}");
        assert!(e.contains("no default input device"), "{e}");
    }

    /// A recording stopped as its device starts waits for it, and hands
    /// over what it heard; one whose device could not start says why.
    #[test]
    fn a_recording_stopped_as_its_device_starts_waits_for_it() {
        let (recording, closed, gate) = opening();
        let later = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            gate.send(()).unwrap();
        });
        assert_eq!(recording.stop().unwrap().len(), 160);
        assert!(closed.load(Ordering::SeqCst));
        later.join().unwrap();

        let (recording, _, gate) = opening();
        drop(gate);
        let e = format!("{:#}", recording.stop().unwrap_err());
        assert!(e.contains("no default input device"), "{e}");
    }

    /// A recording cancelled as its device starts lets go at once, and
    /// the device closes as soon as it has started.
    #[test]
    fn a_recording_cancelled_as_its_device_starts_closes_it_once_started() {
        let (recording, closed, gate) = opening();
        let asked = Instant::now();
        recording.cancel();
        assert!(asked.elapsed() < Duration::from_millis(100));
        assert!(!closed.load(Ordering::SeqCst));
        gate.send(()).unwrap();
        assert!(within_10s(|| closed.load(Ordering::SeqCst)));
    }

    #[test]
    fn a_capturer_of_16_khz_alone_refuses_another_rate_by_name() {
        assert!(Sixteen.start_at(TARGET_RATE).is_ok());
        let e = Sixteen.start_at(24_000).err().unwrap();
        assert_eq!(e.to_string(), "cannot record at 24000 Hz");
    }
}
