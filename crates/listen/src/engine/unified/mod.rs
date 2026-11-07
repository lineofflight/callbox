//! The recogniser for English: NVIDIA's Parakeet Unified 0.6B, an English
//! model trained to stream. Audio goes in as it is recorded and words come
//! out about 1.1 s behind, carried across pauses, so a sentence is not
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
/// 7 new frames and 7 of right context it waits for, at most 1.12 s from
/// speech to text, as FluidAudio's streaming Core ML export has it baked
/// in.
pub const LAYOUT: Layout = Layout {
    left: 70,
    chunk: 7,
    right: 7,
};

/// The directory, under the models directory, of this system's export,
/// and a file in it that is there only once the download is whole.
#[cfg(target_os = "macos")]
pub const MODEL: (&str, &str) = (coreml::DIR, coreml::MARKER);
#[cfg(not(target_os = "macos"))]
pub const MODEL: (&str, &str) = (onnx::DIR, "encoder.int8.onnx.data");

/// Load this system's backend: Core ML on a Mac, with the offline encoder
/// too if `reread`, ONNX Runtime elsewhere, which has none.
pub fn load(models: &Path, reread: bool) -> Result<Box<dyn Recognizer>> {
    #[cfg(target_os = "macos")]
    return Ok(Box::new(coreml::CoreMl::load(models, reread)?));
    #[cfg(not(target_os = "macos"))]
    {
        let _ = reread;
        Ok(Box::new(onnx::Onnx::load(models)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::window::FRAME_SAMPLES;

    /// A word waits for the rest of its chunk and the right context after
    /// it: 7 frames of each hear ordinary words better than 1 of right
    /// context, for at most 1.12 s, where 13 of each, 2.08 s, hear no
    /// better still.
    #[test]
    fn a_word_waits_at_most_1_12_s_for_its_text() {
        assert_eq!((LAYOUT.chunk, LAYOUT.right), (7, 7));
        let ms = (LAYOUT.chunk + LAYOUT.right) * FRAME_SAMPLES / 16;
        assert_eq!(ms, 1_120);
    }
}
