//! Parakeet TDT v3 through Core ML, the encoder on the Neural Engine, with
//! FluidInference's conversion of NVIDIA's batch model: a preprocessor
//! that makes the mel spectrogram, the encoder, the prediction network
//! and a joint that decides the token and its duration itself. Ported
//! from FluidAudio's `AsrManager` and `TdtModelInference` (Apache-2.0,
//! <https://github.com/FluidInference/FluidAudio>); the decoding loop is
//! `tdt`'s.

use super::tdt::{Backend, DURATIONS, Decision, Encoded, HIDDEN, LAYERS, State, Tdt};
use super::window::Layout;
use anyhow::{Context, Result};
use common::coreml as ml;
pub use common::coreml::Placement;
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_ml::{MLComputeUnits, MLModel, MLMultiArray};
use objc2_foundation::NSString;
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

/// The directory, under the models directory, that holds the export.
pub const DIR: &str = "parakeet-tdt-0.6b-v3-coreml";

const PREPROCESSOR: &str = "Preprocessor.mlmodelc";
const ENCODER: &str = "Encoder.mlmodelc";
const DECODER: &str = "Decoder.mlmodelc";
const JOINT: &str = "JointDecision.mlmodelc";
const VOCABULARY: &str = "parakeet_v3_vocab.json";

/// The export's input: 15 s, whatever is heard.
const SAMPLES: usize = 240_000;

/// The encoder runs on the Neural Engine. The preprocessor's operations
/// all land on the CPU anyway, and the prediction network and joint take
/// tiny steps, one per frame or token, that are quicker there.
const ENCODER_UNITS: MLComputeUnits = MLComputeUnits::CPUAndNeuralEngine;
const CPU: MLComputeUnits = MLComputeUnits::CPUOnly;

struct Names {
    audio_signal: Retained<NSString>,
    audio_length: Retained<NSString>,
    mel: Retained<NSString>,
    mel_length: Retained<NSString>,
    encoder: Retained<NSString>,
    encoder_length: Retained<NSString>,
    targets: Retained<NSString>,
    target_length: Retained<NSString>,
    h_in: Retained<NSString>,
    c_in: Retained<NSString>,
    decoder: Retained<NSString>,
    h_out: Retained<NSString>,
    c_out: Retained<NSString>,
    encoder_step: Retained<NSString>,
    decoder_step: Retained<NSString>,
    token_id: Retained<NSString>,
    duration: Retained<NSString>,
}

/// The prediction network's output for `last` fed from `state`, and its
/// state after: what every blank on the way to the next token reuses.
struct Prediction {
    last: i32,
    state: State,
    output: Retained<MLMultiArray>,
    next: State,
}

pub struct CoreMl {
    name: &'static str,
    preprocessor: Retained<MLModel>,
    encoder: Retained<MLModel>,
    decoder: Retained<MLModel>,
    joint: Retained<MLModel>,
    names: Names,
    audio: Vec<f32>,
    prediction: Option<Prediction>,
}

// SAFETY: the Core ML objects are owned by this one value and only touched
// through `&mut self`, so never from two threads at once, and Core ML's
// models and arrays are not tied to the thread that made them.
unsafe impl Send for CoreMl {}

impl CoreMl {
    pub fn load(models: &Path) -> Result<CoreMl> {
        CoreMl::open(&models.join(DIR), JOINT, "Parakeet TDT v3 on Core ML")
    }

    /// An export like v3's in `dir`, with `joint` its joint, named `label`:
    /// v3's own, or Parakeet Ultra's, whose inputs and outputs are v3's.
    pub(crate) fn open(dir: &Path, joint: &str, label: &'static str) -> Result<CoreMl> {
        if !dir.join(ENCODER).join("weights/weight.bin").exists() {
            anyhow::bail!(
                "the Core ML model is not in {}; run `callbox models dictation --fetch`",
                dir.display()
            );
        }
        let started = Instant::now();
        let (preprocessor, encoder, decoder, joint) = autoreleasepool(|_| -> Result<_> {
            Ok((
                ml::load(&dir.join(PREPROCESSOR), CPU)?,
                ml::load(&dir.join(ENCODER), ENCODER_UNITS)?,
                ml::load(&dir.join(DECODER), CPU)?,
                ml::load(&dir.join(joint), CPU)?,
            ))
        })?;
        tracing::info!("{label} loaded in {:.2} s", started.elapsed().as_secs_f32());
        let name = NSString::from_str;
        Ok(CoreMl {
            name: label,
            preprocessor,
            encoder,
            decoder,
            joint,
            names: Names {
                audio_signal: name("audio_signal"),
                audio_length: name("audio_length"),
                mel: name("mel"),
                mel_length: name("mel_length"),
                encoder: name("encoder"),
                encoder_length: name("encoder_length"),
                targets: name("targets"),
                target_length: name("target_length"),
                h_in: name("h_in"),
                c_in: name("c_in"),
                decoder: name("decoder"),
                h_out: name("h_out"),
                c_out: name("c_out"),
                encoder_step: name("encoder_step"),
                decoder_step: name("decoder_step"),
                token_id: name("token_id"),
                duration: name("duration"),
            },
            audio: vec![0.0; SAMPLES],
            prediction: None,
        })
    }

    /// Where Core ML plans to run the encoder, loaded as here (macOS 14.4
    /// and later).
    pub fn placement(models: &Path) -> Result<Placement> {
        let path = models.join(DIR).join(ENCODER);
        autoreleasepool(|_| ml::placement(&path, ENCODER_UNITS))
    }

    /// The prediction network and the joint, for a caller that decodes
    /// with them itself.
    pub(crate) fn steps(&self) -> (Retained<MLModel>, Retained<MLModel>) {
        (self.decoder.clone(), self.joint.clone())
    }

    /// Run the prediction network for `last` from `state`, unless it was
    /// just run for them.
    fn predict(&mut self, last: i32, state: &State) -> Result<&Prediction> {
        let cached = self
            .prediction
            .as_ref()
            .is_some_and(|p| p.last == last && p.state == *state);
        if !cached {
            let shape = [LAYERS, 1, HIDDEN];
            let targets = ml::array_i32(&[1, 1], &[last])?;
            let length = ml::array_i32(&[1], &[1])?;
            let h = ml::array_f32(&shape, &state.h)?;
            let c = ml::array_f32(&shape, &state.c)?;
            let out = ml::predict(
                &self.decoder,
                &[
                    (&self.names.targets, &targets),
                    (&self.names.target_length, &length),
                    (&self.names.h_in, &h),
                    (&self.names.c_in, &c),
                ],
            )?;
            let next = State {
                h: ml::read_f32(&*ml::output(&out, &self.names.h_out)?)?.0,
                c: ml::read_f32(&*ml::output(&out, &self.names.c_out)?)?.0,
            };
            self.prediction = Some(Prediction {
                last,
                state: state.clone(),
                output: ml::output(&out, &self.names.decoder)?,
                next,
            });
        }
        Ok(self.prediction.as_ref().expect("just made"))
    }
}

impl Backend for CoreMl {
    fn name(&self) -> &'static str {
        self.name
    }

    fn encode(&mut self, window: &[f32], valid: usize) -> Result<Encoded> {
        autoreleasepool(|_| {
            let n = window.len().min(SAMPLES);
            self.audio.fill(0.0);
            self.audio[..n].copy_from_slice(&window[..n]);
            let audio = ml::array_f32(&[1, SAMPLES], &self.audio)?;
            let length = ml::array_i32(&[1], &[valid.min(SAMPLES) as i32])?;
            let out = ml::predict(
                &self.preprocessor,
                &[
                    (&self.names.audio_signal, &audio),
                    (&self.names.audio_length, &length),
                ],
            )?;
            let mel = ml::refloat(&*ml::output(&out, &self.names.mel)?)?;
            let mel_length = ml::output(&out, &self.names.mel_length)?;
            let out = ml::predict(
                &self.encoder,
                &[
                    (&self.names.mel, &mel),
                    (&self.names.mel_length, &mel_length),
                ],
            )?;
            let (data, dims) = ml::read_f32(&*ml::output(&out, &self.names.encoder)?)?;
            let [_, dim, frames] = dims[..] else {
                anyhow::bail!("the encoder gave an output of shape {dims:?}");
            };
            let reported = ml::read_i32(&*ml::output(&out, &self.names.encoder_length)?)?;
            let valid = reported
                .first()
                .map_or(0, |&n| n.max(0) as usize)
                .min(frames);
            Ok(Encoded {
                data,
                dim,
                frames,
                valid,
            })
        })
    }

    fn joint(&mut self, frame: &[f32], last: i32, state: &State) -> Result<Decision> {
        autoreleasepool(|_| {
            let step = ml::array_f32(&[1, frame.len(), 1], frame)?;
            let prediction = self.predict(last, state)?;
            let (output, next) = (prediction.output.clone(), prediction.next.clone());
            let out = ml::predict(
                &self.joint,
                &[
                    (&self.names.encoder_step, &step),
                    (&self.names.decoder_step, &output),
                ],
            )?;
            let first = |name: &NSString| -> Result<i32> {
                ml::read_i32(&*ml::output(&out, name)?)?
                    .first()
                    .copied()
                    .with_context(|| format!("the joint gave no {name}"))
            };
            let token = first(&self.names.token_id)?;
            let bin = first(&self.names.duration)?;
            let duration = *usize::try_from(bin)
                .ok()
                .and_then(|bin| DURATIONS.get(bin))
                .with_context(|| format!("the joint gave duration bin {bin}"))?;
            Ok(Decision {
                token,
                duration,
                state: next,
            })
        })
    }
}

/// Load v3 to stream with `layout`, its vocabulary beside it.
pub fn load(models: &Path, layout: Layout) -> Result<Tdt<CoreMl>> {
    let backend = CoreMl::load(models)?;
    let pieces = vocabulary(&models.join(DIR).join(VOCABULARY))?;
    Ok(Tdt::new(backend, pieces, layout))
}

/// A SentencePiece vocabulary as FluidInference ships it, a map of id to
/// piece, by id, with `▁` as a space.
pub(crate) fn vocabulary(path: &Path) -> Result<Vec<String>> {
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
