//! The little of safetensors a voice's state needs: an 8-byte header
//! length, the header's JSON, then the tensors' bytes. Written rather than
//! pulled in, as FluidAudio's `PocketTtsConstantsLoader` does.

use super::{DIM, Snapshot};
use anyhow::{Context, Result, bail, ensure};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dtype {
    F32,
    /// Kyutai's weights: the top half of an F32.
    Bf16,
    I64,
    Other(String),
}

impl Dtype {
    /// The type a header names.
    pub fn parse(name: &str) -> Self {
        match name {
            "F32" => Self::F32,
            "BF16" => Self::Bf16,
            "I64" => Self::I64,
            _ => Self::Other(name.to_string()),
        }
    }

    /// Its name in a header.
    pub fn name(&self) -> &str {
        match self {
            Self::F32 => "F32",
            Self::Bf16 => "BF16",
            Self::I64 => "I64",
            Self::Other(name) => name,
        }
    }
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
        tensors.push((name, Dtype::parse(&entry.dtype), entry.shape, bytes));
    }
    Ok(tensors)
}

/// A safetensors file of `tensors`, each `(name, dtype, shape, bytes)`:
/// the header's keys sorted, and the bytes in that order.
pub fn write(tensors: &[(&str, Dtype, &[usize], &[u8])]) -> Vec<u8> {
    let mut sorted: Vec<_> = tensors.iter().collect();
    sorted.sort_by_key(|(name, ..)| *name);
    let mut header = serde_json::Map::new();
    header.insert("__metadata__".into(), serde_json::json!({"format": "pt"}));
    let mut data = Vec::new();
    for (name, dtype, shape, bytes) in sorted {
        let start = data.len();
        data.extend_from_slice(bytes);
        header.insert(
            name.to_string(),
            serde_json::json!({"dtype": dtype.name(), "shape": shape, "data_offsets": [start, data.len()]}),
        );
    }
    let header = serde_json::Value::Object(header).to_string().into_bytes();
    let mut out = (header.len() as u64).to_le_bytes().to_vec();
    out.extend(header);
    out.extend(data);
    out
}

/// BF16 values as F32, exactly: each is an F32's top 16 bits.
pub fn bf16_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f32::from_bits(u32::from(u16::from_le_bytes(*b)) << 16))
        .collect()
}

/// A tensor's values as F32, from F32 or BF16.
pub fn f32_of(tensor: &Tensor) -> Result<Vec<f32>> {
    let (name, dtype, shape, bytes) = tensor;
    let size = match dtype {
        Dtype::F32 => 4,
        Dtype::Bf16 => 2,
        _ => bail!("the tensor {name} is {}, not F32 or BF16", dtype.name()),
    };
    let wanted = size * shape.iter().product::<usize>();
    ensure!(
        bytes.len() == wanted,
        "the tensor {name} is {} bytes, not the {wanted} of its shape",
        bytes.len()
    );
    Ok(match dtype {
        Dtype::F32 => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect(),
        _ => bf16_to_f32(bytes),
    })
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
    use super::Dtype;

    /// A safetensors file of `tensors`, each `(name, dtype, shape, bytes)`.
    pub fn file(tensors: &[(&str, &str, &[usize], Vec<u8>)]) -> Vec<u8> {
        let tensors: Vec<_> = tensors
            .iter()
            .map(|(name, dtype, shape, bytes)| {
                (*name, Dtype::parse(dtype), *shape, bytes.as_slice())
            })
            .collect();
        super::write(&tensors)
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
    fn write_then_read_gives_the_tensors_back() {
        let a: Vec<u8> = [1.5f32, -2.0]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        let b = [0x80, 0x3f, 0x00, 0xc0, 0x00, 0x00];
        let c = 7i64.to_le_bytes();
        let tensors: [(&str, Dtype, &[usize], &[u8]); 3] = [
            ("a", Dtype::F32, &[2], &a),
            ("b.weight", Dtype::Bf16, &[1, 3], &b),
            ("c", Dtype::I64, &[1], &c),
        ];
        let bytes = write(&tensors);
        let read: Vec<_> = read(&bytes).unwrap();
        let back: Vec<(&str, Dtype, &[usize], &[u8])> = read
            .iter()
            .map(|(name, dtype, shape, data)| {
                (name.as_str(), dtype.clone(), shape.as_slice(), *data)
            })
            .collect();
        assert_eq!(back, tensors);
        let length = u64::from_le_bytes(bytes[..8].try_into().unwrap()) as usize;
        let header: serde_json::Value = serde_json::from_slice(&bytes[8..8 + length]).unwrap();
        assert_eq!(header["__metadata__"], serde_json::json!({"format": "pt"}));
        assert_eq!(header["b.weight"]["dtype"], "BF16");
        assert_eq!(
            header["c"]["data_offsets"],
            serde_json::json!([14, 22]),
            "offsets run on in the names' order"
        );
        assert_eq!(bytes.len(), 8 + length + 22);
    }

    #[test]
    fn write_sorts_the_tensors_by_name() {
        let tensors: [(&str, Dtype, &[usize], &[u8]); 2] = [
            ("z", Dtype::I64, &[1], &[1; 8]),
            ("a", Dtype::I64, &[1], &[2; 8]),
        ];
        let names: Vec<_> = read(&write(&tensors))
            .unwrap()
            .into_iter()
            .map(|(name, _, _, data)| (name, data[0]))
            .collect();
        assert_eq!(names, [("a".to_string(), 2), ("z".to_string(), 1)]);
    }

    #[test]
    fn bf16_converts_exactly() {
        assert_eq!(
            bf16_to_f32(&[0x80, 0x3f, 0x00, 0xc0, 0x00, 0x00]),
            [1.0, -2.0, 0.0]
        );
    }

    #[test]
    fn f32_of_refuses_an_i64() {
        let bytes = write(&[
            ("f", Dtype::F32, &[1], &0.25f32.to_le_bytes()),
            ("h", Dtype::Bf16, &[2], &[0x80, 0x3f, 0x00, 0xc0]),
            ("i", Dtype::I64, &[1], &7i64.to_le_bytes()),
        ]);
        let tensors = read(&bytes).unwrap();
        assert_eq!(f32_of(&tensors[0]).unwrap(), [0.25]);
        assert_eq!(f32_of(&tensors[1]).unwrap(), [1.0, -2.0]);
        let error = f32_of(&tensors[2]).unwrap_err().to_string();
        assert!(error.contains("I64"), "{error}");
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
