//! The recogniser for English off the Mac: NVIDIA's Parakeet Unified
//! 0.6B, an English model trained to stream. Audio goes in as it is
//! recorded and words come out about 1.1 s behind, carried across pauses,
//! so a sentence is not cut at every breath.
//!
//! It runs through ONNX Runtime (`onnx`). On a Mac Parakeet Ultra hears
//! English as it hears every language, and only the window is built.

use super::window::Layout;

#[cfg(not(target_os = "macos"))]
pub mod onnx;

/// The window each step hears, in 80 ms frames: 5.6 s of left context,
/// 7 new frames and 7 of right context it waits for, at most 1.12 s from
/// speech to text, as FluidAudio's streaming Core ML export has it.
pub const LAYOUT: Layout = Layout {
    left: 70,
    chunk: 7,
    right: 7,
};

/// The directory, under the models directory, of the export, and a file
/// in it that is there only once the download is whole.
#[cfg(not(target_os = "macos"))]
pub const MODEL: (&str, &str) = (onnx::DIR, "encoder.int8.onnx.data");

#[cfg(not(target_os = "macos"))]
pub fn load(models: &std::path::Path) -> anyhow::Result<Box<dyn super::Recognizer>> {
    Ok(Box::new(onnx::Onnx::load(models)?))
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
