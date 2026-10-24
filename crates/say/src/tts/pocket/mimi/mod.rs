//! Mimi's encoder, which hears a voice prompt: 24 kHz audio into latents of
//! `LATENT` at 12.5 Hz, ported from Kyutai's `MimiModel.encode_to_latent`
//! to run once a clone in f32 on the CPU, so a clone needs no Core ML or
//! ONNX export of it. SEANet (`conv`) takes the audio to 200 Hz, a
//! 2-layer transformer (`transformer`) runs over that, and a strided conv
//! takes it to 12.5 Hz.

pub mod conv;
pub mod transformer;

use super::safetensors::{self, Dtype};
pub use super::{FRAME, LATENT};
use anyhow::{Context, Result, bail, ensure};
use conv::{Conv1d, ResBlock};
use transformer::{DIM, HIDDEN, Layer};

/// Mimi's encoder, its weights in f32.
pub struct Encoder {
    /// `model.0`, 1 channel to 64.
    first: Conv1d,
    /// Each of SEANet's 3 stages: a residual block, then the conv that
    /// doubles the channels and divides the rate by 4, 5 and 6.
    stages: Vec<(ResBlock, Conv1d)>,
    /// `model.11`, 512 to 512.
    last: Conv1d,
    layers: Vec<Layer>,
    /// 512 channels at 200 Hz to `LATENT` at 12.5 Hz.
    downsample: Conv1d,
}

impl Encoder {
    /// The encoder in a safetensors file of its 43 tensors, named as in
    /// Kyutai's model without `mimi.`, in F32 or BF16.
    pub fn load(bytes: &[u8]) -> Result<Encoder> {
        let tensors = safetensors::read(bytes)?;
        Encoder::build(|name, shape| {
            let (_, dtype, actual, data) = tensors
                .iter()
                .find(|(n, ..)| n == name)
                .with_context(|| format!("the encoder has no tensor {name}"))?;
            ensure!(
                actual == shape,
                "the encoder's tensor {name} is {actual:?}, not {shape:?}"
            );
            let values =
                floats(dtype, data).with_context(|| format!("the encoder's tensor {name}"))?;
            ensure!(
                values.len() == shape.iter().product::<usize>(),
                "the encoder's tensor {name} holds {} values, not {}",
                values.len(),
                shape.iter().product::<usize>()
            );
            Ok(values)
        })
    }

    /// The encoder, each tensor `get(name, shape)`.
    fn build(get: impl Fn(&str, &[usize]) -> Result<Vec<f32>>) -> Result<Encoder> {
        let conv = |name: &str, [outs, ins, kernel]: [usize; 3], stride| -> Result<Conv1d> {
            Ok(Conv1d {
                weight: get(&format!("encoder.{name}.conv.weight"), &[outs, ins, kernel])?,
                bias: Some(get(&format!("encoder.{name}.conv.bias"), &[outs])?),
                outs,
                ins,
                kernel,
                stride,
                dilation: 1,
            })
        };
        let res = |name: &str, dim: usize| -> Result<ResBlock> {
            Ok(ResBlock {
                conv1: conv(&format!("{name}.block.1"), [dim / 2, dim, 3], 1)?,
                conv2: conv(&format!("{name}.block.3"), [dim, dim / 2, 1], 1)?,
            })
        };
        let layer = |i: usize| -> Result<Layer> {
            let get = |name: &str, shape: &[usize]| {
                get(
                    &format!("encoder_transformer.transformer.layers.{i}.{name}"),
                    shape,
                )
            };
            Ok(Layer {
                in_proj: get("self_attn.in_proj.weight", &[3 * DIM, DIM])?,
                out_proj: get("self_attn.out_proj.weight", &[DIM, DIM])?,
                norm1: (get("norm1.weight", &[DIM])?, get("norm1.bias", &[DIM])?),
                norm2: (get("norm2.weight", &[DIM])?, get("norm2.bias", &[DIM])?),
                linear1: get("linear1.weight", &[HIDDEN, DIM])?,
                linear2: get("linear2.weight", &[DIM, HIDDEN])?,
                scale1: get("layer_scale_1.scale", &[DIM])?,
                scale2: get("layer_scale_2.scale", &[DIM])?,
            })
        };
        Ok(Encoder {
            first: conv("model.0", [64, 1, 7], 1)?,
            stages: vec![
                (res("model.1", 64)?, conv("model.3", [128, 64, 8], 4)?),
                (res("model.4", 128)?, conv("model.6", [256, 128, 10], 5)?),
                (res("model.7", 256)?, conv("model.9", [DIM, 256, 12], 6)?),
            ],
            last: conv("model.11", [DIM, DIM, 3], 1)?,
            layers: (0..2).map(layer).collect::<Result<_>>()?,
            downsample: Conv1d {
                weight: get("downsample.conv.conv.weight", &[LATENT, DIM, 32])?,
                bias: None,
                outs: LATENT,
                ins: DIM,
                kernel: 32,
                stride: 16,
                dilation: 1,
            },
        })
    }

    /// 24 kHz mono, padded with zeros to a whole number of frames: a row
    /// of `LATENT` a frame of `FRAME`.
    pub fn encode(&self, samples: &[f32]) -> Vec<f32> {
        if samples.is_empty() {
            return Vec::new();
        }
        let mut x = samples.to_vec();
        x.resize(samples.len().div_ceil(FRAME) * FRAME, 0.0);
        let (mut x, mut len) = self.first.causal(&x, 1, x.len());
        for (block, down) in &self.stages {
            x = block.apply(&x, down.ins, len);
            conv::elu(&mut x);
            (x, len) = down.causal(&x, down.ins, len);
        }
        conv::elu(&mut x);
        (x, len) = self.last.causal(&x, DIM, len);
        let mut x = transpose(&x, DIM, len);
        for layer in &self.layers {
            layer.apply(&mut x, len);
        }
        let x = transpose(&x, len, DIM);
        let (y, frames) = self.downsample.replicate(&x, DIM, len);
        transpose(&y, LATENT, frames)
    }

    /// An encoder of `fake_tensors(seed)`, through a file of them.
    #[cfg(test)]
    pub fn fake(seed: u64) -> Encoder {
        let tensors = Encoder::fake_tensors(seed);
        let bytes: Vec<Vec<u8>> = tensors
            .iter()
            .map(|(.., values)| values.iter().flat_map(|v| v.to_le_bytes()).collect())
            .collect();
        let file: Vec<_> = tensors
            .iter()
            .zip(bytes)
            .map(|((name, shape, _), bytes)| (name.as_str(), "F32", shape.as_slice(), bytes))
            .collect();
        Encoder::load(&safetensors::fake::file(&file)).unwrap()
    }

    /// The 43 tensors of an encoder, random, scaled so its activations stay
    /// near 1, and LayerNorm's weights 1 and biases 0.
    #[cfg(test)]
    pub fn fake_tensors(seed: u64) -> Vec<(String, Vec<usize>, Vec<f32>)> {
        let rng = std::cell::RefCell::new(super::Rng::seeded(seed));
        let made = std::cell::RefCell::new(Vec::new());
        Encoder::build(|name, shape| {
            let n = shape.iter().product();
            let values = match shape {
                [_] if name.contains(".norm") => {
                    vec![if name.ends_with("weight") { 1.0 } else { 0.0 }; n]
                }
                [_, ins @ ..] if !ins.is_empty() => {
                    let fan: usize = ins.iter().product();
                    super::gaussian(&mut rng.borrow_mut(), n, 1.0 / (fan as f32).sqrt())
                }
                _ => super::gaussian(&mut rng.borrow_mut(), n, 0.01),
            };
            made.borrow_mut()
                .push((name.to_string(), shape.to_vec(), values.clone()));
            Ok(values)
        })
        .unwrap();
        made.into_inner()
    }
}

/// A tensor's values in f32: a BF16 is an f32's top 16 bits, so exactly.
fn floats(dtype: &Dtype, bytes: &[u8]) -> Result<Vec<f32>> {
    Ok(match dtype {
        Dtype::F32 => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect(),
        Dtype::Other(t) if t == "BF16" => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from_bits(u32::from(u16::from_le_bytes(*b)) << 16))
            .collect(),
        other => bail!("{other:?}, not F32 or BF16"),
    })
}

/// `x`, `rows` of `cols`, as `cols` rows of `rows`.
fn transpose(x: &[f32], rows: usize, cols: usize) -> Vec<f32> {
    let mut y = vec![0.0; x.len()];
    for (r, row) in x.chunks_exact(cols).enumerate() {
        for (c, &v) in row.iter().enumerate() {
            y[c * rows + r] = v;
        }
    }
    y
}

/// Fills `out`'s rows of `width`, `f(row, values)` each, the rows split
/// in runs across the machine's threads.
fn rows(out: &mut [f32], width: usize, f: impl Fn(usize, &mut [f32]) + Sync) {
    if out.is_empty() {
        return;
    }
    let n = out.len() / width;
    let threads = std::thread::available_parallelism().map_or(1, |t| t.get());
    let per = n.div_ceil(threads.min(n));
    std::thread::scope(|scope| {
        for (i, run) in out.chunks_mut(per * width).enumerate() {
            let f = &f;
            scope.spawn(move || {
                for (r, row) in run.chunks_mut(width).enumerate() {
                    f(i * per + r, row);
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_encoder_gives_a_latent_per_80_ms() {
        let encoder = Encoder::fake(1);
        let noise =
            crate::tts::pocket::gaussian(&mut crate::tts::pocket::Rng::seeded(2), 24_000, 0.1);
        let latents = encoder.encode(&noise);
        assert_eq!(
            latents.len(),
            13 * LATENT,
            "24,000 samples padded to 24,960"
        );
        assert!(latents.iter().all(|v| v.is_finite()));
        assert!(latents.iter().any(|&v| v != 0.0));
        assert_eq!(encoder.encode(&noise[..FRAME]).len(), LATENT);
    }

    #[test]
    fn load_takes_bf16_and_refuses_a_tensor_missing_or_out_of_shape() {
        let tensors = Encoder::fake_tensors(3);
        assert_eq!(tensors.len(), 43);
        let file = |change: &dyn Fn(&str, &mut Vec<usize>) -> Option<&'static str>| {
            let entries: Vec<(String, &str, Vec<usize>, Vec<u8>)> = tensors
                .iter()
                .filter_map(|(name, shape, values)| {
                    let mut shape = shape.clone();
                    let dtype = change(name, &mut shape)?;
                    let bytes = values
                        .iter()
                        .flat_map(|v| ((v.to_bits() >> 16) as u16).to_le_bytes())
                        .collect();
                    Some((name.clone(), dtype, shape, bytes))
                })
                .collect();
            let entries: Vec<_> = entries
                .iter()
                .map(|(n, d, s, b)| (n.as_str(), *d, s.as_slice(), b.clone()))
                .collect();
            safetensors::fake::file(&entries)
        };
        let encoder = Encoder::load(&file(&|_, _| Some("BF16"))).unwrap();
        let (_, _, first) = &tensors[0];
        assert_eq!(tensors[0].0, "encoder.model.0.conv.weight");
        assert_eq!(
            encoder.first.weight[5],
            f32::from_bits(first[5].to_bits() & 0xffff_0000),
            "BF16 is the top half of an f32"
        );
        let error = |change: &dyn Fn(&str, &mut Vec<usize>) -> Option<&'static str>| {
            format!("{:#}", Encoder::load(&file(change)).err().unwrap())
        };
        assert_eq!(
            error(&|name, shape| {
                if name == "encoder.model.0.conv.weight" {
                    *shape = vec![64, 7, 1];
                }
                Some("BF16")
            }),
            "the encoder's tensor encoder.model.0.conv.weight is [64, 7, 1], not [64, 1, 7]"
        );
        assert_eq!(
            error(&|name, _| (name != "downsample.conv.conv.weight").then_some("BF16")),
            "the encoder has no tensor downsample.conv.conv.weight"
        );
        assert!(
            error(&|name, _| Some(if name.ends_with("norm1.bias") {
                "I64"
            } else {
                "BF16"
            }))
            .contains("I64")
        );
    }

    /// Kyutai's PyTorch on the spike's 27 s prompt
    /// (`target/emma-clone/emma-prompt.wav`): the prompt its `end_on_pause`
    /// made and the latents its Mimi made of that, beside ours from the
    /// cache's encoder.
    #[test]
    #[ignore = "needs the gated encoder in the cache and target/emma-clone/reference-mimi"]
    fn the_encoder_matches_kyutai_s_latents() {
        let reference = crate::tts::pocket::clips::target("emma-clone/reference-mimi");
        let shapes: serde_json::Value =
            serde_json::from_slice(&std::fs::read(reference.join("shapes.json")).unwrap()).unwrap();
        let read = |name: &str| -> Vec<f32> {
            let bytes = std::fs::read(reference.join(format!("{name}.bin"))).unwrap();
            let values: Vec<f32> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect();
            let shape = shapes[name].as_array().unwrap().iter();
            let n: u64 = shape.map(|d| d.as_u64().unwrap()).product();
            assert_eq!(values.len() as u64, n, "{name}");
            values
        };
        let (prepared, theirs) = (read("prepared"), read("latents"));
        assert_eq!(shapes["latents"][1], LATENT);
        let path = crate::models::cache_dir()
            .unwrap()
            .join("pocket-tts-encoder/mimi-encoder.safetensors");
        let encoder = Encoder::load(&std::fs::read(path).unwrap()).unwrap();
        let start = std::time::Instant::now();
        let ours = encoder.encode(&prepared);
        let took = start.elapsed();
        assert_eq!(ours.len() / LATENT, theirs.len() / LATENT, "T");
        let rms = |x: &mut dyn Iterator<Item = f32>| {
            let (sum, n) = x.fold((0f64, 0usize), |(s, n), v| {
                (s + f64::from(v).powi(2), n + 1)
            });
            (sum / n as f64).sqrt()
        };
        let level = rms(&mut theirs.iter().copied());
        let off = rms(&mut ours.iter().zip(&theirs).map(|(a, b)| a - b));
        let worst = ours
            .iter()
            .zip(&theirs)
            .map(|(a, b)| (a - b).abs())
            .fold(0f32, f32::max);
        println!(
            "T {}: reference RMS {level:.5}, difference RMS {off:.3e} ({:.4}%), max |difference| {worst:.3e}, encoded {:.0} ms of audio in {took:.2?}",
            theirs.len() / LATENT,
            100.0 * off / level,
            prepared.len() as f32 / 24.0
        );
        assert!(off < 0.01 * level, "{off} against {level}");
        if !cfg!(debug_assertions) {
            assert!(took.as_secs_f32() < 15.0, "{took:?}");
        }
    }
}
