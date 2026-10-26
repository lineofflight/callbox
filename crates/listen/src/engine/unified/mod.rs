//! The recogniser for English: NVIDIA's Parakeet Unified 0.6B, an English
//! model trained to stream. Audio goes in as it is recorded and words come
//! out about 0.65 s behind, carried across pauses, so a sentence is not
//! cut at every breath.
//!
//! Two backends run the same model: Core ML on a Mac, where the encoder
//! runs on the Neural Engine to spare the battery, and ONNX Runtime
//! everywhere else.

use super::Recognizer;
use super::window::Layout;
use anyhow::Result;
use std::path::Path;

#[cfg(target_os = "macos")]
pub mod coreml;
#[cfg(not(target_os = "macos"))]
pub mod onnx;

/// The window each step hears, in 80 ms frames: 5.6 s of left context,
/// 7 new frames and 1 of right context it waits for, 0.64 s from speech
/// to text, as FluidAudio's streaming Core ML export has it baked in.
pub const LAYOUT: Layout = Layout {
    left: 70,
    chunk: 7,
    right: 1,
};

/// The directory, under the models directory, of this system's export,
/// and a file in it that is there only once the download is whole.
#[cfg(target_os = "macos")]
pub const MODEL: (&str, &str) = (coreml::DIR, coreml::MARKER);
#[cfg(not(target_os = "macos"))]
pub const MODEL: (&str, &str) = (onnx::DIR, "encoder.int8.onnx.data");

/// Load this system's backend: Core ML on a Mac, ONNX Runtime elsewhere.
pub fn load(models: &Path) -> Result<Box<dyn Recognizer>> {
    #[cfg(target_os = "macos")]
    return Ok(Box::new(coreml::CoreMl::load(models)?));
    #[cfg(not(target_os = "macos"))]
    return Ok(Box::new(onnx::Onnx::load(models)?));
}
