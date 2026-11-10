//! Parakeet Unified through Core ML, the encoder on the Neural Engine, with
//! FluidInference's converted models.
//!
//! A port of the streaming half of FluidAudio's Parakeet Unified manager
//! (`StreamingUnifiedAsrManager` and the windower, RNN-T decoder and mel
//! extractor beside it), Apache-2.0, <https://github.com/FluidInference/FluidAudio>.
//! The encoder is stateless: each step encodes 5.6 s of left context, the
//! new chunk and its right context, with the chunked attention baked into
//! the export; only the decoder's state runs on from one step to the next.
//!
//! Beside it, if asked, the offline encoder, which hears up to 15 s at
//! once with full attention, every frame with all the others in view: a
//! dictation that fits is heard again with it once it ends
//! (`crate::fix`), through the same mel front end, decoder and
//! vocabulary.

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

/// The offline encoder, which hears a whole dictation of up to
/// `OFFLINE_SAMPLES`, and its weights, which are fetched last.
const OFFLINE: &str = "parakeet_unified_encoder_int8.mlmodelc";
pub const OFFLINE_MARKER: &str = "parakeet_unified_encoder_int8.mlmodelc/weights/weight.bin";
/// The audio it hears at once, 15 s, as the export has it baked in.
pub const OFFLINE_SAMPLES: usize = 240_000;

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
    /// The offline encoder and the dictation it is to hear again, if
    /// loaded.
    offline: Option<Offline>,
}

/// The offline encoder, and the dictation it hears again.
struct Offline {
    encoder: Retained<MLModel>,
    mel: Mel,
    window: Vec<f32>,
    whole: Whole,
    pending: Pending<Step>,
}

/// A dictation's audio as heard, kept while it fits the offline window.
#[derive(Default)]
struct Whole {
    samples: Vec<f32>,
    /// Samples heard, kept or not.
    heard: usize,
}

impl Whole {
    fn push(&mut self, samples: &[f32]) {
        self.heard += samples.len();
        if self.heard > OFFLINE_SAMPLES {
            self.samples = Vec::new();
        } else {
            self.samples.extend_from_slice(samples);
        }
    }

    /// The dictation, unless it ran past the window; either way it is
    /// forgotten.
    fn take(&mut self) -> Option<Vec<f32>> {
        let heard = std::mem::take(&mut self.heard);
        let samples = std::mem::take(&mut self.samples);
        if heard > OFFLINE_SAMPLES {
            tracing::debug!(
                "not heard again: {:.1} s, over the {} s the offline encoder hears",
                heard as f32 / 16_000.0,
                OFFLINE_SAMPLES / 16_000
            );
            return None;
        }
        Some(samples)
    }
}

// SAFETY: the Core ML objects are owned by this one value and only touched
// through `&mut self`, so never from two threads at once, and Core ML's
// models and arrays are not tied to the thread that made them.
unsafe impl Send for CoreMl {}

impl CoreMl {
    /// The streaming recogniser, and with `reread` the offline encoder.
    pub fn load(models: &Path, reread: bool) -> Result<CoreMl> {
        let dir = models.join(DIR);
        let encoder_path = dir.join(ENCODER);
        let mut markers = vec![MARKER];
        if reread {
            markers.push(OFFLINE_MARKER);
        }
        if markers.iter().any(|marker| !dir.join(marker).exists()) {
            anyhow::bail!(
                "the Core ML model is not in {}; run `voice models dictation --fetch`",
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
        let offline = if reread {
            let started = Instant::now();
            let encoder = autoreleasepool(|_| ml::load(&dir.join(OFFLINE), ENCODER_UNITS))?;
            tracing::info!(
                "Parakeet Unified's offline encoder loaded in {:.2} s",
                started.elapsed().as_secs_f32()
            );
            Some(Offline {
                encoder,
                mel: Mel::new(OFFLINE_SAMPLES, MELS),
                window: vec![0.0; OFFLINE_SAMPLES],
                whole: Whole::default(),
                pending: Pending::new(Terms::compile(&Vocabulary::default(), &pieces), bias::BOOST),
            })
        } else {
            None
        };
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
            offline,
        })
    }

    /// Where Core ML plans to run the encoder, loaded as here (macOS 14.4
    /// and later).
    pub fn placement(models: &Path) -> Result<Placement> {
        let path = models.join(DIR).join(ENCODER);
        autoreleasepool(|_| ml::placement(&path, ENCODER_UNITS))
    }

    /// Forget the stream, for the next dictation.
    fn forget_stream(&mut self) {
        self.samples.clear();
        self.start = 0;
        self.windower.reset();
        self.rnnt.reset();
        self.pending.reset();
        self.frames.clear();
        self.first_frame = 0;
        self.decoded = 0;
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
        let (encoded, dim, total, encoded_frames) = encode(
            &self.encoder,
            &self.names,
            &mut self.mel,
            &self.window,
            valid,
        )?;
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

    /// The dictation kept, heard again whole by the offline encoder, if
    /// it is loaded and the dictation fits.
    fn hear_again(&mut self) -> Result<Option<String>> {
        let Some(offline) = self.offline.as_mut() else {
            return Ok(None);
        };
        let Some(samples) = offline.whole.take() else {
            return Ok(None);
        };
        if samples.is_empty() {
            return Ok(None);
        }
        let started = Instant::now();
        offline.window.fill(0.0);
        offline.window[..samples.len()].copy_from_slice(&samples);
        let (encoded, dim, total, n) = encode(
            &offline.encoder,
            &self.names,
            &mut offline.mel,
            &offline.window,
            samples.len(),
        )?;
        let encoding = started.elapsed();
        let frames: Vec<Retained<MLMultiArray>> = (0..n)
            .map(|t| Rnnt::frame(&encoded, dim, total, t))
            .collect::<Result<_>>()?;
        // A decoder of its own state, from the start, as the stream's was.
        self.rnnt.reset();
        let tokens = self.rnnt.decode(&frames);
        self.rnnt.reset();
        offline.pending.reset();
        for token in tokens? {
            offline.pending.push(Token {
                id: token.id,
                frame: token.frame,
                state: token.step,
            });
        }
        let mut scorer = Scorer {
            rnnt: &self.rnnt,
            frames: &frames,
            first: 0,
        };
        let text = offline.pending.resolve(&mut scorer, n, Flow::Final);
        offline.pending.reset();
        tracing::debug!(
            "heard {:.1} s again in {} ms, {} ms of it encoding",
            samples.len() as f32 / 16_000.0,
            started.elapsed().as_millis(),
            encoding.as_millis()
        );
        text.map(Some)
    }
}

/// `window`, of which the first `valid` samples are audio, through
/// `encoder`: its output, `dim` values a frame over `total` frames
/// (row-major `[dim, total]`), and the frames it calls valid.
fn encode(
    encoder: &MLModel,
    names: &Names,
    mel: &mut Mel,
    window: &[f32],
    valid: usize,
) -> Result<(Vec<f32>, usize, usize, usize)> {
    let frames = mel.frames();
    let (features, valid_frames) = mel.features(window, valid);
    let mel = ml::array_f32(&[1, MELS, frames], features)?;
    let length = ml::array_i32(&[1], &[valid_frames as i32])?;
    let out = ml::predict(encoder, &[(&names.mel, &mel), (&names.mel_length, &length)])?;
    let (encoded, dims) = ml::read_f32(&*ml::output(&out, &names.encoder)?)?;
    let [_, dim, total] = dims[..] else {
        anyhow::bail!("the encoder gave an output of shape {dims:?}");
    };
    let reported = ml::read_i32(&*ml::output(&out, &names.encoder_length)?)?;
    let encoded_frames = reported
        .first()
        .map_or(0, |&n| n.max(0) as usize)
        .min(total);
    Ok((encoded, dim, total, encoded_frames))
}

impl Recognizer for CoreMl {
    fn name(&self) -> &'static str {
        "Parakeet Unified on Core ML"
    }

    fn reset(&mut self) {
        self.forget_stream();
        if let Some(offline) = self.offline.as_mut() {
            offline.whole = Whole::default();
        }
    }

    fn bias(&mut self, vocabulary: &Vocabulary) {
        self.pending = Pending::new(Terms::compile(vocabulary, &self.pieces), bias::BOOST);
        if let Some(offline) = self.offline.as_mut() {
            offline.pending = Pending::new(Terms::compile(vocabulary, &self.pieces), bias::BOOST);
        }
    }

    fn push(&mut self, samples: &[f32]) -> Result<String> {
        if let Some(offline) = self.offline.as_mut() {
            offline.whole.push(samples);
        }
        self.samples.extend_from_slice(samples);
        self.hear(false)
    }

    /// The stream is heard out and forgotten; the dictation is kept for
    /// `reread` until the next `reset`.
    fn finish(&mut self) -> Result<String> {
        let text = self.hear(true);
        self.forget_stream();
        text
    }

    fn reread(&mut self) -> Result<Option<String>> {
        autoreleasepool(|_| self.hear_again())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::window::Layout;

    /// The offline encoder hears 15 s at once: 1,501 mel frames, as its
    /// export takes them.
    #[test]
    fn the_offline_encoder_hears_15_s() {
        assert_eq!(OFFLINE_SAMPLES, 15 * 16_000);
        assert_eq!(Mel::new(OFFLINE_SAMPLES, MELS).frames(), 1_501);
        assert_eq!(OFFLINE_MARKER, format!("{OFFLINE}/weights/weight.bin"));
    }

    #[test]
    fn a_dictation_is_kept_while_it_fits_the_window() {
        let mut whole = Whole::default();
        whole.push(&[0.5; 1_000]);
        whole.push(&[0.25; OFFLINE_SAMPLES - 1_000]);
        let kept = whole.take().unwrap();
        assert_eq!(kept.len(), OFFLINE_SAMPLES);
        assert_eq!((kept[0], kept[OFFLINE_SAMPLES - 1]), (0.5, 0.25));
        assert_eq!(whole.take(), Some(vec![]), "taken once");
    }

    #[test]
    fn a_dictation_past_the_window_is_not_kept() {
        let mut whole = Whole::default();
        whole.push(&[0.5; OFFLINE_SAMPLES]);
        whole.push(&[0.5; 1]);
        assert!(whole.samples.is_empty(), "let go of at once");
        whole.push(&[0.5; 160]);
        assert_eq!(whole.take(), None);
        whole.push(&[0.5; 160]);
        assert_eq!(whole.take().map(|s| s.len()), Some(160), "the next is kept");
    }

    #[test]
    fn the_encoder_is_the_export_for_the_window_heard() {
        let Layout { left, chunk, right } = LAYOUT;
        let name =
            format!("parakeet_unified_encoder_streaming_{left}_{chunk}_{right}_int8.mlmodelc");
        assert_eq!(ENCODER, name);
        assert_eq!(MARKER, format!("{ENCODER}/weights/weight.bin"));
    }
}
