//! Parakeet Unified through ONNX Runtime, on every system, by way of the
//! parakeet-rs crate.

use super::Recognizer;
use anyhow::{Context, Result};
use parakeet_rs::{ExecutionConfig, ParakeetUnified, UnifiedStreamingConfig};
use std::path::Path;

/// The directory, under the models directory, that holds the ONNX export.
pub const DIR: &str = "parakeet-unified-en-0.6b-onnx";

pub struct Onnx {
    model: ParakeetUnified,
    buffer: Vec<f32>,
    chunk: usize,
}

impl Onnx {
    pub fn load(models: &Path, latency: u32) -> Result<Onnx> {
        let dir = models.join(DIR);
        if !dir.join("tokenizer.model").exists() {
            anyhow::bail!(
                "the ONNX model is not in {}; run `voice models listen --fetch`",
                dir.display()
            );
        }
        let environment = parakeet_rs::ort::init()
            .with_name("listen")
            .build()
            .map_err(|e| anyhow::anyhow!("ONNX Runtime did not start: {e}"))?;
        let config = ExecutionConfig::new().with_environment(environment);
        let model = ParakeetUnified::from_pretrained_with_streaming_config(
            &dir,
            Some(config),
            streaming(latency),
        )
        .with_context(|| format!("loading {}", dir.display()))?;
        let chunk = model.streaming_config().chunk_samples();
        Ok(Onnx {
            model,
            buffer: Vec::new(),
            chunk,
        })
    }
}

/// The window the latency names: 5.6 s of left context, then the chunk
/// and the right context it waits for, as FluidAudio's Core ML exports
/// have it.
fn streaming(latency: u32) -> UnifiedStreamingConfig {
    let (chunk, right) = if latency == 320 {
        (0.16, 0.16)
    } else {
        (0.56, 0.08)
    };
    UnifiedStreamingConfig {
        left_context_secs: 5.6,
        chunk_secs: chunk,
        right_context_secs: right,
    }
}

impl Recognizer for Onnx {
    fn name(&self) -> &'static str {
        "ONNX Runtime"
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
