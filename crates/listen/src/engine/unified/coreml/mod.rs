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

use super::LAYOUT;
use crate::engine::Recognizer;
use crate::engine::bias::{self, Flow, Pending, Terms, Token};
use crate::engine::window::{Plan, Windower};
use crate::vocabulary::Vocabulary;
use anyhow::{Context, Result};
use common::coreml as ml;
pub use common::coreml::Placement;
use mel::Mel;
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_ml::{MLComputeUnits, MLModel, MLMultiArray};
use objc2_foundation::NSString;
use rnnt::{Rnnt, Scorer, Step};
use std::path::Path;
use std::time::Instant;

/// The directory, under the models directory, that holds the export.
pub const DIR: &str = "parakeet-unified-en-0.6b-coreml";

const MELS: usize = 128;
const DECODER: &str = "parakeet_unified_decoder.mlmodelc";
const JOINT: &str = "parakeet_unified_joint_decision_single_step.mlmodelc";
const VOCABULARY: &str = "vocab.json";

/// The streaming encoder exported for `LAYOUT`, which has the window baked
/// in, and its weights, which are fetched last.
const ENCODER: &str = "parakeet_unified_encoder_streaming_70_7_7_int8.mlmodelc";
pub const MARKER: &str =
    "parakeet_unified_encoder_streaming_70_7_7_int8.mlmodelc/weights/weight.bin";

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
    windower: Windower,
    /// Audio heard and still in reach of a window; `samples[0]` is sample
    /// `start` of the dictation.
    samples: Vec<f32>,
    start: usize,
    window: Vec<f32>,
    /// Words decoded and held for the vocabulary, and the encoder frames
    /// they may be scored on; `frames[0]` is frame `first_frame`.
    pending: Pending<Step>,
    frames: Vec<Retained<MLMultiArray>>,
    first_frame: usize,
    /// Encoder frames decoded so far.
    decoded: usize,
}

// SAFETY: the Core ML objects are owned by this one value and only touched
// through `&mut self`, so never from two threads at once, and Core ML's
// models and arrays are not tied to the thread that made them.
unsafe impl Send for CoreMl {}

impl CoreMl {
    pub fn load(models: &Path) -> Result<CoreMl> {
        let dir = models.join(DIR);
        let encoder_path = dir.join(ENCODER);
        if !dir.join(MARKER).exists() {
            anyhow::bail!(
                "the Core ML model is not in {}; run `voice models listen --fetch`",
                dir.display()
            );
        }
        let started = Instant::now();
        let pieces = crate::engine::coreml::vocabulary(&dir.join(VOCABULARY))?;
        let (encoder, rnnt) = autoreleasepool(|_| -> Result<_> {
            let encoder = ml::load(&encoder_path, ENCODER_UNITS)?;
            let decoder = ml::load(&dir.join(DECODER), STEP_UNITS)?;
            let joint = ml::load(&dir.join(JOINT), STEP_UNITS)?;
            Ok((encoder, Rnnt::new(decoder, joint)?))
        })?;
        tracing::info!(
            "Parakeet Unified loaded through Core ML in {:.2} s",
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
        let window = LAYOUT.window_samples();
        let pending = Pending::new(Terms::compile(&Vocabulary::default(), &pieces), bias::BOOST);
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
            windower: Windower::new(LAYOUT),
            samples: Vec::new(),
            start: 0,
            window: vec![0.0; window],
            pending,
            frames: Vec::new(),
            first_frame: 0,
            decoded: 0,
        })
    }

    /// Where Core ML plans to run the encoder, loaded as here (macOS 14.4
    /// and later).
    pub fn placement(models: &Path) -> Result<Placement> {
        let path = models.join(DIR).join(ENCODER);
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
                .saturating_sub(LAYOUT.window_samples());
            if keep > self.start {
                let drop = (keep - self.start).min(self.samples.len());
                self.samples.drain(..drop);
                self.start += drop;
            }
        }
        if last {
            autoreleasepool(|_| self.resolve(Flow::Final, &mut text))?;
        }
        Ok(text)
    }

    /// Give out the words that need wait no longer, and drop the frames no
    /// word held still needs.
    fn resolve(&mut self, flow: Flow, text: &mut String) -> Result<()> {
        let started = Instant::now();
        let mut scorer = Scorer {
            rnnt: &self.rnnt,
            frames: &self.frames,
            first: self.first_frame,
        };
        let out = self.pending.resolve(&mut scorer, self.decoded, flow)?;
        let took = started.elapsed();
        if took.as_millis() >= 20 {
            tracing::debug!("rescoring the vocabulary took {} ms", took.as_millis());
        }
        text.push_str(&out);
        let keep = self.pending.first_frame(self.decoded);
        if keep > self.first_frame {
            let drop = (keep - self.first_frame).min(self.frames.len());
            self.frames.drain(..drop);
            self.first_frame += drop;
        }
        Ok(())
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
        let first = plan.start_frame + range.start;
        let frames: Vec<Retained<MLMultiArray>> = range
            .clone()
            .map(|t| Rnnt::frame(&encoded, dim, total, t))
            .collect::<Result<_>>()?;
        let tokens = self.rnnt.decode(&frames)?;
        if self.frames.is_empty() {
            self.first_frame = first;
        }
        self.frames.extend(frames);
        self.decoded = plan.start_frame + range.end;
        let flow = if tokens.is_empty() {
            Flow::Paused
        } else {
            Flow::Streaming
        };
        for token in tokens {
            self.pending.push(Token {
                id: token.id,
                frame: first + token.frame,
                state: token.step,
            });
        }
        self.resolve(flow, text)
    }
}

impl Recognizer for CoreMl {
    fn name(&self) -> &'static str {
        "Parakeet Unified on Core ML"
    }

    fn reset(&mut self) {
        self.samples.clear();
        self.start = 0;
        self.windower.reset();
        self.rnnt.reset();
        self.pending.reset();
        self.frames.clear();
        self.first_frame = 0;
        self.decoded = 0;
    }

    fn bias(&mut self, vocabulary: &Vocabulary) {
        self.pending = Pending::new(Terms::compile(vocabulary, &self.pieces), bias::BOOST);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::window::Layout;

    #[test]
    fn the_encoder_is_the_export_for_the_window_heard() {
        let Layout { left, chunk, right } = LAYOUT;
        let name =
            format!("parakeet_unified_encoder_streaming_{left}_{chunk}_{right}_int8.mlmodelc");
        assert_eq!(ENCODER, name);
        assert_eq!(MARKER, format!("{ENCODER}/weights/weight.bin"));
    }
}
