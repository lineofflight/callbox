//! Log-mel features as NeMo computes them for Parakeet Unified: a 512-point
//! FFT over 25 ms Hann windows every 10 ms, 128 Slaney mel bins, 0.97
//! pre-emphasis, log with a 2^-24 guard, then each bin standardised over
//! the audio in the window. Ported from FluidAudio's `AudioMelSpectrogram`
//! and `UnifiedMelExtractor`.

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

const SAMPLE_RATE: f32 = 16_000.0;
const N_FFT: usize = 512;
const HOP: usize = 160;
const WIN: usize = 400;
const BINS: usize = N_FFT / 2 + 1;
const PREEMPHASIS: f32 = 0.97;
const LOG_GUARD: f32 = 1.0 / (1 << 24) as f32;

/// One mel bin's triangle: its weights over the FFT bins from `start`.
struct Filter {
    start: usize,
    weights: Vec<f32>,
}

pub struct Mel {
    mels: usize,
    frames: usize,
    hann: Vec<f32>,
    filters: Vec<Filter>,
    fft: Arc<dyn RealToComplex<f32>>,
    padded: Vec<f32>,
    frame: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    power: Vec<f32>,
    /// Mel-major: bin `m`, frame `t` at `m * frames + t`.
    out: Vec<f32>,
}

impl Mel {
    /// Features for a window of `samples`, which the encoder takes as
    /// `samples / 160 + 1` frames.
    pub fn new(samples: usize, mels: usize) -> Mel {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(N_FFT);
        let frames = samples / HOP + 1;
        Mel {
            mels,
            frames,
            hann: hann(WIN),
            filters: filterbank(mels),
            spectrum: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            fft,
            padded: vec![0.0; samples + N_FFT],
            frame: vec![0.0; N_FFT],
            power: vec![0.0; BINS],
            out: vec![0.0; mels * frames],
        }
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    /// The features of `window`, whose first `valid` samples are audio and
    /// the rest silence, mel-major, and how many frames hold audio. Frames
    /// past those are zero.
    pub fn features(&mut self, window: &[f32], valid: usize) -> (&[f32], usize) {
        let pad = N_FFT / 2;
        assert_eq!(window.len() + 2 * pad, self.padded.len());
        // Pre-emphasis, into the middle of a buffer zero-padded both sides.
        let mut previous = 0.0;
        for (out, &x) in self.padded[pad..pad + window.len()].iter_mut().zip(window) {
            *out = x - PREEMPHASIS * previous;
            previous = x;
        }

        let offset = (N_FFT - WIN) / 2;
        for t in 0..self.frames {
            let start = t * HOP + offset;
            let available = WIN.min(self.padded.len().saturating_sub(start));
            self.frame.fill(0.0);
            for i in 0..available {
                self.frame[offset + i] = self.padded[start + i] * self.hann[i];
            }
            self.fft
                .process_with_scratch(&mut self.frame, &mut self.spectrum, &mut self.scratch)
                .expect("buffers sized by the planner");
            for (p, c) in self.power.iter_mut().zip(&self.spectrum) {
                *p = c.re * c.re + c.im * c.im;
            }
            for (m, filter) in self.filters.iter().enumerate() {
                let power = &self.power[filter.start..filter.start + filter.weights.len()];
                let sum: f32 = filter.weights.iter().zip(power).map(|(w, p)| w * p).sum();
                self.out[m * self.frames + t] = (sum + LOG_GUARD).ln();
            }
        }

        // NeMo counts floor(valid / hop) frames as audio, one fewer than the
        // tensor has; off by one here hurts most at small chunks.
        let valid_frames = (valid / HOP).min(self.frames);
        self.normalise(valid_frames);
        (&self.out, valid_frames)
    }

    /// Standardise each bin over the valid frames, with the unbiased
    /// deviation plus 1e-5, and zero the rest.
    fn normalise(&mut self, valid: usize) {
        if valid == 0 {
            self.out.fill(0.0);
            return;
        }
        let denominator = if valid > 1 { valid - 1 } else { 1 } as f32;
        for m in 0..self.mels {
            let row = &mut self.out[m * self.frames..(m + 1) * self.frames];
            let mean = row[..valid].iter().sum::<f32>() / valid as f32;
            let variance = row[..valid]
                .iter()
                .map(|x| (x - mean) * (x - mean))
                .sum::<f32>();
            let deviation = (variance / denominator).sqrt() + 1e-5;
            for x in &mut row[..valid] {
                *x = (*x - mean) / deviation;
            }
            row[valid..].fill(0.0);
        }
    }
}

/// The symmetric Hann window NeMo uses.
fn hann(length: usize) -> Vec<f32> {
    let divisor = (length - 1) as f32;
    (0..length)
        .map(|i| 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / divisor).cos()))
        .collect()
}

fn hz_to_mel(hz: f32) -> f32 {
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1000.0;
    let min_log_mel = min_log_hz / f_sp;
    let log_step = 6.4f32.ln() / 27.0;
    if hz >= min_log_hz {
        min_log_mel + (hz / min_log_hz).ln() / log_step
    } else {
        hz / f_sp
    }
}

fn mel_to_hz(mel: f32) -> f32 {
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1000.0;
    let min_log_mel = min_log_hz / f_sp;
    let log_step = 6.4f32.ln() / 27.0;
    if mel >= min_log_mel {
        min_log_hz * (log_step * (mel - min_log_mel)).exp()
    } else {
        f_sp * mel
    }
}

/// Slaney-scaled triangles from 0 Hz to Nyquist, as librosa makes them.
fn filterbank(mels: usize) -> Vec<Filter> {
    let low = hz_to_mel(0.0);
    let high = hz_to_mel(SAMPLE_RATE / 2.0);
    let points: Vec<f32> = (0..mels + 2)
        .map(|i| mel_to_hz(low + i as f32 * (high - low) / (mels + 1) as f32))
        .collect();
    let freqs: Vec<f32> = (0..BINS)
        .map(|i| i as f32 * SAMPLE_RATE / N_FFT as f32)
        .collect();
    (0..mels)
        .map(|m| {
            let (left, centre, right) = (points[m], points[m + 1], points[m + 2]);
            let norm = 2.0 / (right - left);
            let row: Vec<f32> = freqs
                .iter()
                .map(|&f| {
                    if f >= left && f < centre {
                        norm * (f - left) / (centre - left)
                    } else if f >= centre && f <= right {
                        norm * (right - f) / (right - centre)
                    } else {
                        0.0
                    }
                })
                .collect();
            let start = row.iter().position(|&w| w != 0.0).unwrap_or(0);
            let end = row.iter().rposition(|&w| w != 0.0).map_or(start, |e| e + 1);
            Filter {
                start,
                weights: row[start..end].to_vec(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_is_flat() {
        let mut mel = Mel::new(16_000, 128);
        assert_eq!(mel.frames(), 101);
        let (features, valid) = mel.features(&vec![0.0; 16_000], 16_000);
        assert_eq!(valid, 100);
        // Rounding in the mean leaves a residue, divided by the 1e-5 guard.
        assert!(features.iter().all(|&x| x.abs() < 1.0));
        let (features, _) = mel.features(&vec![0.0; 16_000], 0);
        assert!(features.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn the_padding_is_zero_and_each_bin_is_standardised() {
        let mut mel = Mel::new(16_000, 128);
        let mut window = vec![0.0; 16_000];
        for (i, x) in window.iter_mut().take(8_000).enumerate() {
            let t = i as f32 / SAMPLE_RATE;
            *x = 0.3 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()
                + 0.1 * (2.0 * std::f32::consts::PI * 2_000.0 * t).sin();
        }
        let frames = mel.frames();
        let (features, valid) = mel.features(&window, 8_000);
        assert_eq!(valid, 50);
        for m in 0..128 {
            let row = &features[m * frames..(m + 1) * frames];
            assert!(row[valid..].iter().all(|&x| x == 0.0));
            let mean = row[..valid].iter().sum::<f32>() / valid as f32;
            assert!(mean.abs() < 1e-3, "bin {m} mean {mean}");
        }
    }

    #[test]
    fn the_filters_cover_the_spectrum_in_order() {
        let filters = filterbank(128);
        assert_eq!(filters.len(), 128);
        assert!(filters.windows(2).all(|f| f[0].start <= f[1].start));
        assert!(filters.iter().all(|f| !f.weights.is_empty()));
        assert!(filters.last().unwrap().start + filters.last().unwrap().weights.len() <= BINS);
    }
}
