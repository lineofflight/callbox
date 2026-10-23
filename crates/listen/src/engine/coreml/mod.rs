//! Parakeet Unified through Core ML, the encoder on the Neural Engine, with
//! FluidInference's converted models.
//!
//! A port of the streaming half of FluidAudio's Parakeet Unified manager
//! (`StreamingUnifiedAsrManager` and the windower, RNN-T decoder and mel
//! extractor beside it), Apache-2.0, <https://github.com/FluidInference/FluidAudio>.
//! The encoder is stateless: each step encodes 5.6 s of left context, the
//! new chunk and its right context, with the chunked attention baked into
//! the export; only the decoder's state runs on from one step to the next.

mod mel;
mod rnnt;
mod window;

use super::Recognizer;
use anyhow::{Context, Result};
use common::coreml as ml;
pub use common::coreml::Placement;
use mel::Mel;
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_ml::{MLComputeUnits, MLModel};
use objc2_foundation::NSString;
use rnnt::Rnnt;
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;
use window::{Layout, Plan, Windower};

pub use super::COREML_DIR as DIR;

const MELS: usize = 128;
const DECODER: &str = "parakeet_unified_decoder.mlmodelc";
const JOINT: &str = "parakeet_unified_joint_decision_single_step.mlmodelc";
const VOCABULARY: &str = "vocab.json";

/// The encoder's window for a latency, from speech to text: its chunk and
/// the right context it waits for, in 80 ms frames. Each has its own
/// export; one that hears less ahead errs a little more.
fn layout(latency: u32) -> Layout {
    let (chunk, right) = match latency {
        320 => (2, 2),
        _ => (7, 1),
    };
    Layout {
        left: 70,
        chunk,
        right,
    }
}

fn encoder_file(layout: Layout) -> String {
    format!(
        "parakeet_unified_encoder_streaming_{}_{}_{}_int8.mlmodelc",
        layout.left, layout.chunk, layout.right
    )
}

/// The encoder runs on the Neural Engine; it must not be offered the GPU,
/// where Core ML fails to compile the int8 export. The decoder and joint
/// take tiny steps, one per token, that are quicker on the CPU.
const ENCODER_UNITS: MLComputeUnits = MLComputeUnits::CPUAndNeuralEngine;
const STEP_UNITS: MLComputeUnits = MLComputeUnits::CPUOnly;

struct Names {
    mel: Retained<NSString>,
    mel_length: Retained<NSString>,
    encoder: Retained<NSString>,
    encoder_length: Retained<NSString>,
}

pub struct CoreMl {
    encoder: Retained<MLModel>,
    names: Names,
    rnnt: Rnnt,
    pieces: Vec<String>,
    mel: Mel,
    layout: Layout,
    windower: Windower,
    /// Audio heard and still in reach of a window; `samples[0]` is sample
    /// `start` of the dictation.
    samples: Vec<f32>,
    start: usize,
    window: Vec<f32>,
}

// SAFETY: the Core ML objects are owned by this one value and only touched
// through `&mut self`, so never from two threads at once, and Core ML's
// models and arrays are not tied to the thread that made them.
unsafe impl Send for CoreMl {}

impl CoreMl {
    pub fn load(models: &Path, latency: u32) -> Result<CoreMl> {
        let dir = models.join(DIR);
        let layout = layout(latency);
        let encoder_path = dir.join(encoder_file(layout));
        if !encoder_path.join("weights/weight.bin").exists() {
            anyhow::bail!(
                "the Core ML model is not in {}; run `voice models listen --fetch`",
                dir.display()
            );
        }
        let started = Instant::now();
        let pieces = vocabulary(&dir.join(VOCABULARY))?;
        let (encoder, rnnt) = autoreleasepool(|_| -> Result<_> {
            let encoder = ml::load(&encoder_path, ENCODER_UNITS)?;
            let decoder = ml::load(&dir.join(DECODER), STEP_UNITS)?;
            let joint = ml::load(&dir.join(JOINT), STEP_UNITS)?;
            Ok((encoder, Rnnt::new(decoder, joint)?))
        })?;
        tracing::info!(
            "Core ML loaded, {} ms latency, in {:.2} s",
            (layout.chunk + layout.right) * 80,
            started.elapsed().as_secs_f32()
        );
        if tracing::enabled!(tracing::Level::DEBUG) {
            match autoreleasepool(|_| ml::placement(&encoder_path, ENCODER_UNITS)) {
                Ok(p) => tracing::debug!(
                    "the encoder's {} operations: {} on the Neural Engine ({:.1}%, {:.1}% of the estimated cost), {} on the GPU, {} on the CPU",
                    p.operations(),
                    p.neural_engine,
                    100.0 * p.neural_engine_share(),
                    100.0 * p.neural_engine_cost_share(),
                    p.gpu,
                    p.cpu
                ),
                Err(e) => tracing::debug!("no compute plan for the encoder: {e:#}"),
            }
        }
        let window = layout.window_samples();
        Ok(CoreMl {
            encoder,
            names: Names {
                mel: NSString::from_str("mel"),
                mel_length: NSString::from_str("mel_length"),
                encoder: NSString::from_str("encoder"),
                encoder_length: NSString::from_str("encoder_length"),
            },
            rnnt,
            pieces,
            mel: Mel::new(window, MELS),
            layout,
            windower: Windower::new(layout),
            samples: Vec::new(),
            start: 0,
            window: vec![0.0; window],
        })
    }

    /// Where Core ML plans to run the encoder for `latency`, loaded as here
    /// (macOS 14.4 and later).
    pub fn placement(models: &Path, latency: u32) -> Result<Placement> {
        let path = models.join(DIR).join(encoder_file(layout(latency)));
        autoreleasepool(|_| ml::placement(&path, ENCODER_UNITS))
    }

    /// Run every step the audio heard allows, or, with `last`, all the rest.
    fn hear(&mut self, last: bool) -> Result<String> {
        let mut text = String::new();
        while let Some(plan) = self.windower.next(self.start + self.samples.len(), last) {
            autoreleasepool(|_| self.step(&plan, &mut text))?;
            // Drop the audio no later window reaches.
            let keep = self
                .windower
                .consumed()
                .saturating_sub(self.layout.window_samples());
            if keep > self.start {
                let drop = (keep - self.start).min(self.samples.len());
                self.samples.drain(..drop);
                self.start += drop;
            }
        }
        Ok(text)
    }

    /// Encode one window and decode its new frames into `text`.
    fn step(&mut self, plan: &Plan, text: &mut String) -> Result<()> {
        let from = plan
            .start
            .checked_sub(self.start)
            .context("a streaming window starts before the audio kept")?;
        let valid = plan.end - plan.start;
        self.window.fill(0.0);
        self.window[..valid].copy_from_slice(&self.samples[from..from + valid]);
        let frames = self.mel.frames();
        let (features, valid_frames) = self.mel.features(&self.window, valid);
        let mel = ml::array_f32(&[1, MELS, frames], features)?;
        let length = ml::array_i32(&[1], &[valid_frames as i32])?;
        let out = ml::predict(
            &self.encoder,
            &[(&self.names.mel, &mel), (&self.names.mel_length, &length)],
        )?;
        let (encoded, dims) = ml::read_f32(&*ml::output(&out, &self.names.encoder)?)?;
        let [_, dim, total] = dims[..] else {
            anyhow::bail!("the encoder gave an output of shape {dims:?}");
        };
        let reported = ml::read_i32(&*ml::output(&out, &self.names.encoder_length)?)?;
        let encoded_frames = reported
            .first()
            .map_or(0, |&n| n.max(0) as usize)
            .min(total);
        let Some(range) = self.windower.decode_range(encoded_frames, plan) else {
            return Ok(());
        };
        for token in self.rnnt.decode(&encoded, dim, total, range)? {
            if let Some(piece) = self.pieces.get(token as usize) {
                text.push_str(piece);
            }
        }
        Ok(())
    }
}

/// The SentencePiece vocabulary, by id, with `▁` as a space.
fn vocabulary(path: &Path) -> Result<Vec<String>> {
    let read = || -> Result<Vec<String>> {
        let map: HashMap<String, String> = serde_json::from_str(&std::fs::read_to_string(path)?)?;
        let mut pieces = vec![String::new(); map.len()];
        for (id, piece) in map {
            let id: usize = id.parse()?;
            if id >= pieces.len() {
                pieces.resize(id + 1, String::new());
            }
            pieces[id] = piece.replace('\u{2581}', " ");
        }
        Ok(pieces)
    };
    read().with_context(|| format!("reading {}", path.display()))
}

impl Recognizer for CoreMl {
    fn name(&self) -> &'static str {
        "Core ML"
    }

    fn reset(&mut self) {
        self.samples.clear();
        self.start = 0;
        self.windower.reset();
        self.rnnt.reset();
    }

    fn push(&mut self, samples: &[f32]) -> Result<String> {
        self.samples.extend_from_slice(samples);
        self.hear(false)
    }

    fn finish(&mut self) -> Result<String> {
        let text = self.hear(true);
        self.reset();
        text
    }
}
