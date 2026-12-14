//! Recording: the default microphone, or a WAV file played as if spoken,
//! both as mono f32, at 16 kHz unless asked for another rate; the
//! speakers, turned down meanwhile; the microphone's voice detection; and
//! the sounds a dictation starts and stops with.

pub mod capture;
pub mod cue;
pub mod speakers;
pub mod speech;
pub mod vad;

pub use capture::{Capturer, Mic, Recorded};
pub use common::resample::resample;
pub use speakers::Lowered;

use crate::engine::SAMPLE_RATE;
use anyhow::Result;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A WAV file heard from its start each time a dictation starts, at the
/// pace it was recorded, then silence: dictation without a microphone.
pub struct File {
    /// At `SAMPLE_RATE`.
    samples: Arc<Vec<f32>>,
}

impl File {
    pub fn open(path: PathBuf) -> Result<File> {
        let samples = crate::engine::read_wav(&path)?;
        Ok(File {
            samples: Arc::new(samples),
        })
    }

    /// The file from its start, at `rate`.
    fn play(&self, rate: u32) -> Result<FilePlay> {
        let samples = if rate == SAMPLE_RATE {
            self.samples.clone()
        } else {
            Arc::new(resample(&self.samples, SAMPLE_RATE, rate)?)
        };
        Ok(FilePlay {
            samples,
            rate,
            started: Instant::now(),
            given: 0,
        })
    }
}

impl Capturer for File {
    fn start(&self) -> Result<Box<dyn Recorded>> {
        self.start_at(SAMPLE_RATE)
    }

    fn start_at(&self, rate: u32) -> Result<Box<dyn Recorded>> {
        Ok(Box::new(self.play(rate)?))
    }
}

struct FilePlay {
    /// At `rate`.
    samples: Arc<Vec<f32>>,
    rate: u32,
    started: Instant,
    given: usize,
}

impl FilePlay {
    fn due(&mut self) -> Vec<f32> {
        self.upto(self.started.elapsed())
    }

    /// What is not yet given of the first `elapsed` of the file, silence
    /// past its end.
    fn upto(&mut self, elapsed: Duration) -> Vec<f32> {
        let upto = (elapsed.as_secs_f64() * f64::from(self.rate)) as usize;
        let from = self.given;
        self.given = upto;
        (from..upto)
            .map(|i| self.samples.get(i).copied().unwrap_or(0.0))
            .collect()
    }
}

impl Recorded for FilePlay {
    fn take_new(&mut self) -> Result<Vec<f32>> {
        Ok(self.due())
    }

    fn stop(mut self: Box<Self>) -> Result<Vec<f32>> {
        Ok(self.due())
    }

    fn cancel(self: Box<Self>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A recording's energy, its samples squared and summed.
    fn energy(samples: &[f32]) -> f32 {
        samples.iter().map(|s| s * s).sum()
    }

    /// A 16 kHz fixture played at 24 kHz is the same sound in 1.5 times
    /// the samples, as fast as at 16.
    #[test]
    fn a_file_records_at_the_rate_asked() {
        let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/short.wav");
        let file = File::open(fixture.into()).unwrap();
        let heard = file.samples.len();
        let whole = Duration::from_secs_f64(heard as f64 / f64::from(SAMPLE_RATE));
        let played = |rate| file.play(rate).unwrap().upto(whole);
        let (sixteen, faster) = (played(SAMPLE_RATE), played(24_000));
        assert!(sixteen.len().abs_diff(heard) <= 1, "{}", sixteen.len());
        assert!(
            faster.len().abs_diff(heard * 3 / 2) <= 1,
            "{} of {heard}",
            faster.len()
        );
        let (was, now) = (energy(&sixteen), energy(&faster) / 1.5);
        assert!((now - was).abs() < was * 0.05, "{now} against {was}");
        assert!(file.start_at(24_000).is_ok());
    }
}
