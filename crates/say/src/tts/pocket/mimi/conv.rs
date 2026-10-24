//! SEANet's convolutions as Kyutai's `StreamingConv1d` runs them on a
//! whole prompt with no state: causal, each output seeing only the input
//! at and before it, in channel-major `[channels, len]` rows.

/// A 1-D convolution, its weights PyTorch's `[outs, ins, kernel]`.
pub struct Conv1d {
    pub weight: Vec<f32>,
    pub bias: Option<Vec<f32>>,
    pub outs: usize,
    pub ins: usize,
    pub kernel: usize,
    pub stride: usize,
    pub dilation: usize,
}

impl Conv1d {
    /// `x` after `(kernel - 1) * dilation + 1 - stride` zeros, Kyutai's
    /// padding for a first chunk: `len / stride` outputs.
    pub fn causal(&self, x: &[f32], channels: usize, len: usize) -> (Vec<f32>, usize) {
        self.run(x, channels, len, |_| 0.0)
    }

    /// As `causal`, but padded with each channel's first value, as
    /// `pad_mode="replicate"` pads the downsample.
    pub fn replicate(&self, x: &[f32], channels: usize, len: usize) -> (Vec<f32>, usize) {
        self.run(x, channels, len, |row| row[0])
    }

    /// Each channel, padded with `pad(row)`, is split into `stride` phases,
    /// so every tap reads a contiguous run and the inner loop is one
    /// multiply-add over a block of outputs.
    fn run(
        &self,
        x: &[f32],
        channels: usize,
        len: usize,
        pad: impl Fn(&[f32]) -> f32,
    ) -> (Vec<f32>, usize) {
        let (s, k, dilation) = (self.stride, self.kernel, self.dilation);
        assert_eq!(channels, self.ins, "a conv of {} channels", self.ins);
        assert_eq!(x.len(), channels * len);
        assert!(
            len > 0 && len.is_multiple_of(s),
            "{len} steps, a stride of {s}"
        );
        let padding = (k - 1) * dilation + 1 - s;
        let span = (padding + len).div_ceil(s);
        let mut phases = vec![0.0; channels * s * span];
        for (row, channel) in x.chunks_exact(len).zip(phases.chunks_exact_mut(s * span)) {
            let fill = pad(row);
            for (r, phase) in channel.chunks_exact_mut(span).enumerate() {
                for (q, value) in phase.iter_mut().enumerate() {
                    *value = match (q * s + r).checked_sub(padding) {
                        None => fill,
                        Some(i) => row.get(i).copied().unwrap_or_default(),
                    };
                }
            }
        }
        let n = len / s;
        let mut y = vec![0.0; self.outs * n];
        super::rows(&mut y, n, |o, out| {
            let bias = self.bias.as_ref().map_or(0.0, |b| b[o]);
            for (b, block) in out.chunks_mut(BLOCK).enumerate() {
                let t0 = b * BLOCK;
                block.fill(bias);
                for c in 0..channels {
                    let taps = &self.weight[(o * channels + c) * k..][..k];
                    for (j, &w) in taps.iter().enumerate() {
                        let at = j * dilation;
                        let phase = &phases[(c * s + at % s) * span..][..span];
                        let from = &phase[t0 + at / s..][..block.len()];
                        for (a, v) in block.iter_mut().zip(from) {
                            *a += w * v;
                        }
                    }
                }
            }
        });
        (y, n)
    }
}

/// Outputs a pass of the inner loop makes: small enough to stay in L1.
const BLOCK: usize = 1024;

/// ELU, alpha 1.
pub fn elu(x: &mut [f32]) {
    for v in x {
        if *v < 0.0 {
            *v = v.exp_m1();
        }
    }
}

/// SEANet's residual block: `x + conv2(elu(conv1(elu(x))))`, `conv1`
/// halving the channels with a kernel of 3 and `conv2` restoring them.
pub struct ResBlock {
    pub conv1: Conv1d,
    pub conv2: Conv1d,
}

impl ResBlock {
    pub fn apply(&self, x: &[f32], dim: usize, len: usize) -> Vec<f32> {
        let mut h = {
            let mut h = x.to_vec();
            elu(&mut h);
            self.conv1.causal(&h, dim, len).0
        };
        elu(&mut h);
        let (mut y, _) = self.conv2.causal(&h, dim / 2, len);
        for (y, x) in y.iter_mut().zip(x) {
            *y += x;
        }
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conv(weight: Vec<f32>, [outs, ins, kernel]: [usize; 3], stride: usize) -> Conv1d {
        Conv1d {
            weight,
            bias: None,
            outs,
            ins,
            kernel,
            stride,
            dilation: 1,
        }
    }

    #[test]
    fn a_causal_conv_sees_only_the_past() {
        let x = [1.0, 2.0, 3.0, 4.0, 5.0];
        let last = conv(vec![0.0, 0.0, 1.0], [1, 1, 3], 1);
        assert_eq!(
            last.causal(&x, 1, 5),
            (x.to_vec(), 5),
            "the last tap is now"
        );
        let first = conv(vec![1.0, 0.0, 0.0], [1, 1, 3], 1);
        assert_eq!(
            first.causal(&x, 1, 5),
            (vec![0.0, 0.0, 1.0, 2.0, 3.0], 5),
            "the first tap is 2 back"
        );
        let mut biased = conv(vec![0.0, 1.0, 0.0], [1, 1, 3], 1);
        biased.bias = Some(vec![10.0]);
        assert_eq!(biased.causal(&x, 1, 5).0, [10.0, 11.0, 12.0, 13.0, 14.0]);
    }

    #[test]
    fn a_strided_conv_halves_the_length() {
        let x: Vec<f32> = (1..=8).map(|v| v as f32).collect();
        let c = conv(vec![1.0, 10.0, 100.0, 1000.0], [1, 1, 4], 2);
        // 2 zeros, then each output is the 4 inputs ending at 2t + 1.
        let (y, len) = c.causal(&x, 1, 8);
        assert_eq!(len, 4);
        assert_eq!(y, [2100.0, 4321.0, 6543.0, 8765.0]);
    }

    #[test]
    fn replicate_padding_repeats_the_first_frame() {
        let x = [3.0, 1.0, 1.0, 1.0, -2.0, 0.0, 0.0, 0.0];
        // Each output is a channel's sum over the kernel: the first sees the
        // 2 padded frames and 2 real ones.
        let c = conv(
            [vec![1.0; 4], vec![0.0; 4], vec![0.0; 4], vec![1.0; 4]].concat(),
            [2, 2, 4],
            2,
        );
        let (y, len) = c.replicate(&x, 2, 4);
        assert_eq!(len, 2);
        assert_eq!(
            y,
            [3.0 + 3.0 + 3.0 + 1.0, 3.0 + 1.0 + 1.0 + 1.0, -6.0, -2.0]
        );
    }

    #[test]
    fn elu_is_identity_above_zero_and_exp_minus_1_below() {
        let mut x = [2.0, 0.0, -1.0, -30.0];
        elu(&mut x);
        assert_eq!(x[..2], [2.0, 0.0]);
        assert!((x[2] - (-1f32).exp_m1()).abs() < 1e-7, "{}", x[2]);
        assert!((x[3] + 1.0).abs() < 1e-6, "{}", x[3]);
    }

    #[test]
    fn a_res_block_adds_its_branch() {
        // dim 2, len 2: conv1 sums the 2 channels at now, conv2 copies the
        // sum back to both.
        let block = ResBlock {
            conv1: conv(vec![0.0, 0.0, 1.0, 0.0, 0.0, 1.0], [1, 2, 3], 1),
            conv2: conv(vec![1.0, 1.0], [2, 1, 1], 1),
        };
        let x = [1.0, -1.0, 2.0, 0.5];
        let e = |v: f32| if v > 0.0 { v } else { v.exp_m1() };
        let sums = [e(e(1.0) + e(2.0)), e(e(-1.0) + e(0.5))];
        let y = block.apply(&x, 2, 2);
        let want = [1.0 + sums[0], -1.0 + sums[1], 2.0 + sums[0], 0.5 + sums[1]];
        for (a, b) in y.iter().zip(want) {
            assert!((a - b).abs() < 1e-6, "{y:?} against {want:?}");
        }
    }
}
