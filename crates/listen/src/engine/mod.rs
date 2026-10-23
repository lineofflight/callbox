//! The recogniser: NVIDIA's Parakeet Unified 0.6B, an English model trained
//! to stream. Audio goes in as it is recorded and words come out about a
//! second behind, carried across pauses, so a sentence is not cut at every
//! breath.
//!
//! Two backends run the same model: Core ML on a Mac, where it runs on the
//! Neural Engine to spare the battery, and ONNX Runtime everywhere.

use anyhow::Result;
use std::path::Path;

#[cfg(target_os = "macos")]
pub mod coreml;
#[cfg(not(target_os = "macos"))]
pub mod onnx;
pub mod tdt;
#[cfg(target_os = "macos")]
pub mod v3;
pub mod window;

/// The directory, under the models directory, that holds the Core ML export.
pub const COREML_DIR: &str = "parakeet-unified-en-0.6b-coreml";

/// Samples per second the recognisers take: mono, f32 in -1..1.
pub const SAMPLE_RATE: u32 = 16_000;

/// A streaming recogniser. Text it returns is final: later audio never
/// changes what it has already given.
pub trait Recognizer: Send {
    fn name(&self) -> &'static str;

    /// Drop all state, for a new dictation.
    fn reset(&mut self);

    /// Take recorded audio, of any length, and return the text it has newly
    /// committed to, often empty.
    fn push(&mut self, samples: &[f32]) -> Result<String>;

    /// The dictation is over: hear out the audio still buffered and return
    /// its text. The recogniser is then ready for the next dictation.
    fn finish(&mut self) -> Result<String>;
}

/// The directory, under the models directory, of this system's model, and
/// a file in it that is there only once the download is whole.
#[cfg(target_os = "macos")]
pub const MODEL: (&str, &str) = (
    COREML_DIR,
    "parakeet_unified_encoder_streaming_70_2_2_int8.mlmodelc/weights/weight.bin",
);
#[cfg(not(target_os = "macos"))]
pub const MODEL: (&str, &str) = (onnx::DIR, "encoder.int8.onnx.data");

/// Load this system's recogniser, with the latency in milliseconds: Core
/// ML on a Mac, where nothing else is tried, and ONNX Runtime elsewhere.
pub fn load(latency: u32, models: &Path) -> Result<Box<dyn Recognizer>> {
    #[cfg(target_os = "macos")]
    return Ok(Box::new(coreml::CoreMl::load(models, latency)?));
    #[cfg(not(target_os = "macos"))]
    return Ok(Box::new(onnx::Onnx::load(models, latency)?));
}

/// Hear a whole recording through `engine`, in pieces of `chunk` samples as
/// a microphone would deliver them, and return everything it heard.
pub fn transcribe(engine: &mut dyn Recognizer, samples: &[f32], chunk: usize) -> Result<String> {
    engine.reset();
    let mut text = String::new();
    for piece in samples.chunks(chunk.max(1)) {
        text.push_str(&engine.push(piece)?);
    }
    text.push_str(&engine.finish()?);
    Ok(text)
}

/// Read a WAV file as 16 kHz mono f32. Other rates are resampled.
pub fn read_wav(path: &Path) -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = (1u64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|s| s as f32 / scale))
                .collect::<Result<_, _>>()?
        }
    };
    let channels = spec.channels.max(1) as usize;
    let mono: Vec<f32> = samples
        .chunks(channels)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();
    if spec.sample_rate == SAMPLE_RATE {
        Ok(mono)
    } else {
        crate::audio::resample(&mono, spec.sample_rate, SAMPLE_RATE)
    }
}
