//! A voice of the user's own, as files: its state for a pack in Kyutai's
//! layout, which `safetensors::snapshot` reads as it reads Kyutai's own
//! voices and Kyutai's package could load, and the latents Mimi's encoder
//! heard in its prompt, from which a pack's state is made the first time
//! it is wanted.

use super::safetensors::{self, Dtype};
use super::{LATENT, Snapshot};
use anyhow::{Context, Result, ensure};
use std::path::Path;

/// The latents' file, in a user voice's directory.
pub const LATENTS: &str = "latents.safetensors";

/// `snapshot` as Kyutai's `export_model_state` writes a voice: per layer
/// `transformer.layers.{i}.self_attn/cache`, F32 `[2, 1, n, 16, 64]`, its
/// K rows then its V rows, `/offset`, I64 `[1]`, the `n` positions filled,
/// and `/pad`, I64 `[1]`, 0.
pub fn write(snapshot: &Snapshot) -> Vec<u8> {
    let n = snapshot.positions;
    let shape = [2, 1, n, 16, 64];
    let offset = (n as i64).to_le_bytes();
    let pad = 0i64.to_le_bytes();
    let layers: Vec<(String, Vec<u8>)> = snapshot
        .layers
        .iter()
        .enumerate()
        .map(|(i, (k, v))| {
            let cache = k.iter().chain(v).flat_map(|x| x.to_le_bytes()).collect();
            (format!("transformer.layers.{i}.self_attn"), cache)
        })
        .collect();
    let names: Vec<[String; 3]> = layers
        .iter()
        .map(|(module, _)| ["cache", "offset", "pad"].map(|key| format!("{module}/{key}")))
        .collect();
    let mut tensors: Vec<(&str, Dtype, &[usize], &[u8])> = Vec::new();
    for ([cache, offset_name, pad_name], (_, bytes)) in names.iter().zip(&layers) {
        tensors.push((cache, Dtype::F32, &shape, bytes));
        tensors.push((offset_name, Dtype::I64, &[1], &offset));
        tensors.push((pad_name, Dtype::I64, &[1], &pad));
    }
    safetensors::write(&tensors)
}

/// The latents of a prompt, rows of `LATENT`, as one tensor `latents`, F32
/// `[T, 32]`.
pub fn write_latents(latents: &[f32]) -> Vec<u8> {
    let bytes: Vec<u8> = latents.iter().flat_map(|x| x.to_le_bytes()).collect();
    let shape = [latents.len() / LATENT, LATENT];
    safetensors::write(&[("latents", Dtype::F32, &shape, &bytes)])
}

/// The latents in a file `write_latents` wrote.
pub fn read_latents(bytes: &[u8]) -> Result<Vec<f32>> {
    let tensors = safetensors::read(bytes)?;
    let latents = tensors
        .iter()
        .find(|(name, ..)| name == "latents")
        .context("a voice's latents file holds no latents")?;
    ensure!(
        matches!(latents.2.as_slice(), [_, LATENT]),
        "a voice's latents are {:?}, not rows of {LATENT}",
        latents.2
    );
    safetensors::f32_of(latents)
}

/// `bytes` written to `path` by way of `<path>.part`, so a file cut short
/// is never read as a voice's.
pub fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let saved = std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, path));
    if saved.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    saved.with_context(|| format!("write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::pocket::DIM;

    #[test]
    fn a_written_state_reads_back_as_the_same_snapshot() {
        let rows = |layer: usize, sign: f32| -> Vec<f32> {
            (0..3 * DIM)
                .map(|i| sign * (1000 * layer + i) as f32)
                .collect()
        };
        let snapshot = Snapshot {
            layers: (0..2).map(|l| (rows(l, 1.0), rows(l, -1.0))).collect(),
            positions: 3,
        };
        let bytes = write(&snapshot);
        assert_eq!(safetensors::snapshot(&bytes).unwrap(), snapshot);
        let tensors = safetensors::read(&bytes).unwrap();
        let find = |name: &str| tensors.iter().find(|(n, ..)| n == name).unwrap();
        let (_, dtype, shape, _) = find("transformer.layers.1.self_attn/cache");
        assert_eq!(
            (dtype, shape.as_slice()),
            (&Dtype::F32, &[2, 1, 3, 16, 64][..])
        );
        for (key, value) in [("offset", 3i64), ("pad", 0)] {
            let (_, dtype, shape, data) = find(&format!("transformer.layers.1.self_attn/{key}"));
            assert_eq!((dtype, shape.as_slice()), (&Dtype::I64, &[1][..]), "{key}");
            assert_eq!(
                i64::from_le_bytes((*data).try_into().unwrap()),
                value,
                "{key}"
            );
        }
        assert_eq!(tensors.len(), 6, "3 a layer, as Kyutai's");
    }

    #[test]
    fn latents_round_trip() {
        let latents: Vec<f32> = (0..3 * LATENT).map(|i| i as f32 * 0.5 - 7.0).collect();
        let bytes = write_latents(&latents);
        assert_eq!(read_latents(&bytes).unwrap(), latents);
        let tensors = safetensors::read(&bytes).unwrap();
        let (name, dtype, shape, _) = &tensors[0];
        assert_eq!(
            (name.as_str(), dtype, shape.as_slice()),
            ("latents", &Dtype::F32, &[3, LATENT][..])
        );
        let other = safetensors::write(&[("latents", Dtype::F32, &[2, 16], &[0; 128])]);
        assert!(read_latents(&other).is_err(), "rows of 16");
        assert!(read_latents(&safetensors::write(&[])).is_err(), "none");
    }
}
