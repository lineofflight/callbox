//! What the ignored tests of each backend say and where they leave it:
//! the bake-off's sentences, and clips under `target/pocket-parakeet/`.

use super::SAMPLE_RATE;
use crate::models::ModelFile;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// The bake-off's English sentences (`target/tts-bakeoff/sentences.json`).
pub const ENGLISH: [&str; 5] = [
    "Done. The tests pass.",
    "The suite now runs in 42 seconds, down from 3 minutes, and the last release went out on March 3, 2026.",
    "I've pushed the fix to the README and bumped Kubernetes to 1.31.",
    "The failure was a race between the two listeners, not the parser. I've put a lock around the socket, and the test that caught it now passes fifty runs in a row.",
    "Well, that's one way to find out the config file was empty.",
];

/// `target/pocket-parakeet/<dir>`, made if it is not there.
pub fn out(dir: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/pocket-parakeet")
        .join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn write(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut wav = hound::WavWriter::create(path, spec).unwrap();
    for &s in samples {
        wav.write_sample(s).unwrap();
    }
    wav.finalize().unwrap();
}

pub fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |p, s| p.max(s.abs()))
}

/// The RMS of `samples`, in dB, for the level checks, which hold a
/// backend to Core ML or to Kyutai's own, on a Mac.
#[cfg(target_os = "macos")]
pub fn level(samples: &[f32]) -> f32 {
    20.0 * crate::engine::rms(samples).log10()
}

/// The middle of `values`.
#[cfg(target_os = "macos")]
pub fn middle(mut values: Vec<f32>) -> f32 {
    values.sort_by(f32::total_cmp);
    values[values.len() / 2]
}

/// A fetch that fetches nothing: each file in `cache` is checked against
/// its pin, as a fetch checks it, and a test reads the models alone.
pub fn pinned(cache: PathBuf) -> impl Fn(&[ModelFile]) -> Result<()> + Send + Sync + 'static {
    move |files| {
        for file in files {
            common::verify::verify(&cache.join(file.file.as_ref()), file.sha256, file.min_bytes)
                .context("a test fetches nothing")?;
        }
        Ok(())
    }
}
