//! The little of safetensors a voice's state needs: an 8-byte header
//! length, the header's JSON, then the tensors' bytes. Written rather than
//! pulled in, as FluidAudio's `PocketTtsConstantsLoader` does.

use super::{DIM, Snapshot};
use anyhow::{Context, Result, bail, ensure};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dtype {
    F32,
    I64,
    Other(String),
}

/// A tensor in a file: its name, type, shape and bytes.
pub type Tensor<'a> = (String, Dtype, Vec<usize>, &'a [u8]);

/// Each tensor in a safetensors file's `bytes`, by name.
pub fn read(bytes: &[u8]) -> Result<Vec<Tensor<'_>>> {
    let length = bytes
        .get(..8)
        .context("a safetensors file without its header's length")?;
    let length = usize::try_from(u64::from_le_bytes(length.try_into()?))?;
    let header = 8usize
        .checked_add(length)
        .and_then(|end| bytes.get(8..end))
        .context("a safetensors header past the end of its file")?;
    let data = &bytes[8 + length..];
    let header: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(header)?;
    let mut tensors = Vec::new();
    for (name, entry) in header {
        if name == "__metadata__" {
            continue;
        }
        let entry: Entry =
            serde_json::from_value(entry).with_context(|| format!("the tensor {name}"))?;
        let [start, end] = entry.data_offsets;
        let Some(bytes) = (start <= end).then(|| data.get(start..end)).flatten() else {
            bail!("the tensor {name} runs past the end of its file");
        };
        let dtype = match entry.dtype.as_str() {
            "F32" => Dtype::F32,
            "I64" => Dtype::I64,
            _ => Dtype::Other(entry.dtype),
        };
        tensors.push((name, dtype, entry.shape, bytes));
    }
    Ok(tensors)
}

#[derive(serde::Deserialize)]
struct Entry {
    dtype: String,
    shape: Vec<usize>,
    data_offsets: [usize; 2],
}

/// A voice's state, as Kyutai's model leaves it after hearing the voice:
/// each layer's `transformer.layers.{i}.self_attn/cache`, F32
/// `[2, 1, seq, 16, 64]`, K then V, and its `offset`, I64 `[1]`, the
/// positions filled.
pub fn snapshot(bytes: &[u8]) -> Result<Snapshot> {
    let tensors = read(bytes)?;
    let find = |name: String| tensors.iter().find(|(n, ..)| *n == name);
    let mut layers = Vec::new();
    let mut positions = None;
    while let Some((_, dtype, shape, cache)) = find(format!(
        "transformer.layers.{}.self_attn/cache",
        layers.len()
    )) {
        let i = layers.len();
        let Some((_, Dtype::I64, _, offset)) =
            find(format!("transformer.layers.{i}.self_attn/offset"))
        else {
            bail!("layer {i} of a voice has no I64 offset");
        };
        let offset = usize::try_from(i64::from_le_bytes((*offset).try_into()?))?;
        ensure!(
            *dtype == Dtype::F32 && matches!(shape.as_slice(), [2, 1, _, 16, 64]),
            "layer {i} of a voice is {dtype:?} {shape:?}, not F32 [2, 1, seq, 16, 64]"
        );
        let seq = shape[2];
        ensure!(
            offset <= seq,
            "layer {i} of a voice fills {offset} of its {seq} positions"
        );
        ensure!(
            positions.is_none_or(|p| p == offset),
            "a voice's layers fill different positions"
        );
        positions = Some(offset);
        let floats: Vec<f32> = cache
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        ensure!(
            floats.len() == 2 * seq * DIM,
            "layer {i} of a voice holds {} values, not {}",
            floats.len(),
            2 * seq * DIM
        );
        let (k, v) = floats.split_at(seq * DIM);
        layers.push((k[..offset * DIM].to_vec(), v[..offset * DIM].to_vec()));
    }
    ensure!(!layers.is_empty(), "a voice with no layers");
    Ok(Snapshot {
        layers,
        positions: positions.unwrap_or_default(),
    })
}

#[cfg(test)]
pub(crate) mod fake {
    /// A safetensors file of `tensors`, each `(name, dtype, shape, bytes)`.
    pub fn file(tensors: &[(&str, &str, &[usize], Vec<u8>)]) -> Vec<u8> {
        let mut header = serde_json::Map::new();
        let mut data = Vec::new();
        for (name, dtype, shape, bytes) in tensors {
            let start = data.len();
            data.extend_from_slice(bytes);
            header.insert(
                name.to_string(),
                serde_json::json!({"dtype": dtype, "shape": shape, "data_offsets": [start, data.len()]}),
            );
        }
        header.insert("__metadata__".into(), serde_json::json!({"format": "pt"}));
        let header = serde_json::to_vec(&header).unwrap();
        let mut out = (header.len() as u64).to_le_bytes().to_vec();
        out.extend(header);
        out.extend(data);
        out
    }

    /// A voice's state of `layers` layers and `seq` positions, each K row
    /// filled with its layer and position, as `1000 * layer + position`,
    /// and each V row with the negative.
    pub fn voice(layers: usize, seq: usize) -> Vec<u8> {
        let row = 16 * 64;
        let caches: Vec<(String, Vec<u8>, Vec<u8>)> = (0..layers)
            .map(|layer| {
                let value = |p: usize| (1000 * layer + p) as f32;
                let k = (0..seq).flat_map(|p| vec![value(p); row]);
                let v = (0..seq).flat_map(|p| vec![-value(p); row]);
                let cache = k.chain(v).flat_map(f32::to_le_bytes).collect();
                (
                    format!("transformer.layers.{layer}"),
                    cache,
                    (seq as i64).to_le_bytes().to_vec(),
                )
            })
            .collect();
        let shape = [2, 1, seq, 16, 64];
        let names: Vec<(String, String)> = caches
            .iter()
            .map(|(prefix, ..)| {
                (
                    format!("{prefix}.self_attn/cache"),
                    format!("{prefix}.self_attn/offset"),
                )
            })
            .collect();
        let mut tensors: Vec<(&str, &str, &[usize], Vec<u8>)> = Vec::new();
        for ((cache, offset), (_, data, position)) in names.iter().zip(&caches) {
            tensors.push((cache, "F32", &shape, data.clone()));
            tensors.push((offset, "I64", &[1], position.clone()));
        }
        file(&tensors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_finds_each_tensor_by_its_offsets() {
        let bytes = fake::file(&[
            (
                "a",
                "F32",
                &[2],
                [1.5f32, -2.0]
                    .iter()
                    .flat_map(|x| x.to_le_bytes())
                    .collect(),
            ),
            ("b", "I64", &[1], 7i64.to_le_bytes().to_vec()),
        ]);
        let tensors = read(&bytes).unwrap();
        assert_eq!(tensors.len(), 2, "the metadata is not a tensor");
        let (name, dtype, shape, data) = &tensors[0];
        assert_eq!(
            (name.as_str(), dtype, shape.as_slice()),
            ("a", &Dtype::F32, &[2][..])
        );
        assert_eq!(data.len(), 8);
        assert_eq!(f32::from_le_bytes(data[4..].try_into().unwrap()), -2.0);
        let (name, dtype, shape, data) = &tensors[1];
        assert_eq!(
            (name.as_str(), dtype, shape.as_slice()),
            ("b", &Dtype::I64, &[1][..])
        );
        assert_eq!(i64::from_le_bytes((*data).try_into().unwrap()), 7);
    }

    #[test]
    fn a_file_cut_short_or_overrun_is_refused() {
        let bytes = fake::file(&[("a", "F32", &[2], vec![0; 8])]);
        assert!(read(&bytes[..bytes.len() - 1]).is_err(), "data cut short");
        assert!(read(&bytes[..6]).is_err(), "no header length");
        let mut long = bytes.clone();
        long[..8].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(read(&long).is_err(), "a header past the end");
    }

    #[test]
    fn a_voice_is_its_k_and_v_rows_per_layer() {
        let snapshot = snapshot(&fake::voice(2, 3)).unwrap();
        assert_eq!(snapshot.positions, 3);
        assert_eq!(snapshot.layers.len(), 2);
        let (k, v) = &snapshot.layers[1];
        assert_eq!((k.len(), v.len()), (3 * 1024, 3 * 1024));
        assert_eq!((k[0], k[2 * 1024], v[2 * 1024]), (1000.0, 1002.0, -1002.0));
    }

    #[test]
    fn a_voice_with_a_layer_missing_or_its_offset_past_its_rows_is_refused() {
        let offset = 9i64.to_le_bytes().to_vec();
        let shape = [2, 1, 2, 16, 64];
        let cache = vec![0u8; 2 * 2 * 1024 * 4];
        let past = fake::file(&[
            (
                "transformer.layers.0.self_attn/cache",
                "F32",
                &shape,
                cache.clone(),
            ),
            ("transformer.layers.0.self_attn/offset", "I64", &[1], offset),
        ]);
        assert!(snapshot(&past).is_err(), "an offset past its rows");
        let gap = fake::file(&[
            ("transformer.layers.1.self_attn/cache", "F32", &shape, cache),
            (
                "transformer.layers.1.self_attn/offset",
                "I64",
                &[1],
                2i64.to_le_bytes().to_vec(),
            ),
        ]);
        assert!(snapshot(&gap).is_err(), "no layer 0");
        assert!(snapshot(&fake::file(&[])).is_err(), "no layers");
    }
}
