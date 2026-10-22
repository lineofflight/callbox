//! Default input device capture into 16 kHz mono f32.

use anyhow::{Context, Result, bail};
use common::resample::StreamResampler;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

pub const TARGET_RATE: u32 = 16_000;

enum Cmd {
    Take(Sender<Result<Vec<f32>>>),
    Stop(Sender<Result<Vec<f32>>>),
    Cancel,
}

pub struct Recording {
    cmd: Sender<Cmd>,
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

/// The stream, the frames its callback buffers, and their rate and
/// channels.
type CaptureSetup = (cpal::Stream, Arc<Mutex<Vec<f32>>>, u32, usize);

pub fn start() -> Result<Recording> {
    let (cmd_tx, cmd_rx) = channel::<Cmd>();
    let (ready_tx, ready_rx) = channel::<Result<()>>();
    std::thread::Builder::new()
        .name("listen-capture".into())
        .spawn(move || {
            let errors = Arc::new(Errors::default());
            let reported = errors.clone();
            let outcome = (|| -> Result<(CaptureSetup, StreamResampler)> {
                let device = cpal::default_host()
                    .default_input_device()
                    .context("no default input device")?;
                let supported = device.default_input_config()?;
                if supported.sample_format() != cpal::SampleFormat::F32 {
                    bail!("input device {device} is not f32; unsupported in v1");
                }
                let rate = supported.sample_rate();
                let channels = supported.channels() as usize;
                let resampler = StreamResampler::new(rate, TARGET_RATE)?;
                // Grows as needed; seeded with one second so the audio
                // callback rarely reallocates between polls. The callback
                // only copies the frames: they are mixed down off its
                // thread, as they are handed over.
                let buffer = Arc::new(Mutex::new(Vec::with_capacity(rate as usize * channels)));
                let b = buffer.clone();
                let stream = device.build_input_stream(
                    supported.into(),
                    move |data: &[f32], _: &cpal::InputCallbackInfo| {
                        b.lock().unwrap().extend_from_slice(data);
                    },
                    move |err| {
                        if reported.first() {
                            tracing::warn!("input stream error: {err}");
                        }
                    },
                    None,
                )?;
                stream.play()?;
                Ok(((stream, buffer, rate, channels), resampler))
            })();
            let ((stream, buffer, rate, channels), resampler) = match outcome {
                Ok(parts) => {
                    let _ = ready_tx.send(Ok(()));
                    parts
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            let drain = drainer(buffer, rate, channels);
            serve(cmd_rx, drain, resampler, move || drop(stream));
            let more = errors.more();
            if more > 0 {
                tracing::warn!("input stream error: {more} more while it recorded");
            }
        })?;
    ready_rx.recv().context("capture thread died")??;
    Ok(Recording { cmd: cmd_tx })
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
    /// 16 kHz audio captured since the last call.
    fn take_new(&mut self) -> Result<Vec<f32>>;
    /// Stops and returns the audio not yet taken.
    fn stop(self: Box<Self>) -> Result<Vec<f32>>;
    fn cancel(self: Box<Self>);
}

pub trait Capturer: Send + Sync {
    fn start(&self) -> Result<Box<dyn Recorded>>;
    /// Turn the speakers down to `to` of their volume, 0 to 1, while
    /// recording; a file hears nothing else anyway.
    fn lower(&self, _to: f32) -> super::Lowered {
        super::Lowered::none()
    }
}

/// The real microphone.
pub struct Mic;

impl Capturer for Mic {
    fn start(&self) -> Result<Box<dyn Recorded>> {
        Ok(Box::new(start()?))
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
}

impl Recording {
    pub fn take_new(&self) -> Result<Vec<f32>> {
        self.ask(Cmd::Take)
    }

    pub fn stop(self) -> Result<Vec<f32>> {
        self.ask(Cmd::Stop)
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
