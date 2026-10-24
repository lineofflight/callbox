//! Mimi's encoder transformer, Kyutai's `StreamingTransformer` run once
//! over a whole prompt with no state: rows of `DIM` a position, each
//! attending to itself and the `CONTEXT - 1` before it.

/// The model's width.
pub const DIM: usize = 512;
/// An attention head's width: 8 heads of 64.
pub const HEAD: usize = 64;
/// The positions a position attends to, itself included.
pub const CONTEXT: usize = 250;
/// The feed-forward's width.
pub const HIDDEN: usize = 2048;

/// A layer's weights, PyTorch's `Linear` `[outs, ins]`: `in_proj` is q,
/// then k, then v.
pub struct Layer {
    pub in_proj: Vec<f32>,
    pub out_proj: Vec<f32>,
    pub norm1: (Vec<f32>, Vec<f32>),
    pub norm2: (Vec<f32>, Vec<f32>),
    pub linear1: Vec<f32>,
    pub linear2: Vec<f32>,
    pub scale1: Vec<f32>,
    pub scale2: Vec<f32>,
}

impl Layer {
    /// `x += scale1 * out_proj(attention(norm1(x)))`, then `x += scale2 *
    /// linear2(gelu(linear1(norm2(x))))`, over `len` rows of `DIM`.
    pub fn apply(&self, x: &mut [f32], len: usize) {
        assert_eq!(x.len(), len * DIM);
        let h = layer_norm(x, &self.norm1.0, &self.norm1.1);
        let a = attention(&linear(&h, &self.in_proj, 3 * DIM), len);
        add_scaled(x, &linear(&a, &self.out_proj, DIM), &self.scale1);
        let h = layer_norm(x, &self.norm2.0, &self.norm2.1);
        let mut f = linear(&h, &self.linear1, HIDDEN);
        for v in &mut f {
            *v = gelu_tanh(*v);
        }
        add_scaled(x, &linear(&f, &self.linear2, DIM), &self.scale2);
    }
}

/// `x += scale * update`, row by row: LayerScale on a residual.
fn add_scaled(x: &mut [f32], update: &[f32], scale: &[f32]) {
    for (x, u) in x
        .as_chunks_mut::<DIM>()
        .0
        .iter_mut()
        .zip(update.as_chunks::<DIM>().0)
    {
        for ((x, u), s) in x.iter_mut().zip(u).zip(scale) {
            *x += s * u;
        }
    }
}

/// `x`'s rows times `w` transposed, `w` being `outs` rows: a `Linear`
/// without bias.
fn linear(x: &[f32], w: &[f32], outs: usize) -> Vec<f32> {
    let ins = w.len() / outs;
    let mut y = vec![0.0; x.len() / ins * outs];
    super::rows(&mut y, outs, |t, row| {
        let x = &x[t * ins..][..ins];
        for (y, w) in row.iter_mut().zip(w.chunks_exact(ins)) {
            *y = dot(x, w);
        }
    });
    y
}

/// A dot product in 16 lanes, so it compiles to vector arithmetic, which
/// one running sum would not.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0.0f32; 16];
    let (a16, a_rest) = a.as_chunks::<16>();
    let (b16, b_rest) = b.as_chunks::<16>();
    for (x, y) in a16.iter().zip(b16) {
        for ((l, x), y) in lanes.iter_mut().zip(x).zip(y) {
            *l += x * y;
        }
    }
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(x, y)| x * y).sum();
    lanes.iter().sum::<f32>() + rest
}

/// RoPE on one head's row at position `t`, its values taken in
/// interleaved pairs, as Kyutai's `apply_rope`, in f32 as it computes.
pub fn rope(x: &mut [f32], t: usize) {
    let step = (-(10_000f64.ln()) * 2.0 / x.len() as f64) as f32;
    for (d, pair) in x.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let (sin, cos) = ((d as f32 * step).exp() * t as f32).sin_cos();
        let (re, im) = (pair[0], pair[1]);
        pair[0] = re * cos - im * sin;
        pair[1] = re * sin + im * cos;
    }
}

/// Each head's attention over `len` rows of q, k and v, `3 * DIM` wide,
/// RoPE on q and k: `len` rows of `DIM`.
pub fn attention(qkv: &[f32], len: usize) -> Vec<f32> {
    let width = 3 * DIM;
    assert_eq!(qkv.len(), len * width);
    let mut qkv = qkv.to_vec();
    for (t, row) in qkv.chunks_exact_mut(width).enumerate() {
        for head in row[..2 * DIM].as_chunks_mut::<HEAD>().0 {
            rope(head, t);
        }
    }
    let scale = 1.0 / (HEAD as f32).sqrt();
    let at = |t: usize, part: usize, h: usize| &qkv[t * width + part * DIM + h * HEAD..][..HEAD];
    let mut y = vec![0.0; len * DIM];
    super::rows(&mut y, DIM, |i, out| {
        let seen = (i + 1).saturating_sub(CONTEXT)..=i;
        let mut weights = vec![0.0; seen.clone().count()];
        for (h, out) in out.as_chunks_mut::<HEAD>().0.iter_mut().enumerate() {
            let q = at(i, 0, h);
            for (w, j) in weights.iter_mut().zip(seen.clone()) {
                *w = dot(q, at(j, 1, h)) * scale;
            }
            softmax(&mut weights);
            for (w, j) in weights.iter().zip(seen.clone()) {
                for (o, v) in out.iter_mut().zip(at(j, 2, h)) {
                    *o += w * v;
                }
            }
        }
    });
    y
}

fn softmax(x: &mut [f32]) {
    let max = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0;
    for v in x.iter_mut() {
        *v = (*v - max).exp();
        sum += *v;
    }
    for v in x {
        *v /= sum;
    }
}

/// LayerNorm over each row of `weight.len()`, eps 1e-5.
pub fn layer_norm(x: &[f32], weight: &[f32], bias: &[f32]) -> Vec<f32> {
    let n = weight.len();
    let mut y = Vec::with_capacity(x.len());
    for row in x.chunks_exact(n) {
        let mean = row.iter().map(|&v| f64::from(v)).sum::<f64>() / n as f64;
        let var = row
            .iter()
            .map(|&v| (f64::from(v) - mean).powi(2))
            .sum::<f64>()
            / n as f64;
        let (mean, inv) = (mean as f32, (1.0 / (var + 1e-5).sqrt()) as f32);
        y.extend(
            row.iter()
                .zip(weight)
                .zip(bias)
                .map(|((v, w), b)| (v - mean) * inv * w + b),
        );
    }
    y
}

/// GELU, PyTorch's `approximate="tanh"`.
pub fn gelu_tanh(x: f32) -> f32 {
    const ROOT_2_OVER_PI: f32 = std::f32::consts::FRAC_2_SQRT_PI * std::f32::consts::FRAC_1_SQRT_2;
    0.5 * x * (1.0 + (ROOT_2_OVER_PI * (x + 0.044715 * x * x * x)).tanh())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: &[f32], b: &[f32], tolerance: f32) {
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b) {
            assert!((x - y).abs() < tolerance, "{a:?} against {b:?}");
        }
    }

    #[test]
    fn rope_rotates_pairs_by_position() {
        let x = [1.0f32, 2.0, 3.0, 4.0];
        let mut at0 = x;
        rope(&mut at0, 0);
        close(&at0, &x, 1e-7);
        let mut at1 = x;
        rope(&mut at1, 1);
        let (a, b) = (1.0f32, 10000f32.powf(-0.5));
        close(
            &at1,
            &[
                a.cos() - 2.0 * a.sin(),
                a.sin() + 2.0 * a.cos(),
                3.0 * b.cos() - 4.0 * b.sin(),
                3.0 * b.sin() + 4.0 * b.cos(),
            ],
            1e-6,
        );
    }

    #[test]
    fn attention_sees_at_most_250_positions_back() {
        // q the same everywhere and k zero: every position it sees weighs
        // alike, so the output is the mean of the v it sees, v being the
        // position.
        let len = 301;
        let mut qkv = vec![0.0; len * 3 * DIM];
        for (t, row) in qkv.as_chunks_mut::<{ 3 * DIM }>().0.iter_mut().enumerate() {
            row[..DIM].fill(1.0);
            row[2 * DIM..].fill(t as f32);
        }
        let y = attention(&qkv, len);
        let mean = |from: usize, to: usize| (from + to) as f32 / 2.0;
        for (t, want) in [
            (0, 0.0),
            (10, mean(0, 10)),
            (249, mean(0, 249)),
            (250, mean(1, 250)),
            (300, mean(51, 300)),
        ] {
            close(&y[t * DIM..][..DIM], &[want; DIM], 1e-3);
        }
    }

    #[test]
    fn layer_norm_and_gelu_match_torch_values() {
        assert!((gelu_tanh(1.0) - 0.841192).abs() < 1e-5);
        assert!((gelu_tanh(-1.0) + 0.158808).abs() < 1e-5);
        assert_eq!(gelu_tanh(0.0), 0.0);
        let rows = layer_norm(
            &[1.0, 2.0, 3.0, 4.0, 5.0, 5.0, 5.0, 5.0],
            &[1.0; 4],
            &[0.0; 4],
        );
        close(&rows[..4], &[-1.3416, -0.4472, 0.4472, 1.3416], 1e-3);
        close(&rows[4..], &[0.0; 4], 1e-6);
        let scaled = layer_norm(&[1.0, 2.0, 3.0, 4.0], &[2.0; 4], &[1.0; 4]);
        close(&scaled, &[-1.6833, 0.1056, 1.8944, 3.6833], 1e-3);
    }
}
