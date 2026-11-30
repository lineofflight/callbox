//! Pocket through Core ML: lineofflight's conversion of each pack into
//! four models (`lineofflight/pocket-tts-coreml`), by FluidInference's
//! recipe, run as FluidAudio's `PocketTtsSynthesizer` runs its `.ane`
//! models (<https://github.com/FluidInference/FluidAudio>, Apache-2.0).
//!
//! `cond_prefill_ane` writes the voice's and text's K and V into the
//! cache in one call, Core ML free to put it on the GPU; `flowlm_step_ane`,
//! the transformer, steps a position at a time on the CPU (see `UNITS`),
//! its cache split into K and V, each layer `[1, 512, 16, 64]`, passed in
//! and taken back out every step; `flow_decoder_fused` runs the flow's 8
//! Euler steps in one call on the Neural Engine; and `mimi_decoder` turns a
//! latent into 80 ms of audio on the CPU, where its state's half precision
//! does not compound into beeps as it does on the Neural Engine. Every
//! input and output is single precision. A token's embedding is its row of
//! the pack's `text_embed_table.bin`, and the BOS latent its `bos_emb.bin`.

use super::packs::{MIMI_STATE, MODELS};
use super::{Backend, DIM, FRAME, KV_LEN, LATENT, Session, Snapshot};
use anyhow::{Context, Result, bail, ensure};
pub use common::coreml::Placement;
use common::coreml::{self as ml, Feature};
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_ml::{MLComputeUnits, MLModel, MLMultiArray, MLMultiArrayDataType};
use objc2_foundation::NSString;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// The tokens the prefill takes in one call, padded to it.
const PREFILL: usize = 256;
/// A layer's K or V cache.
const CACHE: [usize; 4] = [1, KV_LEN, 16, 64];

/// Where each model runs, in `MODELS` order: FluidAudio's `.ane` placement
/// but the FlowLM's, which is on the CPU. On the Neural Engine it puts
/// words that were never written before a short text ("Come on. The tests
/// pass."), as neither the CPU nor the GPU does, nor Kyutai's PyTorch; on
/// the CPU it also takes less time a step, and a little more CPU.
const UNITS: [MLComputeUnits; 4] = [
    MLComputeUnits::All,
    MLComputeUnits::CPUOnly,
    MLComputeUnits::All,
    MLComputeUnits::CPUOnly,
];

/// Mimi's state, in the order FluidAudio pairs it with its successors.
const MIMI_ORDER: [&str; 24] = [
    "upsample_partial",
    "attn0_cache",
    "attn0_offset",
    "attn1_cache",
    "attn1_offset",
    "conv0_prev",
    "conv0_first",
    "convtr0_partial",
    "res0_conv0_prev",
    "res0_conv0_first",
    "res0_conv1_prev",
    "res0_conv1_first",
    "convtr1_partial",
    "res1_conv0_prev",
    "res1_conv0_first",
    "res1_conv1_prev",
    "res1_conv1_first",
    "convtr2_partial",
    "res2_conv0_prev",
    "res2_conv0_first",
    "res2_conv1_prev",
    "res2_conv1_first",
    "conv_final_prev",
    "conv_final_first",
];

/// The digits a name ends in: Core ML's `var_` numbers.
fn number(name: &str) -> Option<u64> {
    let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    name[name.len() - digits..].parse().ok()
}

/// Mimi's audio output, and each state input with its successor, as
/// `PocketTtsMimiKeys.swift` pairs them: an output of an input's own name
/// is passed through; any other is the input of its shape that comes
/// first, in `MIMI_ORDER`, to the output of that shape with the lowest
/// `var_` number left. Every state input must be one of `MIMI_ORDER`.
fn mimi_pairs(inputs: &[Feature], outputs: &[Feature]) -> Result<(String, Vec<(Feature, String)>)> {
    let audio: Vec<&Feature> = outputs
        .iter()
        .filter(|o| o.shape == [1, 1, FRAME])
        .collect();
    let [audio] = audio.as_slice() else {
        bail!(
            "Mimi has {} outputs of [1, 1, {FRAME}], not one",
            audio.len()
        );
    };
    let states: Vec<&Feature> = inputs.iter().filter(|i| i.name != "latent").collect();
    if let Some(unknown) = states
        .iter()
        .find(|i| !MIMI_ORDER.contains(&i.name.as_str()))
    {
        bail!("Mimi takes {}, which callbox does not know", unknown.name);
    }
    let mut rest: Vec<&Feature> = outputs
        .iter()
        .filter(|o| o.name != audio.name && !states.iter().any(|i| i.name == o.name))
        .collect();
    rest.sort_by_key(|o| (number(&o.name).unwrap_or(u64::MAX), o.name.clone()));
    let mut pairs = Vec::new();
    for name in MIMI_ORDER {
        let input = states
            .iter()
            .find(|i| i.name == name)
            .with_context(|| format!("Mimi takes no {name}"))?;
        let output = if outputs.iter().any(|o| o.name == name) {
            name.to_string()
        } else {
            let at = rest
                .iter()
                .position(|o| o.shape == input.shape)
                .with_context(|| format!("Mimi gives nothing of {:?} for {name}", input.shape))?;
            rest.remove(at).name.clone()
        };
        pairs.push(((*input).clone(), output));
    }
    Ok((audio.name.clone(), pairs))
}

/// Mimi's starting state for each of `inputs`, from its file in `dir`, as
/// FluidAudio reads it: zeros where there is none, but a file of another
/// size than its input is an error, not taken for zeros.
fn initial_state<'a>(
    dir: &Path,
    inputs: impl Iterator<Item = &'a Feature>,
) -> Result<Vec<(Vec<usize>, Vec<f32>)>> {
    inputs
        .map(|input| {
            let count: usize = input.shape.iter().product();
            let file = dir.join(format!("{}.bin", input.name));
            let bytes = match std::fs::read(&file) {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![0; 4 * count],
                Err(e) => return Err(e).with_context(|| format!("read {}", file.display())),
            };
            ensure!(
                bytes.len() == 4 * count,
                "Mimi's {} is {} bytes, not the {count} floats of {:?}",
                input.name,
                bytes.len(),
                input.shape
            );
            let values = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect();
            Ok((input.shape.clone(), values))
        })
        .collect()
}

/// `count` little-endian f32 from the file at `path`, or as many as there
/// are when `count` is None.
fn floats(path: &Path, count: Option<usize>) -> Result<Vec<f32>> {
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    ensure!(
        count.is_none_or(|n| bytes.len() == 4 * n),
        "{} is {} bytes, not {} floats",
        path.display(),
        bytes.len(),
        count.unwrap_or_default()
    );
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect())
}

/// The rows of `table`, `DIM` wide, of each of `ids`.
fn lookup(table: &[f32], ids: &[u32]) -> Result<Vec<f32>> {
    let rows = table.len() / DIM;
    let mut embeddings = Vec::with_capacity(ids.len() * DIM);
    for &id in ids {
        let row = id as usize;
        ensure!(
            row < rows,
            "token {id} is past the embedding table's {rows} rows"
        );
        embeddings.extend_from_slice(&table[row * DIM..(row + 1) * DIM]);
    }
    Ok(embeddings)
}

/// Fails unless `features` holds `name`, single precision, of `shape`.
fn expect(features: &[Feature], name: &str, shape: &[usize], model: &str) -> Result<()> {
    let feature = features
        .iter()
        .find(|f| f.name == name)
        .with_context(|| format!("{model} has no {name}"))?;
    ensure!(
        feature.shape == shape && feature.kind == MLMultiArrayDataType::Float32,
        "{model}'s {name} is {:?} {:?}, not single precision {shape:?}",
        feature.kind,
        feature.shape
    );
    Ok(())
}

/// The names the models' features go by, made once.
struct Names {
    conditioning: Retained<NSString>,
    valid_len: Retained<NSString>,
    sequence: Retained<NSString>,
    transformer_out: Retained<NSString>,
    is_eos: Retained<NSString>,
    latent_init: Retained<NSString>,
    latent_final: Retained<NSString>,
    latent: Retained<NSString>,
    audio: Retained<NSString>,
    /// Per layer: `k_cache`, `v_cache`, `position`, and what each becomes.
    layers: Vec<[Retained<NSString>; 6]>,
    /// Per state of Mimi's: the input, and what it becomes.
    mimi: Vec<(Retained<NSString>, Retained<NSString>)>,
}

pub struct CoreMl {
    prefill: Retained<MLModel>,
    step: Retained<MLModel>,
    flow: Retained<MLModel>,
    mimi: Retained<MLModel>,
    names: Names,
    /// Each token's embedding, rows of `DIM`.
    table: Vec<f32>,
    /// The latent the first step reads.
    bos: Vec<f32>,
    /// Mimi's initial state, per state: its shape and values.
    mimi_start: Vec<(Vec<usize>, Vec<f32>)>,
    /// Held by each session, so one runs at a time.
    turn: Mutex<()>,
}

// SAFETY: Core ML's models may be used from any thread; the arrays made
// here stay in the session that makes them; and `turn` lets one session
// run at a time.
unsafe impl Send for CoreMl {}
unsafe impl Sync for CoreMl {}

impl CoreMl {
    /// Loads the pack in `pack`, a language's directory in the cache, its
    /// constants, and Mimi's initial state beside it.
    pub fn load(pack: &Path) -> Result<CoreMl> {
        Self::load_on(pack, UNITS[1])
    }

    /// As `load`, the FlowLM on `flowlm`: for measuring the others.
    pub fn load_on(pack: &Path, flowlm: MLComputeUnits) -> Result<CoreMl> {
        let started = Instant::now();
        let constants = pack.join("constants_bin");
        let table = floats(&constants.join("text_embed_table.bin"), None)?;
        ensure!(
            !table.is_empty() && table.len() % DIM == 0,
            "the embedding table has {} values, not rows of {DIM}",
            table.len()
        );
        let bos = floats(&constants.join("bos_emb.bin"), Some(LATENT))?;
        let mut units = UNITS;
        units[1] = flowlm;
        let models = autoreleasepool(|_| {
            MODELS
                .iter()
                .zip(units)
                .map(|(model, units)| ml::load(&pack.join(model), units))
                .collect::<Result<Vec<_>>>()
        })?;
        let [prefill, step, flow, mimi] = <[_; 4]>::try_from(models).expect("four models");
        let (prefill_in, prefill_out) = ml::features(&prefill);
        let (step_in, step_out) = ml::features(&step);
        let (flow_in, flow_out) = ml::features(&flow);
        let (mimi_in, mimi_out) = ml::features(&mimi);
        let layers = step_in
            .iter()
            .filter(|f| f.name.starts_with("k_cache"))
            .count();
        ensure!(layers > 0, "the FlowLM takes no cache");
        for i in 0..layers {
            for (features, name, model) in [
                (&prefill_in, format!("k_cache{i}"), "cond_prefill"),
                (&prefill_in, format!("v_cache{i}"), "cond_prefill"),
                (&prefill_out, format!("new_k_cache{i}"), "cond_prefill"),
                (&prefill_out, format!("new_v_cache{i}"), "cond_prefill"),
                (&step_in, format!("k_cache{i}"), "the FlowLM"),
                (&step_in, format!("v_cache{i}"), "the FlowLM"),
                (&step_out, format!("new_k_cache{i}"), "the FlowLM"),
                (&step_out, format!("new_v_cache{i}"), "the FlowLM"),
            ] {
                expect(features, &name, &CACHE, model)?;
            }
            for (features, name, model) in [
                (&prefill_in, format!("position{i}"), "cond_prefill"),
                (&prefill_out, format!("new_position{i}"), "cond_prefill"),
                (&step_in, format!("position{i}"), "the FlowLM"),
                (&step_out, format!("new_position{i}"), "the FlowLM"),
            ] {
                expect(features, &name, &[1], model)?;
            }
        }
        expect(
            &prefill_in,
            "conditioning",
            &[1, PREFILL, DIM],
            "cond_prefill",
        )?;
        expect(&prefill_in, "valid_len", &[1], "cond_prefill")?;
        expect(&step_in, "sequence", &[1, 1, LATENT], "the FlowLM")?;
        expect(&step_out, "transformer_out", &[1, 1, DIM], "the FlowLM")?;
        expect(&step_out, "is_eos", &[1, 1, 1], "the FlowLM")?;
        expect(&flow_in, "transformer_out", &[1, DIM], "the flow")?;
        expect(&flow_in, "latent_init", &[1, LATENT], "the flow")?;
        expect(&flow_out, "latent_final", &[1, LATENT], "the flow")?;
        expect(&mimi_in, "latent", &[1, LATENT], "Mimi")?;
        let (audio, pairs) = mimi_pairs(&mimi_in, &mimi_out)?;
        let state = pack
            .parent()
            .and_then(Path::parent)
            .context("a pack outside the packs' directory")?
            .join(MIMI_STATE);
        let mimi_start = initial_state(&state, pairs.iter().map(|(input, _)| input))?;
        let s = NSString::from_str;
        let names = Names {
            conditioning: s("conditioning"),
            valid_len: s("valid_len"),
            sequence: s("sequence"),
            transformer_out: s("transformer_out"),
            is_eos: s("is_eos"),
            latent_init: s("latent_init"),
            latent_final: s("latent_final"),
            latent: s("latent"),
            audio: s(&audio),
            layers: (0..layers)
                .map(|i| {
                    [
                        s(&format!("k_cache{i}")),
                        s(&format!("v_cache{i}")),
                        s(&format!("position{i}")),
                        s(&format!("new_k_cache{i}")),
                        s(&format!("new_v_cache{i}")),
                        s(&format!("new_position{i}")),
                    ]
                })
                .collect(),
            mimi: pairs
                .iter()
                .map(|(input, output)| (s(&input.name), s(output)))
                .collect(),
        };
        tracing::info!(
            "Pocket's Core ML models loaded from {} in {:.2} s",
            pack.display(),
            started.elapsed().as_secs_f32()
        );
        Ok(CoreMl {
            prefill,
            step,
            flow,
            mimi,
            names,
            table,
            bos,
            mimi_start,
            turn: Mutex::new(()),
        })
    }

    /// Where Core ML plans to run each of the pack's models in `pack`,
    /// loaded as `load` loads them (macOS 14.4 and later).
    pub fn placements(pack: &Path) -> Result<Vec<(&'static str, Placement)>> {
        MODELS
            .iter()
            .zip(UNITS)
            .map(|(&model, units)| {
                let placement = autoreleasepool(|_| ml::placement(&pack.join(model), units))
                    .with_context(|| format!("the compute plan for {model}"))?;
                Ok((model, placement))
            })
            .collect()
    }
}

/// A chunk's KV cache, layer by layer, and Mimi's state, each the array
/// the last prediction gave. The cache is two sets of arrays of callbox's
/// own, each step reading one and writing the other, since the CPU's
/// kernels read past the end of an input, which Core ML's own outputs
/// leave no room for (see `common::coreml`'s `SLACK`).
struct CoreMlSession<'a> {
    ml: &'a CoreMl,
    _turn: MutexGuard<'a, ()>,
    caches: Vec<[Retained<MLMultiArray>; 3]>,
    spare: Vec<[Retained<MLMultiArray>; 3]>,
    mimi: Vec<Retained<MLMultiArray>>,
}

impl Backend for CoreMl {
    fn embed(&self, ids: &[u32]) -> Result<Vec<f32>> {
        lookup(&self.table, ids)
    }

    fn bos(&self) -> &[f32] {
        &self.bos
    }

    fn session(&self, voice: &Snapshot, text: &[f32]) -> Result<Box<dyn Session + '_>> {
        let turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        autoreleasepool(|_| {
            let (caches, spare) = self.prefilled(voice, text)?;
            let mimi = self
                .mimi_start
                .iter()
                .map(|(shape, values)| ml::array_f32(shape, values))
                .collect::<Result<Vec<_>>>()?;
            Ok(Box::new(CoreMlSession {
                ml: self,
                _turn: turn,
                caches,
                spare,
                mimi,
            }) as Box<dyn Session + '_>)
        })
    }

    fn layers(&self) -> usize {
        self.names.layers.len()
    }

    /// `cond_prefill` on zeroed caches, and the first rows of each
    /// layer's K and V it gives: at most `PREFILL`, as it is one call.
    fn prefill(&self, conditioning: &[f32]) -> Result<Snapshot> {
        ensure!(
            conditioning.len().is_multiple_of(DIM),
            "a conditioning of {} values, not rows of {DIM}",
            conditioning.len()
        );
        let positions = conditioning.len() / DIM;
        let empty = Snapshot {
            layers: vec![(Vec::new(), Vec::new()); self.layers()],
            positions: 0,
        };
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        autoreleasepool(|_| {
            let (caches, _) = self.prefilled(&empty, conditioning)?;
            let rows = positions * DIM;
            let first = |array: &MLMultiArray| -> Result<Vec<f32>> {
                let (mut values, _) = ml::read_f32(array)?;
                values.truncate(rows);
                Ok(values)
            };
            let layers = caches
                .iter()
                .map(|[k, v, _]| Ok((first(k)?, first(v)?)))
                .collect::<Result<_>>()?;
            Ok(Snapshot { layers, positions })
        })
    }
}

/// Each layer's K, V and position arrays.
type Caches = Vec<[Retained<MLMultiArray>; 3]>;

impl CoreMl {
    /// Each layer's cache once it holds `voice`, then `text`, rows of
    /// `DIM`, which `cond_prefill` puts there in one call; and a spare set
    /// for the step after to write into. Inside an autorelease pool, with
    /// the turn held.
    fn prefilled(&self, voice: &Snapshot, text: &[f32]) -> Result<(Caches, Caches)> {
        let names = &self.names;
        let tokens = text.len() / DIM;
        ensure!(
            voice.layers.len() == names.layers.len(),
            "a voice of {} layers for a model of {}",
            voice.layers.len(),
            names.layers.len()
        );
        ensure!(
            tokens <= PREFILL && voice.positions + tokens <= KV_LEN,
            "{tokens} tokens after {} positions overflow the cache",
            voice.positions
        );
        let mut caches = Vec::with_capacity(voice.layers.len());
        let mut spare = Vec::with_capacity(voice.layers.len());
        let mut rows = vec![0.0f32; KV_LEN * DIM];
        for (k, v) in &voice.layers {
            rows.fill(0.0);
            spare.push([
                ml::array_f32(&CACHE, &rows)?,
                ml::array_f32(&CACHE, &rows)?,
                ml::array_f32(&[1], &[0.0])?,
            ]);
            rows[..k.len()].copy_from_slice(k);
            let k = ml::array_f32(&CACHE, &rows)?;
            rows[..v.len()].copy_from_slice(v);
            let v = ml::array_f32(&CACHE, &rows)?;
            caches.push([k, v, ml::array_f32(&[1], &[voice.positions as f32])?]);
        }
        if tokens > 0 {
            let mut padded = vec![0.0f32; PREFILL * DIM];
            padded[..text.len()].copy_from_slice(text);
            let conditioning = ml::array_f32(&[1, PREFILL, DIM], &padded)?;
            let valid = ml::array_f32(&[1], &[tokens as f32])?;
            let mut inputs: Vec<(&NSString, &MLMultiArray)> = vec![
                (&names.conditioning, &conditioning),
                (&names.valid_len, &valid),
            ];
            inputs.extend(inputs_of(names, &caches));
            let into: Vec<_> = outputs_into(names, &spare).collect();
            ml::predict_into(&self.prefill, &inputs, &into).context("Pocket's prefill")?;
            std::mem::swap(&mut caches, &mut spare);
        }
        Ok((caches, spare))
    }
}

/// An output's values, in single precision whatever it is in.
fn floats_of(out: &ml::Output, name: &NSString) -> Result<Vec<f32>> {
    let array = ml::output(out, name)?;
    Ok(ml::read_f32(&array)?.0)
}

/// The cache inputs of each layer.
fn inputs_of<'a>(
    names: &'a Names,
    caches: &'a [[Retained<MLMultiArray>; 3]],
) -> impl Iterator<Item = (&'a NSString, &'a MLMultiArray)> {
    names
        .layers
        .iter()
        .zip(caches)
        .flat_map(|(n, c)| [(&*n[0], &*c[0]), (&*n[1], &*c[1]), (&*n[2], &*c[2])])
}

/// Where each layer's cache is written, to be its input next.
fn outputs_into<'a>(
    names: &'a Names,
    caches: &'a [[Retained<MLMultiArray>; 3]],
) -> impl Iterator<Item = (&'a NSString, &'a MLMultiArray)> {
    names
        .layers
        .iter()
        .zip(caches)
        .flat_map(|(n, c)| [(&*n[3], &*c[0]), (&*n[4], &*c[1]), (&*n[5], &*c[2])])
}

impl Session for CoreMlSession<'_> {
    fn step(&mut self, latent: &[f32]) -> Result<(Vec<f32>, f32)> {
        let names = &self.ml.names;
        autoreleasepool(|_| {
            let sequence = ml::array_f32(&[1, 1, LATENT], latent)?;
            let mut inputs: Vec<(&NSString, &MLMultiArray)> = vec![(&names.sequence, &sequence)];
            inputs.extend(inputs_of(names, &self.caches));
            let into: Vec<_> = outputs_into(names, &self.spare).collect();
            let out = ml::predict_into(&self.ml.step, &inputs, &into).context("Pocket's FlowLM")?;
            let transformer_out = floats_of(&out, &names.transformer_out)?;
            let eos = floats_of(&out, &names.is_eos)?;
            std::mem::swap(&mut self.caches, &mut self.spare);
            Ok((transformer_out, eos[0]))
        })
    }

    fn flow(&mut self, transformer_out: &[f32], noise: &[f32]) -> Result<Vec<f32>> {
        let names = &self.ml.names;
        autoreleasepool(|_| {
            let transformer_out = ml::array_f32(&[1, DIM], transformer_out)?;
            let latent = ml::array_f32(&[1, LATENT], noise)?;
            let out = ml::predict(
                &self.ml.flow,
                &[
                    (&names.transformer_out, &transformer_out),
                    (&names.latent_init, &latent),
                ],
            )
            .context("Pocket's flow")?;
            floats_of(&out, &names.latent_final)
        })
    }

    fn decode(&mut self, latent: &[f32]) -> Result<Vec<f32>> {
        let names = &self.ml.names;
        autoreleasepool(|_| {
            let latent = ml::array_f32(&[1, LATENT], latent)?;
            let mut inputs: Vec<(&NSString, &MLMultiArray)> = vec![(&names.latent, &latent)];
            inputs.extend(
                names
                    .mimi
                    .iter()
                    .zip(&self.mimi)
                    .map(|((n, _), a)| (&**n, &**a)),
            );
            let out = ml::predict(&self.ml.mimi, &inputs).context("Pocket's Mimi")?;
            let audio = floats_of(&out, &names.audio)?;
            ensure!(
                audio.len() == FRAME,
                "Mimi gave {} samples, not {FRAME}",
                audio.len()
            );
            // Copied into buffers of callbox's own, with the slack the CPU's
            // kernels read past an input's end into. An empty state stays.
            for ((_, output), (state, (shape, _))) in names
                .mimi
                .iter()
                .zip(self.mimi.iter_mut().zip(&self.ml.mimi_start))
            {
                if !shape.contains(&0) {
                    let next = ml::output(&out, output)?;
                    *state = ml::refloat(&next)?;
                }
            }
            Ok(audio)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::Language;
    use crate::tts::pocket::clips::{
        CONVERTED, DUTCH, ENGLISH, FRENCH, level, linked, middle, out, peak, pinned, whole, write,
    };
    use crate::tts::pocket::{Pocket, SAMPLE_RATE};

    const GERMAN: &str = "Ich habe den Fehler gefunden, und die Tests laufen wieder durch.";

    fn feature(name: &str, shape: &[usize]) -> Feature {
        Feature {
            name: name.into(),
            shape: shape.to_vec(),
            kind: MLMultiArrayDataType::Float32,
        }
    }

    /// Mimi's schema, as `v2.1/english/mimi_decoder.mlmodelc/metadata.json`
    /// has it, every pack the same.
    fn mimi_schema() -> (Vec<Feature>, Vec<Feature>) {
        let inputs = [
            ("latent", &[1, 32][..]),
            ("upsample_partial", &[1, 512, 16]),
            ("attn0_cache", &[2, 1, 256, 8, 64]),
            ("attn0_offset", &[1]),
            ("attn1_cache", &[2, 1, 256, 8, 64]),
            ("attn1_offset", &[1]),
            ("conv0_prev", &[1, 512, 6]),
            ("conv0_first", &[1]),
            ("convtr0_partial", &[1, 256, 6]),
            ("res0_conv0_prev", &[1, 256, 2]),
            ("res0_conv0_first", &[1]),
            ("res0_conv1_prev", &[1, 128, 0]),
            ("res0_conv1_first", &[1]),
            ("convtr1_partial", &[1, 128, 5]),
            ("res1_conv0_prev", &[1, 128, 2]),
            ("res1_conv0_first", &[1]),
            ("res1_conv1_prev", &[1, 64, 0]),
            ("res1_conv1_first", &[1]),
            ("convtr2_partial", &[1, 64, 4]),
            ("res2_conv0_prev", &[1, 64, 2]),
            ("res2_conv0_first", &[1]),
            ("res2_conv1_prev", &[1, 32, 0]),
            ("res2_conv1_first", &[1]),
            ("conv_final_prev", &[1, 64, 2]),
            ("conv_final_first", &[1]),
        ];
        let outputs = [
            ("var_724", &[1, 1, 1920][..]),
            ("var_77", &[1, 512, 16]),
            ("var_210", &[2, 1, 256, 8, 64]),
            ("var_741", &[1]),
            ("var_400", &[2, 1, 256, 8, 64]),
            ("var_744", &[1]),
            ("var_542", &[1, 512, 6]),
            ("conv0_first", &[1]),
            ("var_565", &[1, 256, 6]),
            ("var_585", &[1, 256, 2]),
            ("res0_conv0_first", &[1]),
            ("res0_conv1_prev", &[1, 128, 0]),
            ("res0_conv1_first", &[1]),
            ("var_621", &[1, 128, 5]),
            ("var_641", &[1, 128, 2]),
            ("res1_conv0_first", &[1]),
            ("res1_conv1_prev", &[1, 64, 0]),
            ("res1_conv1_first", &[1]),
            ("var_677", &[1, 64, 4]),
            ("var_697", &[1, 64, 2]),
            ("res2_conv0_first", &[1]),
            ("res2_conv1_prev", &[1, 32, 0]),
            ("res2_conv1_first", &[1]),
            ("var_725", &[1, 64, 2]),
            ("conv_final_first", &[1]),
        ];
        let mut inputs: Vec<Feature> = inputs.iter().map(|(n, s)| feature(n, s)).collect();
        let mut outputs: Vec<Feature> = outputs.iter().map(|(n, s)| feature(n, s)).collect();
        // As Core ML lists them: by name.
        inputs.sort_by(|a, b| a.name.cmp(&b.name));
        outputs.sort_by(|a, b| a.name.cmp(&b.name));
        (inputs, outputs)
    }

    #[test]
    fn mimi_s_state_pairs_by_shape_and_var_number() {
        let (inputs, outputs) = mimi_schema();
        let (audio, pairs) = mimi_pairs(&inputs, &outputs).unwrap();
        assert_eq!(audio, "var_724");
        let pairs: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(i, o)| (i.name.as_str(), o.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("upsample_partial", "var_77"),
                ("attn0_cache", "var_210"),
                ("attn0_offset", "var_741"),
                ("attn1_cache", "var_400"),
                ("attn1_offset", "var_744"),
                ("conv0_prev", "var_542"),
                ("conv0_first", "conv0_first"),
                ("convtr0_partial", "var_565"),
                ("res0_conv0_prev", "var_585"),
                ("res0_conv0_first", "res0_conv0_first"),
                ("res0_conv1_prev", "res0_conv1_prev"),
                ("res0_conv1_first", "res0_conv1_first"),
                ("convtr1_partial", "var_621"),
                ("res1_conv0_prev", "var_641"),
                ("res1_conv0_first", "res1_conv0_first"),
                ("res1_conv1_prev", "res1_conv1_prev"),
                ("res1_conv1_first", "res1_conv1_first"),
                ("convtr2_partial", "var_677"),
                ("res2_conv0_prev", "var_697"),
                ("res2_conv0_first", "res2_conv0_first"),
                ("res2_conv1_prev", "res2_conv1_prev"),
                ("res2_conv1_first", "res2_conv1_first"),
                ("conv_final_prev", "var_725"),
                ("conv_final_first", "conv_final_first"),
            ]
        );
    }

    #[test]
    fn a_mimi_state_without_its_successor_is_refused() {
        let (inputs, mut outputs) = mimi_schema();
        outputs.retain(|o| o.name != "var_725");
        let e = mimi_pairs(&inputs, &outputs).unwrap_err();
        assert!(e.to_string().contains("conv_final_prev"), "{e}");
        let (mut inputs, outputs) = mimi_schema();
        inputs.push(feature("attn2_cache", &[2, 1, 256, 8, 64]));
        assert!(
            mimi_pairs(&inputs, &outputs).is_err(),
            "an input it does not know"
        );
    }

    #[test]
    fn mimi_starts_from_its_state_files_and_zero_where_one_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let bytes: Vec<u8> = [1.5f32, -2.0]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        std::fs::write(dir.path().join("conv0_prev.bin"), &bytes).unwrap();
        let inputs = [
            feature("conv0_prev", &[1, 2]),
            feature("attn0_offset", &[1]),
            feature("res0_conv1_prev", &[1, 128, 0]),
        ];
        let start = initial_state(dir.path(), inputs.iter()).unwrap();
        assert_eq!(
            start,
            [
                (vec![1, 2], vec![1.5, -2.0]),
                (vec![1], vec![0.0]),
                (vec![1, 128, 0], vec![]),
            ]
        );
        std::fs::write(dir.path().join("attn0_offset.bin"), &bytes).unwrap();
        let e = initial_state(dir.path(), inputs.iter()).unwrap_err();
        assert!(e.to_string().contains("attn0_offset"), "{e:#}");
    }

    #[test]
    fn the_embedding_table_gives_each_token_its_row_and_none_past_its_last() {
        let table: Vec<f32> = (0..3 * DIM).map(|i| (i / DIM) as f32).collect();
        let rows = lookup(&table, &[2, 0]).unwrap();
        assert_eq!(rows.len(), 2 * DIM);
        assert_eq!((rows[0], rows[DIM - 1], rows[DIM]), (2.0, 2.0, 0.0));
        let e = lookup(&table, &[1, 3]).unwrap_err();
        assert!(e.to_string().contains("token 3"), "{e}");
    }

    /// Pocket over a cache of links to the packs (`clips::linked`), never
    /// fetching.
    fn pocket() -> (tempfile::TempDir, Pocket) {
        let cache = linked();
        let pocket = Pocket::load(cache.path(), pinned(cache.path().to_path_buf())).unwrap();
        (cache, pocket)
    }

    #[test]
    #[ignore = "needs the Pocket packs"]
    fn english_2026_10_says_the_bakeoff_sentences() {
        let (cache, pocket) = pocket();
        assert_eq!(pocket.engine(), "Core ML");
        let english = crate::tts::pocket::packs::dir(cache.path(), Language::English).unwrap();
        assert!(english.ends_with("pocket-tts-coreml-lineofflight/v2.1/english_2026-10"));
        let dir = out("coreml");
        for (i, sentence) in ENGLISH.iter().enumerate() {
            let pcm = pocket
                .synthesize_text(sentence, Language::English, "charles")
                .unwrap();
            assert_eq!(pcm.rate, SAMPLE_RATE);
            let seconds = pcm.duration_secs();
            assert!(
                (0.5..15.0).contains(&seconds),
                "sentence {}: {seconds} s",
                i + 1
            );
            assert!((peak(&pcm.samples) - 0.95).abs() < 1e-3);
            write(
                &dir.join(format!("en10-charles-{}.wav", i + 1)),
                &pcm.samples,
            );
        }
    }

    /// A clone's conditioning, 251 rows at most, heard in one call of the
    /// prefill: as many layers as a catalogue callbox's, a position a row.
    #[test]
    #[ignore = "needs the Pocket packs"]
    fn prefill_matches_a_catalogue_voice_s_shape() {
        let cache = linked();
        let dir = crate::tts::pocket::packs::dir(cache.path(), Language::English).unwrap();
        let ml = CoreMl::load(&dir).unwrap();
        let charles = crate::tts::pocket::packs::voice_file(Language::English, "charles").unwrap();
        let bytes = std::fs::read(cache.path().join(charles.file.as_ref())).unwrap();
        let charles = crate::tts::pocket::safetensors::snapshot(&bytes).unwrap();
        let heard = ml.prefill(&vec![0.0; 251 * DIM]).unwrap();
        assert_eq!(heard.positions, 251);
        assert_eq!(heard.layers.len(), 6);
        assert_eq!(heard.layers.len(), charles.layers.len());
        for (k, v) in &heard.layers {
            assert_eq!((k.len(), v.len()), (251 * DIM, 251 * DIM));
            assert!(k.iter().chain(v).all(|x| x.is_finite()));
        }
        assert!(
            ml.prefill(&vec![0.0; (PREFILL + 1) * DIM]).is_err(),
            "past one call"
        );
    }

    #[test]
    #[ignore = "needs the Pocket packs"]
    fn german_loads_on_demand_and_speaks() {
        let (cache, pocket) = pocket();
        whole(cache.path(), Language::German);
        assert_eq!(pocket.loaded(), [Language::English]);
        let pcm = pocket
            .synthesize_text(GERMAN, Language::German, "juergen")
            .unwrap();
        assert!(
            (1.0..10.0).contains(&pcm.duration_secs()),
            "{} s",
            pcm.duration_secs()
        );
        assert_eq!(pocket.loaded(), [Language::English, Language::German]);
        write(&out("coreml").join("de-juergen-1.wav"), &pcm.samples);
    }

    /// The third sentence's "12 seconden" now and then comes out as
    /// babble a few seconds long, from Kyutai's PyTorch too.
    #[test]
    #[ignore = "needs the Pocket packs"]
    fn dutch_says_its_sentences() {
        let (cache, pocket) = pocket();
        whole(cache.path(), Language::Dutch);
        let dir = out("coreml");
        for (i, sentence) in DUTCH.iter().enumerate() {
            let pcm = pocket
                .synthesize_text(sentence, Language::Dutch, "daan")
                .unwrap();
            let seconds = pcm.duration_secs();
            assert!(
                (1.0..16.0).contains(&seconds),
                "sentence {}: {seconds} s",
                i + 1
            );
            assert!((peak(&pcm.samples) - 0.95).abs() < 1e-3);
            write(&dir.join(format!("nl-daan-{}.wav", i + 1)), &pcm.samples);
        }
        assert_eq!(pocket.loaded(), [Language::English, Language::Dutch]);
    }

    /// The 6-layer French, which the 24-layer pack before it made
    /// silence of the fifth sentence in.
    #[test]
    #[ignore = "needs the Pocket packs"]
    fn french_6_layer_says_its_sentences() {
        let (cache, pocket) = pocket();
        whole(cache.path(), Language::French);
        let french = crate::tts::pocket::packs::dir(cache.path(), Language::French).unwrap();
        assert!(french.ends_with("pocket-tts-coreml-lineofflight/v2.1/french"));
        let dir = out("coreml");
        for (i, sentence) in FRENCH.iter().enumerate() {
            let pcm = pocket
                .synthesize_text(sentence, Language::French, "estelle")
                .unwrap();
            let seconds = pcm.duration_secs();
            assert!(
                (1.0..12.0).contains(&seconds),
                "sentence {}: {seconds} s",
                i + 1
            );
            assert!((peak(&pcm.samples) - 0.95).abs() < 1e-3);
            write(&dir.join(format!("fr-estelle-{}.wav", i + 1)), &pcm.samples);
        }
        assert_eq!(pocket.loaded(), [Language::English, Language::French]);
    }

    /// `language`'s sentence of `CONVERTED`, from lineofflight's pack of
    /// Kyutai's 6-layer model, in the voice its reference speaks it in.
    fn says_the_bakeoff_sentence(language: Language) {
        let (cache, pocket) = pocket();
        whole(cache.path(), language);
        let dir = crate::tts::pocket::packs::dir(cache.path(), language).unwrap();
        let name = language.name().to_lowercase();
        assert!(
            dir.ends_with(format!("pocket-tts-coreml-lineofflight/v2.1/{name}")),
            "{dir:?}"
        );
        let &(_, voice, sentence) = CONVERTED.iter().find(|(l, ..)| *l == language).unwrap();
        let pcm = pocket.synthesize_text(sentence, language, voice).unwrap();
        let seconds = pcm.duration_secs();
        assert!((1.0..8.0).contains(&seconds), "{seconds} s");
        assert!((peak(&pcm.samples) - 0.95).abs() < 1e-3);
        assert_eq!(pocket.loaded(), [Language::English, language]);
        write(
            &out("coreml").join(format!("{}-{voice}-1.wav", language.code())),
            &pcm.samples,
        );
    }

    #[test]
    #[ignore = "needs the Pocket packs"]
    fn spanish_says_the_bakeoff_sentence() {
        says_the_bakeoff_sentence(Language::Spanish);
    }

    #[test]
    #[ignore = "needs the Pocket packs"]
    fn portuguese_says_the_bakeoff_sentence() {
        says_the_bakeoff_sentence(Language::Portuguese);
    }

    #[test]
    #[ignore = "needs the Pocket packs"]
    fn german_says_the_bakeoff_sentence() {
        says_the_bakeoff_sentence(Language::German);
    }

    #[test]
    #[ignore = "needs the Pocket packs"]
    fn italian_says_the_bakeoff_sentence() {
        says_the_bakeoff_sentence(Language::Italian);
    }

    /// The flow on the Neural Engine, the FlowLM on the CPU: on the Neural
    /// Engine the FlowLM puts words that were never written before a short
    /// text ("Come on. The tests pass."), where the CPU and the GPU do not.
    #[test]
    #[ignore = "needs the Pocket packs"]
    fn the_flow_runs_on_the_neural_engine_and_the_flowlm_on_the_cpu() {
        let cache = linked();
        let dir = crate::tts::pocket::packs::dir(cache.path(), Language::English).unwrap();
        let placements = CoreMl::placements(&dir).unwrap();
        for (model, p) in &placements {
            println!(
                "{model:<28} {:>5} operations: {:>5} on the Neural Engine ({:.1}%, {:.1}% of the estimated cost), {} on the GPU, {} on the CPU",
                p.operations(),
                p.neural_engine,
                100.0 * p.neural_engine_share(),
                100.0 * p.neural_engine_cost_share(),
                p.gpu,
                p.cpu
            );
        }
        let find = |model: &str| placements.iter().find(|(m, _)| *m == model).unwrap().1;
        let flow = find("flow_decoder_fused.mlmodelc");
        assert!(
            flow.neural_engine_share() > 0.9,
            "{:.2}",
            flow.neural_engine_share()
        );
        let flowlm = find("flowlm_step_ane.mlmodelc");
        assert_eq!(flowlm.cpu, flowlm.operations(), "{flowlm:?}");
    }

    fn read(path: &std::path::Path) -> Vec<f32> {
        let mut wav = hound::WavReader::open(path).unwrap();
        match wav.spec().sample_format {
            hound::SampleFormat::Float => wav.samples::<f32>().map(Result::unwrap).collect(),
            hound::SampleFormat::Int => wav
                .samples::<i16>()
                .map(|s| s.unwrap() as f32 / i16::MAX as f32)
                .collect(),
        }
    }

    /// Kyutai's PyTorch (`scripts/pocket-reference.sh`) on the 5 English
    /// sentences in charles, the Dutch and French ones in daan and estelle
    /// (but Dutch's third, whose number PyTorch too now and then makes
    /// babble of), and `CONVERTED`, beside ours, as the model makes them,
    /// before say brings them to its peak: the middle level and length of
    /// 5 of ours against the middle of PyTorch's from seeds 0 to 4, since
    /// one draw of the noise can be 3 dB off on its own.
    #[test]
    #[ignore = "needs the Pocket packs and scripts/pocket-reference.sh's clips in target/pocket-parakeet/reference"]
    fn the_reference_audio_matches_by_level() {
        let (cache, pocket) = pocket();
        let reference = out("reference");
        let speak = |language, voice, plan, sentences: &'static [&'static str]| {
            sentences
                .iter()
                .enumerate()
                .map(move |(i, &s)| (language, voice, s, format!("{plan}-{voice}-{}", i + 1)))
        };
        let clips = speak(Language::English, "charles", "en10", &ENGLISH)
            .chain(speak(Language::Dutch, "daan", "nl", &DUTCH).filter(|c| c.3 != "nl-daan-3"))
            .chain(speak(Language::French, "estelle", "fr", &FRENCH))
            .chain(CONVERTED.iter().map(|&(language, voice, sentence)| {
                (
                    language,
                    voice,
                    sentence,
                    format!("{}-{voice}-1", language.code()),
                )
            }));
        for (language, voice, sentence, clip) in clips {
            whole(cache.path(), language);
            let ours: Vec<Vec<f32>> = (0..5)
                .map(|_| {
                    pocket
                        .synthesize_raw(sentence, language, voice)
                        .unwrap()
                        .samples
                })
                .collect();
            let theirs: Vec<Vec<f32>> = std::iter::once(reference.join(format!("{clip}.wav")))
                .chain((1..5).map(|seed| reference.join(format!("seeds/{clip}-s{seed}.wav"))))
                .map(|path| read(&path))
                .collect();
            let a = middle(ours.iter().map(|s| level(s)).collect());
            let m = middle(ours.iter().map(|s| s.len() as f32).collect());
            let b = middle(theirs.iter().map(|s| level(s)).collect());
            let n = middle(theirs.iter().map(|s| s.len() as f32).collect());
            println!(
                "{clip}: {:.2} s against {:.2} s, {a:.1} dB against {b:.1} dB",
                m / 24_000.0,
                n / 24_000.0
            );
            assert!((a - b).abs() <= 3.0, "{clip}: {a:.1} dB against {b:.1} dB");
            assert!(
                (m / n - 1.0).abs() <= 0.25,
                "{clip}: {m} samples against {n}"
            );
        }
    }
}
