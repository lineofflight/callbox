//! Kokoro through Core ML, its vocoder on the Neural Engine. The model is
//! FluidInference's conversion, `FluidInference/kokoro-82m-coreml` on
//! Hugging Face (Apache-2.0), of laishere's split of Kokoro into 7
//! stages (<https://github.com/laishere/kokoro-coreml>, MIT), each
//! compiled for Core ML; this runs them as FluidAudio's
//! `KokoroAneSynthesizer` does (<https://github.com/FluidInference/FluidAudio>,
//! Apache-2.0). Text becomes phonemes as it does for the ONNX model: this
//! takes the token ids and a voice's style row, as that does.
//!
//! The stages, in order: Albert reads the ids; PostAlbert gives each a
//! duration in 25 ms frames and the text's features; Alignment spreads
//! them over the frames; Prosody predicts pitch and noise; Noise builds
//! the source from the pitch; the Vocoder makes the spectrum; the Tail's
//! inverse STFT makes 24 kHz audio. The half-precision stages are offered
//! the Neural Engine, which takes the Vocoder, most of the work, and
//! leaves the rest, whose shapes change with every sentence, to the CPU.
//! Noise and the Tail are single precision, which the Neural Engine
//! lacks.

use super::kokoro::TooLong;
use crate::models::COREML_STAGES;
use anyhow::{Context, Result, ensure};
use common::coreml as ml;
pub use common::coreml::Placement;
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_ml::{MLComputeUnits, MLFeatureProvider, MLModel, MLMultiArray};
use objc2_foundation::NSString;
use std::path::Path;
use std::time::Instant;

/// The frames the exports can hold: 50 s of speech.
pub const MAX_FRAMES: usize = 2000;
/// The tokens a chunk may hold, its pads included.
pub const MAX_TOKENS: usize = 512;
/// Samples the Tail gives for each frame, at 24 kHz.
const SAMPLES_PER_FRAME: usize = 600;
const STYLE_HALF: usize = 128;

/// Where Noise and the Tail, the single-precision stages, run. FluidAudio
/// sends them to the GPU on macOS 26 and before and to the CPU from 27
/// on, where the GPU path aborts the process now and then (its #843).
pub const FP32_UNITS: MLComputeUnits = MLComputeUnits::CPUOnly;

/// The stages, each a model of its own, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Albert,
    PostAlbert,
    Alignment,
    Prosody,
    Noise,
    Vocoder,
    Tail,
}

impl Stage {
    pub const ALL: [Stage; 7] = [
        Stage::Albert,
        Stage::PostAlbert,
        Stage::Alignment,
        Stage::Prosody,
        Stage::Noise,
        Stage::Vocoder,
        Stage::Tail,
    ];

    /// The compiled model's directory in the chain's.
    pub fn file(self) -> &'static str {
        COREML_STAGES[self as usize]
    }

    pub fn name(self) -> &'static str {
        match self {
            Stage::Albert => "Albert",
            Stage::PostAlbert => "PostAlbert",
            Stage::Alignment => "Alignment",
            Stage::Prosody => "Prosody",
            Stage::Noise => "Noise",
            Stage::Vocoder => "Vocoder",
            Stage::Tail => "Tail",
        }
    }

    /// Where Core ML may run it, the single-precision stages on `fp32`.
    pub fn units(self, fp32: MLComputeUnits) -> MLComputeUnits {
        match self {
            Stage::Noise | Stage::Tail => fp32,
            _ => MLComputeUnits::CPUAndNeuralEngine,
        }
    }
}

struct Names {
    input_ids: Retained<NSString>,
    attention_mask: Retained<NSString>,
    bert_dur: Retained<NSString>,
    style_s: Retained<NSString>,
    speed: Retained<NSString>,
    duration: Retained<NSString>,
    d: Retained<NSString>,
    t_en: Retained<NSString>,
    pred_dur: Retained<NSString>,
    en: Retained<NSString>,
    asr: Retained<NSString>,
    f0: Retained<NSString>,
    n: Retained<NSString>,
    f0_curve: Retained<NSString>,
    n_pred: Retained<NSString>,
    style_timbre: Retained<NSString>,
    x_source_0: Retained<NSString>,
    x_source_1: Retained<NSString>,
    x_pre: Retained<NSString>,
    audio: Retained<NSString>,
}

impl Names {
    fn new() -> Self {
        let s = NSString::from_str;
        Self {
            input_ids: s("input_ids"),
            attention_mask: s("attention_mask"),
            bert_dur: s("bert_dur"),
            style_s: s("style_s"),
            speed: s("speed"),
            duration: s("duration"),
            d: s("d"),
            t_en: s("t_en"),
            pred_dur: s("pred_dur"),
            en: s("en"),
            asr: s("asr"),
            f0: s("F0"),
            n: s("N"),
            f0_curve: s("F0_curve"),
            n_pred: s("N_pred"),
            style_timbre: s("style_timbre"),
            x_source_0: s("x_source_0"),
            x_source_1: s("x_source_1"),
            x_pre: s("x_pre"),
            audio: s("audio"),
        }
    }
}

/// How long each stage took, in ms, for the log.
#[derive(Default)]
struct Took([f64; 7]);

pub struct CoreMl {
    models: Vec<Retained<MLModel>>,
    names: Names,
}

// SAFETY: Core ML's models may be used from any thread, and the arrays
// made here never leave the call that makes them; `Kokoro` holds this
// behind a mutex besides.
unsafe impl Send for CoreMl {}

impl CoreMl {
    /// Loads the chain in `dir`, the cache directory, where `voice models
    /// say --fetch` puts it.
    pub fn load(dir: &Path) -> Result<Self> {
        Self::load_on(dir, FP32_UNITS)
    }

    /// As `load`, with Noise and the Tail on `fp32`.
    pub fn load_on(dir: &Path, fp32: MLComputeUnits) -> Result<Self> {
        let dir = dir.join(crate::models::COREML_DIR);
        ensure!(
            crate::models::coreml_present(dir.parent().unwrap_or(&dir)),
            "the Core ML model is not whole in {}; run `voice models say --fetch`",
            dir.display()
        );
        let started = Instant::now();
        let models = autoreleasepool(|_| {
            Stage::ALL
                .iter()
                .map(|&stage| ml::load(&dir.join(stage.file()), stage.units(fp32)))
                .collect::<Result<Vec<_>>>()
        })?;
        tracing::info!(
            "Kokoro's Core ML chain loaded in {:.2} s",
            started.elapsed().as_secs_f32()
        );
        Ok(Self {
            models,
            names: Names::new(),
        })
    }

    /// Where Core ML plans to run each stage, loaded as `load` loads it
    /// (macOS 14.4 and later).
    pub fn placements(dir: &Path) -> Result<Vec<(Stage, Placement)>> {
        let dir = dir.join(crate::models::COREML_DIR);
        Stage::ALL
            .iter()
            .map(|&stage| {
                let placement = autoreleasepool(|_| {
                    ml::placement(&dir.join(stage.file()), stage.units(FP32_UNITS))
                })
                .with_context(|| format!("the compute plan for {}", stage.name()))?;
                Ok((stage, placement))
            })
            .collect()
    }

    /// The audio for `ids`, unpadded, in `style`, a voice's 256-value
    /// row, at `speed`; `TooLong` when the speech would run past
    /// `MAX_FRAMES`.
    pub fn run(&self, ids: &[i64], style: &[f32], speed: f32) -> Result<Vec<f32>> {
        ensure!(
            ids.len() + 2 <= MAX_TOKENS,
            "a chunk of {} tokens exceeds the chain's {}",
            ids.len(),
            MAX_TOKENS - 2
        );
        ensure!(style.len() == 2 * STYLE_HALF, "a style row has 256 values");
        autoreleasepool(|_| self.chain(ids, style, speed))
    }

    fn predict(
        &self,
        stage: Stage,
        inputs: &[(&NSString, &MLMultiArray)],
        took: &mut Took,
    ) -> Result<Output> {
        let started = Instant::now();
        let out = ml::predict(&self.models[stage as usize], inputs)
            .with_context(|| format!("Kokoro's {} stage", stage.name()))?;
        took.0[stage as usize] = started.elapsed().as_secs_f64() * 1e3;
        Ok(out)
    }

    fn chain(&self, ids: &[i64], style: &[f32], speed: f32) -> Result<Vec<f32>> {
        let names = &self.names;
        let mut took = Took::default();
        let n = ids.len() + 2;
        let mut padded = Vec::with_capacity(n);
        padded.push(0);
        padded.extend(ids.iter().map(|&t| t as i32));
        padded.push(0);
        let input_ids = ml::array_i32(&[1, n], &padded)?;
        let mask = ml::array_i32(&[1, n], &vec![1; n])?;
        let (timbre, style_s) = style.split_at(STYLE_HALF);
        let style_s = ml::array_half(&[1, STYLE_HALF], style_s)?;
        let speed = ml::array_half(&[1], &[speed])?;

        let out = self.predict(
            Stage::Albert,
            &[
                (&names.input_ids, &input_ids),
                (&names.attention_mask, &mask),
            ],
            &mut took,
        )?;
        let bert_dur = half_of(&out, &names.bert_dur)?;

        let out = self.predict(
            Stage::PostAlbert,
            &[
                (&names.bert_dur, &bert_dur),
                (&names.input_ids, &input_ids),
                (&names.style_s, &style_s),
                (&names.speed, &speed),
                (&names.attention_mask, &mask),
            ],
            &mut took,
        )?;
        let (duration, _) = floats_of(&out, &names.duration)?;
        let pred_dur = durations(&duration)?;
        let frames: usize = pred_dur.iter().map(|&d| d as usize).sum();
        if frames > MAX_FRAMES {
            return Err(TooLong {
                frames,
                limit: MAX_FRAMES,
            }
            .into());
        }
        let d = half_of(&out, &names.d)?;
        let t_en = half_of(&out, &names.t_en)?;
        let pred_dur = ml::array_i32(&[1, n], &pred_dur)?;

        let out = self.predict(
            Stage::Alignment,
            &[
                (&names.pred_dur, &pred_dur),
                (&names.d, &d),
                (&names.t_en, &t_en),
            ],
            &mut took,
        )?;
        let en = half_of(&out, &names.en)?;
        let asr = half_of(&out, &names.asr)?;

        let out = self.predict(
            Stage::Prosody,
            &[(&names.en, &en), (&names.style_s, &style_s)],
            &mut took,
        )?;
        let (f0, f0_dims) = floats_of(&out, &names.f0)?;
        let (noise, noise_dims) = floats_of(&out, &names.n)?;

        // Single precision for Noise, half for the Vocoder.
        let f0_single = ml::array_f32(&f0_dims, &f0)?;
        let timbre_single = ml::array_f32(&[1, STYLE_HALF], timbre)?;
        let out = self.predict(
            Stage::Noise,
            &[
                (&names.f0_curve, &f0_single),
                (&names.style_timbre, &timbre_single),
            ],
            &mut took,
        )?;
        let x_source_0 = half_of(&out, &names.x_source_0)?;
        let x_source_1 = half_of(&out, &names.x_source_1)?;

        let f0_half = ml::array_half(&f0_dims, &f0)?;
        let n_half = ml::array_half(&noise_dims, &noise)?;
        let timbre_half = ml::array_half(&[1, STYLE_HALF], timbre)?;
        let out = self.predict(
            Stage::Vocoder,
            &[
                (&names.asr, &asr),
                (&names.f0_curve, &f0_half),
                (&names.n_pred, &n_half),
                (&names.x_source_0, &x_source_0),
                (&names.x_source_1, &x_source_1),
                (&names.style_timbre, &timbre_half),
            ],
            &mut took,
        )?;
        let x_pre = float_of(&out, &names.x_pre)?;

        let out = self.predict(Stage::Tail, &[(&names.x_pre, &x_pre)], &mut took)?;
        let (audio, _) = floats_of(&out, &names.audio)?;
        ensure!(
            audio.len() == frames * SAMPLES_PER_FRAME,
            "the Tail gave {} samples for {frames} frames",
            audio.len()
        );
        tracing::debug!(
            "Core ML spoke {} tokens as {frames} frames in {:.0} ms: {}",
            ids.len(),
            took.0.iter().sum::<f64>(),
            Stage::ALL
                .iter()
                .map(|&s| format!("{} {:.0}", s.name(), took.0[s as usize]))
                .collect::<Vec<_>>()
                .join(", ")
        );
        Ok(audio)
    }
}

type Output = Retained<objc2::runtime::ProtocolObject<dyn MLFeatureProvider>>;

/// An output of a prediction as a packed half-precision array, for the
/// next stage.
fn half_of(out: &Output, name: &NSString) -> Result<Retained<MLMultiArray>> {
    let array = ml::output(out, name)?;
    ml::rehalf(&array)
}

/// An output as a packed single-precision array.
fn float_of(out: &Output, name: &NSString) -> Result<Retained<MLMultiArray>> {
    let array = ml::output(out, name)?;
    ml::refloat(&array)
}

/// An output's values as f32, and its shape.
fn floats_of(out: &Output, name: &NSString) -> Result<(Vec<f32>, Vec<usize>)> {
    let array = ml::output(out, name)?;
    ml::read_f32(&array)
}

/// Each token's duration in frames: PostAlbert's, rounded, 1 at least and
/// `MAX_FRAMES` at most. One that is not a number fails the chunk rather
/// than the process, as a broken Core ML has been known to give one.
pub fn durations(predicted: &[f32]) -> Result<Vec<i32>> {
    predicted
        .iter()
        .map(|&d| {
            ensure!(d.is_finite(), "PostAlbert predicted a duration of {d}");
            Ok(d.round().clamp(1.0, MAX_FRAMES as f32) as i32)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_round_and_stay_within_a_frame_and_the_limit() {
        assert_eq!(
            durations(&[0.2, 0.5, 1.49, 1.5, 2.5, 7.0, 3000.0]).unwrap(),
            [1, 1, 1, 2, 3, 7, 2000]
        );
        assert!(durations(&[1.0, f32::NAN]).is_err());
        assert!(durations(&[f32::INFINITY]).is_err());
        assert_eq!(durations(&[]).unwrap(), Vec::<i32>::new());
    }

    #[test]
    fn the_stages_name_their_models_in_order() {
        let files: Vec<_> = Stage::ALL.iter().map(|s| s.file()).collect();
        assert_eq!(files, COREML_STAGES);
        for stage in Stage::ALL {
            assert!(stage.file().contains(stage.name()), "{stage:?}");
        }
        assert_eq!(
            Stage::Noise.units(MLComputeUnits::CPUAndGPU),
            MLComputeUnits::CPUAndGPU
        );
        assert_eq!(
            Stage::Vocoder.units(MLComputeUnits::CPUAndGPU),
            MLComputeUnits::CPUAndNeuralEngine
        );
    }

    fn chain() -> CoreMl {
        CoreMl::load(&crate::models::cache_dir().unwrap()).unwrap()
    }

    fn style(voice: &str, n: usize) -> Vec<f32> {
        let voice = crate::voices::find(voice).unwrap();
        let bytes = std::fs::read(crate::models::voice_path(voice).unwrap()).unwrap();
        bytes.as_chunks::<4>().0[n * 256..(n + 1) * 256]
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect()
    }

    #[test]
    #[ignore = "needs the Core ML models"]
    fn the_chain_speaks_a_sentence() {
        let chain = chain();
        let vocab = super::super::kokoro::Vocab::embedded().unwrap();
        // "Hello there. This is a test.", as misaki says it.
        let ids = vocab.encode("həlˈO ðˈɛɹ. ðɪs ɪz ɐ tˈɛst.");
        let audio = chain.run(&ids, &style("bf_emma", ids.len()), 1.0).unwrap();
        let seconds = audio.len() as f32 / 24_000.0;
        assert!((1.0..4.0).contains(&seconds), "{seconds} s");
        assert!(audio.iter().all(|s| s.is_finite()));
        let peak = audio.iter().fold(0.0f32, |p, s| p.max(s.abs()));
        assert!(peak > 0.05, "silent: peak {peak}");
        let faster = chain.run(&ids, &style("bf_emma", ids.len()), 1.4).unwrap();
        assert!(
            (faster.len() as f32) < audio.len() as f32 * 0.85,
            "speed 1.4 took {} samples against {}",
            faster.len(),
            audio.len()
        );
    }

    #[test]
    #[ignore = "needs the Core ML models"]
    fn a_chunk_past_the_frame_limit_is_refused_as_too_long() {
        let chain = chain();
        let vocab = super::super::kokoro::Vocab::embedded().unwrap();
        // 509 tokens at less than half pace: well over 50 s.
        let ids: Vec<i64> = vocab
            .encode(&"ðɪs ɪz ɐ lˈɔŋ tˈɛst. ".repeat(40))
            .into_iter()
            .take(509)
            .collect();
        let e = match chain.run(&ids, &style("bf_emma", ids.len()), 0.4) {
            Ok(audio) => panic!("spoke {} samples", audio.len()),
            Err(e) => e,
        };
        let too_long = e
            .downcast_ref::<TooLong>()
            .unwrap_or_else(|| panic!("{e:#}"));
        assert!(too_long.frames > MAX_FRAMES, "{too_long}");
        assert_eq!(too_long.limit, MAX_FRAMES);
    }

    #[test]
    #[ignore = "needs the Core ML models"]
    fn the_vocoder_runs_on_the_neural_engine() {
        let placements = CoreMl::placements(&crate::models::cache_dir().unwrap()).unwrap();
        for (stage, p) in &placements {
            println!(
                "{:<10} {:>4} operations: {:>4} on the Neural Engine ({:.1}%, {:.1}% of the estimated cost), {} on the GPU, {} on the CPU",
                stage.name(),
                p.operations(),
                p.neural_engine,
                100.0 * p.neural_engine_share(),
                100.0 * p.neural_engine_cost_share(),
                p.gpu,
                p.cpu
            );
        }
        let (_, vocoder) = placements
            .iter()
            .find(|(s, _)| *s == Stage::Vocoder)
            .unwrap();
        assert!(vocoder.neural_engine_share() > 0.9);
    }
}
