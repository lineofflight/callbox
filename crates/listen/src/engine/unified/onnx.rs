//! Parakeet Unified through ONNX Runtime, everywhere but the Mac, by way of
//! the parakeet-rs crate, with bobNight's export.

use super::LAYOUT;
use crate::engine::window::FRAME_SAMPLES;
use crate::engine::{Recognizer, SAMPLE_RATE};
use anyhow::{Context, Result};
use parakeet_rs::{ExecutionConfig, ParakeetUnified, UnifiedStreamingConfig};
use std::path::Path;
use std::time::Instant;

/// The directory, under the models directory, that holds the export.
pub const DIR: &str = "parakeet-unified-en-0.6b-onnx";

pub struct Onnx {
    model: ParakeetUnified,
    buffer: Vec<f32>,
    chunk: usize,
}

impl Onnx {
    pub fn load(models: &Path) -> Result<Onnx> {
        let dir = models.join(DIR);
        if !dir.join(super::MODEL.1).exists() {
            anyhow::bail!(
                "the ONNX model is not in {}; run `voice models dictation --fetch`",
                dir.display()
            );
        }
        let started = Instant::now();
        // The process's one environment, which say's models share.
        let config = ExecutionConfig::new().with_environment(common::onnx::environment()?);
        let model =
            ParakeetUnified::from_pretrained_with_streaming_config(&dir, Some(config), streaming())
                .with_context(|| format!("loading {}", dir.display()))?;
        let chunk = model.streaming_config().chunk_samples();
        tracing::info!(
            "Parakeet Unified loaded through ONNX Runtime in {:.2} s",
            started.elapsed().as_secs_f32()
        );
        Ok(Onnx {
            model,
            buffer: Vec::new(),
            chunk,
        })
    }
}

/// `LAYOUT` in seconds, as parakeet-rs takes it: the window FluidAudio's
/// Core ML export has baked in.
fn streaming() -> UnifiedStreamingConfig {
    let seconds = |frames: usize| (frames * FRAME_SAMPLES) as f32 / SAMPLE_RATE as f32;
    UnifiedStreamingConfig {
        left_context_secs: seconds(LAYOUT.left),
        chunk_secs: seconds(LAYOUT.chunk),
        right_context_secs: seconds(LAYOUT.right),
    }
}

impl Recognizer for Onnx {
    fn name(&self) -> &'static str {
        "Parakeet Unified on ONNX Runtime"
    }

    fn reset(&mut self) {
        self.model.reset();
        self.buffer.clear();
    }

    fn push(&mut self, samples: &[f32]) -> Result<String> {
        self.buffer.extend_from_slice(samples);
        let mut text = String::new();
        while self.buffer.len() >= self.chunk {
            let rest = self.buffer.split_off(self.chunk);
            text.push_str(&self.model.transcribe_chunk(&self.buffer)?);
            self.buffer = rest;
        }
        Ok(text)
    }

    fn finish(&mut self) -> Result<String> {
        let mut text = String::new();
        if !self.buffer.is_empty() {
            let last = std::mem::take(&mut self.buffer);
            text.push_str(&self.model.transcribe_chunk(&last)?);
        }
        text.push_str(&self.model.flush()?);
        self.reset();
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_the_core_ml_export_s_in_seconds() {
        let config = streaming();
        assert!((config.left_context_secs - 5.6).abs() < 1e-6);
        assert!((config.chunk_secs - 0.56).abs() < 1e-6);
        assert!((config.right_context_secs - 0.56).abs() < 1e-6);
        assert_eq!(config.chunk_samples(), 7 * FRAME_SAMPLES);
    }
}
