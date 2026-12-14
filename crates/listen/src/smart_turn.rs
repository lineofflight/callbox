//! Smart Turn v3.2, Pipecat's turn model (BSD-2-Clause,
//! <https://huggingface.co/pipecat-ai/smart-turn-v3>): Whisper Tiny's
//! encoder and a linear head, 8M parameters, that hears from the voice,
//! not the words, whether a speaker has finished, in the last 8 s of what
//! they said. Its ONNX export is converted to Core ML once
//! (`scripts/smart-turn.py`), and runs in a few milliseconds.
//!
//! It takes Whisper's log-mel features, which are made here as
//! Hugging Face's `WhisperFeatureExtractor` makes them, the audio
//! normalised and padded at its start, as Smart Turn's `inference.py`
//! gives it.

use crate::engine::SAMPLE_RATE;
use realfft::RealFftPlanner;
use std::f64::consts::PI;
use std::sync::OnceLock;

/// The audio heard: the last 8 s.
pub const SAMPLES: usize = 8 * SAMPLE_RATE as usize;
/// Mel bands, and frames of 10 ms in 8 s.
pub const MELS: usize = 80;
pub const FRAMES: usize = 800;
const N_FFT: usize = 400;
const HOP: usize = 160;
const BINS: usize = N_FFT / 2 + 1;

/// The directory, under the models directory, of the Core ML model, and
/// the model in it.
pub const DIR: &str = "smart-turn-v3-coreml";
pub const MODEL: &str = "SmartTurn.mlmodelc";

/// Whisper's log-mel features of the last 8 s of `audio`, zeros before
/// it when shorter: `MELS` rows of `FRAMES`.
pub fn features(audio: &[f32]) -> Vec<f32> {
    let audio = &audio[audio.len().saturating_sub(SAMPLES)..];
    let mut x = vec![0.0f64; SAMPLES - audio.len()];
    x.extend(audio.iter().map(|&s| f64::from(s)));
    let mean = x.iter().sum::<f64>() / SAMPLES as f64;
    let var = x.iter().map(|s| (s - mean) * (s - mean)).sum::<f64>() / SAMPLES as f64;
    let scale = 1.0 / (var + 1e-7).sqrt();
    x.iter_mut().for_each(|s| *s = (*s - mean) * scale);
    // Centred frames, the ends reflected.
    let half = N_FFT / 2;
    let mut padded: Vec<f64> = (1..=half).rev().map(|i| x[i]).collect();
    padded.extend(&x);
    padded.extend((0..half).map(|i| x[SAMPLES - 2 - i]));

    let (window, filters) = tables();
    let fft = RealFftPlanner::<f64>::new().plan_fft_forward(N_FFT);
    let mut input = fft.make_input_vec();
    let mut spectrum = fft.make_output_vec();
    let mut power = [0.0f64; BINS];
    let mut mel = vec![0.0f64; MELS * FRAMES];
    for frame in 0..FRAMES {
        let at = frame * HOP;
        for (i, slot) in input.iter_mut().enumerate() {
            *slot = padded[at + i] * window[i];
        }
        fft.process(&mut input, &mut spectrum)
            .expect("buffers of the plan's own sizes");
        for (p, c) in power.iter_mut().zip(&spectrum) {
            *p = c.norm_sqr();
        }
        for (band, filter) in filters.iter().enumerate() {
            let energy: f64 = filter.iter().zip(&power).map(|(f, p)| f * p).sum();
            mel[band * FRAMES + frame] = energy.max(1e-10).log10();
        }
    }
    let top = mel.iter().copied().fold(f64::MIN, f64::max);
    mel.iter()
        .map(|&m| ((m.max(top - 8.0) + 4.0) / 4.0) as f32)
        .collect()
}

/// The periodic Hann window, and the 80 Slaney mel filters over the
/// FFT's bins, as Whisper's feature extractor makes them.
fn tables() -> &'static (Vec<f64>, Vec<[f64; BINS]>) {
    static TABLES: OnceLock<(Vec<f64>, Vec<[f64; BINS]>)> = OnceLock::new();
    TABLES.get_or_init(|| {
        let window = (0..N_FFT)
            .map(|n| 0.5 - 0.5 * (2.0 * PI * n as f64 / N_FFT as f64).cos())
            .collect();
        let top = mel(f64::from(SAMPLE_RATE) / 2.0);
        let edges: Vec<f64> = (0..MELS + 2)
            .map(|i| hertz(top * i as f64 / (MELS + 1) as f64))
            .collect();
        let bins: Vec<f64> = (0..BINS)
            .map(|k| f64::from(SAMPLE_RATE / 2) * k as f64 / (BINS - 1) as f64)
            .collect();
        let filters = (0..MELS)
            .map(|m| {
                let (low, mid, high) = (edges[m], edges[m + 1], edges[m + 2]);
                let norm = 2.0 / (high - low);
                let mut filter = [0.0; BINS];
                for (f, &hz) in filter.iter_mut().zip(&bins) {
                    let up = (hz - low) / (mid - low);
                    let down = (high - hz) / (high - mid);
                    *f = up.min(down).max(0.0) * norm;
                }
                filter
            })
            .collect();
        (window, filters)
    })
}

/// Slaney's mel scale: linear to 1 kHz, logarithmic above.
fn mel(hz: f64) -> f64 {
    if hz < 1000.0 {
        3.0 * hz / 200.0
    } else {
        15.0 + (hz / 1000.0).ln() * 27.0 / 6.4f64.ln()
    }
}

fn hertz(mel: f64) -> f64 {
    if mel < 15.0 {
        200.0 * mel / 3.0
    } else {
        1000.0 * ((mel - 15.0) * 6.4f64.ln() / 27.0).exp()
    }
}

#[cfg(target_os = "macos")]
pub use model::SmartTurn;

#[cfg(target_os = "macos")]
mod model {
    use super::{FRAMES, MELS, features};
    use anyhow::Result;
    use common::coreml as ml;
    use objc2::rc::{Retained, autoreleasepool};
    use objc2_core_ml::{MLComputeUnits, MLModel};
    use objc2_foundation::NSString;
    use std::path::Path;

    /// Smart Turn, loaded.
    pub struct SmartTurn {
        model: Retained<MLModel>,
    }

    // SAFETY: an MLModel may be used from any thread, one prediction at a
    // time, which `&mut self` keeps to.
    unsafe impl Send for SmartTurn {}

    impl SmartTurn {
        /// Load the model from `models`, if it is there.
        pub fn load(models: &Path) -> Result<SmartTurn> {
            let path = models.join(super::DIR).join(super::MODEL);
            let model = autoreleasepool(|_| ml::load(&path, MLComputeUnits::All))?;
            Ok(SmartTurn { model })
        }

        /// How likely the speaker of `audio`, its end the latest, has
        /// finished, 0 to 1.
        pub fn finished(&mut self, audio: &[f32]) -> Result<f32> {
            let features = features(audio);
            autoreleasepool(|_| {
                let input = ml::array_f32(&[1, MELS, FRAMES], &features)?;
                let name = NSString::from_str("input_features");
                let output = ml::predict(&self.model, &[(&name, &input)])?;
                let probability = ml::output(&output, &NSString::from_str("probability"))?;
                let (values, _) = ml::read_f32(&probability)?;
                values
                    .first()
                    .copied()
                    .ok_or_else(|| anyhow::anyhow!("Smart Turn gave nothing"))
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chirp of 2 s from 200 Hz rising, as Hugging Face's feature
    /// extractor makes its features for Smart Turn (`scripts/smart-turn.py`
    /// prints them): within a thousandth.
    #[test]
    fn the_features_are_whisper_s() {
        let rate = f64::from(SAMPLE_RATE);
        let chirp: Vec<f32> = (0..2 * SAMPLE_RATE as usize)
            .map(|i| {
                let t = i as f64 / rate;
                (0.3 * (2.0 * PI * (200.0 * t + 150.0 * t * t)).sin()) as f32
            })
            .collect();
        let f = features(&chirp);
        assert_eq!(f.len(), MELS * FRAMES);
        let at = |m: usize, k: usize| f[m * FRAMES + k];
        for (m, k, want) in [
            (0, 799, 0.71259),
            (10, 700, 1.27389),
            (5, 0, -0.17113),
            (20, 650, -0.03190),
            (12, 700, 1.78904),
            (13, 700, 1.79338),
            (8, 650, 1.77497),
            (17, 750, 1.76195),
            (3, 610, 1.19696),
        ] {
            assert!((at(m, k) - want).abs() < 1e-3, "({m}, {k}): {}", at(m, k));
        }
        for (k, sum) in [(600, 43.9004), (650, 4.0382), (700, 6.3822), (799, 38.2849)] {
            let got: f32 = (0..MELS).map(|m| at(m, k)).sum();
            assert!((got - sum).abs() < 1e-2, "frame {k}: {got}");
        }
        let mean = f.iter().sum::<f32>() / f.len() as f32;
        assert!((mean - -0.115_457).abs() < 1e-4, "{mean}");
    }

    /// Longer than 8 s, the last 8 are heard.
    #[test]
    fn only_the_last_8_s_are_heard() {
        let tone =
            |n: usize| -> Vec<f32> { (0..n).map(|i| (i as f32 * 0.05).sin() * 0.2).collect() };
        let mut long = vec![0.5; SAMPLES];
        long.extend(tone(SAMPLES));
        assert_eq!(features(&long), features(&tone(SAMPLES)));
    }
}
