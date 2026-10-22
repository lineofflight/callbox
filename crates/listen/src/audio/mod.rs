//! Recording: the default microphone, or a WAV file played as if spoken,
//! both as 16 kHz mono f32; and the speakers, turned down meanwhile.

pub mod capture;
pub mod speakers;

pub use capture::{Capturer, Mic, Recorded};
pub use common::resample::resample;
pub use speakers::Lowered;

use anyhow::Result;
use std::path::PathBuf;
use std::time::Instant;

/// A WAV file heard from its start each time a dictation starts, at the
/// pace it was recorded, then silence: dictation without a microphone.
pub struct File {
    samples: std::sync::Arc<Vec<f32>>,
}

impl File {
    pub fn open(path: PathBuf) -> Result<File> {
        let samples = crate::engine::read_wav(&path)?;
        Ok(File {
            samples: std::sync::Arc::new(samples),
        })
    }
}

impl Capturer for File {
    fn start(&self) -> Result<Box<dyn Recorded>> {
        Ok(Box::new(FilePlay {
            samples: self.samples.clone(),
            started: Instant::now(),
            given: 0,
        }))
    }
}

struct FilePlay {
    samples: std::sync::Arc<Vec<f32>>,
    started: Instant,
    given: usize,
}

impl FilePlay {
    fn due(&mut self) -> Vec<f32> {
        let rate = crate::engine::SAMPLE_RATE as f64;
        let upto = (self.started.elapsed().as_secs_f64() * rate) as usize;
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
