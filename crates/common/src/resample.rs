//! Mono f32 resampling via rubato's FFT resampler. Used to bring Pocket's
//! 24 kHz to the speaker rate, and the microphone's rate to the 16 kHz
//! listen's recognizer hears.

use anyhow::{Result, bail};
use audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler};

const CHUNK: usize = 1024;

pub fn resample(input: &[f32], from: u32, to: u32) -> Result<Vec<f32>> {
    let mut stream = StreamResampler::new(from, to)?;
    let mut out = stream.push(input)?;
    out.extend(stream.finish()?);
    Ok(out)
}

/// Resamples a stream piece by piece. The output matches `resample` over
/// the whole input, because the same fixed chunks go through one resampler
/// in order; only the final partial chunk waits for `finish`.
pub struct StreamResampler {
    from: u32,
    to: u32,
    /// `None` when the rates match.
    resampler: Option<Fft<f32>>,
    /// Input short of a whole chunk.
    pending: Vec<f32>,
    buf: Vec<f32>,
    /// Filter delay still to drop from the front of the output.
    skip: usize,
    taken: usize,
    given: usize,
}

impl StreamResampler {
    pub fn new(from: u32, to: u32) -> Result<Self> {
        let resampler = if from == to {
            None
        } else {
            Some(Fft::<f32>::new(
                from as usize,
                to as usize,
                CHUNK,
                1,
                FixedSync::Input,
            )?)
        };
        let (skip, buf) = match &resampler {
            Some(r) => (r.output_delay(), vec![0.0; r.output_frames_max()]),
            None => (0, Vec::new()),
        };
        Ok(Self {
            from,
            to,
            resampler,
            pending: Vec::new(),
            buf,
            skip,
            taken: 0,
            given: 0,
        })
    }

    /// Resamples every whole chunk available so far.
    pub fn push(&mut self, input: &[f32]) -> Result<Vec<f32>> {
        let Some(resampler) = self.resampler.as_mut() else {
            return Ok(input.to_vec());
        };
        if let Some(bad) = input.iter().find(|s| !s.is_finite()) {
            // rubato's FFT resampler asserts the DC bin is real; NaN or Inf
            // input violates that assumption and panics instead of erroring.
            bail!("cannot resample non-finite sample: {bad}");
        }
        self.taken += input.len();
        self.pending.extend_from_slice(input);
        let whole = self.pending.len() / CHUNK * CHUNK;
        let out = run(resampler, &mut self.buf, &self.pending[..whole])?;
        self.pending.drain(..whole);
        Ok(self.emit(out))
    }

    /// Zero-pads the partial chunk plus one more to flush the filter delay,
    /// then trims the output to the input's length at the new rate.
    pub fn finish(mut self) -> Result<Vec<f32>> {
        let Some(resampler) = self.resampler.as_mut() else {
            return Ok(Vec::new());
        };
        let expected = (self.taken as f64 * self.to as f64 / self.from as f64).round() as usize;
        let mut padded = std::mem::take(&mut self.pending);
        padded.resize(padded.len().div_ceil(CHUNK) * CHUNK + CHUNK, 0.0);
        let out = run(resampler, &mut self.buf, &padded)?;
        let room = expected.saturating_sub(self.given);
        let mut out = self.emit(out);
        out.truncate(room);
        Ok(out)
    }

    /// Drops what is left of the filter delay.
    fn emit(&mut self, mut out: Vec<f32>) -> Vec<f32> {
        let skip = self.skip.min(out.len());
        self.skip -= skip;
        out.drain(..skip);
        self.given += out.len();
        out
    }
}

/// `input` is whole chunks.
fn run(resampler: &mut Fft<f32>, buf: &mut [f32], input: &[f32]) -> Result<Vec<f32>> {
    let mut out = Vec::new();
    let indexing = Indexing::new();
    for chunk in input.as_chunks::<CHUNK>().0 {
        let input_adapter = InterleavedSlice::new(chunk, 1, CHUNK)?;
        let capacity = buf.len();
        let mut output_adapter = InterleavedSlice::new_mut(&mut *buf, 1, capacity)?;
        let (_read, written) =
            resampler.process_into_buffer(&input_adapter, &mut output_adapter, Some(&indexing))?;
        out.extend_from_slice(&buf[..written]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, secs: f32, hz: f32) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize)
            .map(|i| (i as f32 * hz * std::f32::consts::TAU / rate as f32).sin())
            .collect()
    }

    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
    }

    #[test]
    fn same_rate_is_identity() {
        let input = sine(16_000, 0.1, 440.0);
        assert_eq!(resample(&input, 16_000, 16_000).unwrap(), input);
        assert!(resample(&[], 48_000, 16_000).unwrap().is_empty());
    }

    #[test]
    fn downsample_48k_to_16k_keeps_length_and_level() {
        let input = sine(48_000, 1.0, 440.0);
        let out = resample(&input, 48_000, 16_000).unwrap();
        assert_eq!(out.len(), 16_000);
        let middle = &out[2_000..14_000];
        assert!((rms(middle) - 0.707).abs() < 0.05, "rms {}", rms(middle));
    }

    #[test]
    fn upsample_24k_to_48k() {
        let input = sine(24_000, 0.5, 440.0);
        let out = resample(&input, 24_000, 48_000).unwrap();
        assert_eq!(out.len(), 24_000);
        assert!((rms(&out[2_000..22_000]) - 0.707).abs() < 0.05);
    }

    #[test]
    fn streaming_in_pieces_matches_one_shot() {
        let input = sine(48_000, 1.3, 440.0);
        for (from, to) in [(48_000, 16_000), (44_100, 16_000), (16_000, 16_000)] {
            let whole = resample(&input, from, to).unwrap();
            let mut stream = StreamResampler::new(from, to).unwrap();
            let mut pieces = Vec::new();
            for chunk in input.chunks(12_345) {
                pieces.extend(stream.push(chunk).unwrap());
            }
            assert!(!pieces.is_empty(), "{from}: output flows before finish");
            pieces.extend(stream.finish().unwrap());
            assert_eq!(pieces, whole, "{from} -> {to}");
        }
    }

    #[test]
    fn streaming_nothing_yields_nothing() {
        let stream = StreamResampler::new(48_000, 16_000).unwrap();
        assert!(stream.finish().unwrap().is_empty());
    }

    #[test]
    fn non_finite_input_errors_instead_of_panicking() {
        let mut input = sine(24_000, 0.1, 440.0);
        input[100] = f32::NAN;
        let err = resample(&input, 24_000, 48_000).unwrap_err().to_string();
        assert!(err.contains("non-finite"), "{err}");
    }
}
