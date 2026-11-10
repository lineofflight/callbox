//! Pocket through ONNX Runtime, everywhere but the Mac: lineofflight's
//! export of each pack (`lineofflight/pocket-tts-onnx`), by lomotron's
//! exporter in KevinAHM's layout, run as KevinAHM's wrapper,
//! `pocket_tts_onnx.py`, runs it. `text_conditioner` looks up each
//! token's embedding; `flow_lm_main`, the transformer, takes the voice's
//! state and the text into its cache with an empty sequence, then steps a
//! latent at a time, a NaN latent standing for its own BOS, as in Kyutai's
//! model; `flow_lm_flow` gives the flow's direction at a latent, and one
//! Euler step from the noise is the next latent; `mimi_decoder` turns a
//! latent into 80 ms of audio. The transformer's and Mimi's state go in
//! and come back out every call, each tensor as the bundle's `bundle.json`
//! names, shapes and fills it.

#![cfg(not(target_os = "macos"))]

use super::packs::{GRAPHS, MANIFEST};
use super::{Backend, DIM, FRAME, LATENT, Session, Snapshot, lock};
use anyhow::{Context, Result, anyhow, bail, ensure};
use ort::environment::Environment;
use ort::session::builder::AutoDevicePolicy;
use ort::session::{Session as Graph, SessionInputValue, SessionOutputs};
use ort::value::{DynValue, Outlet, Tensor};
use serde::Deserialize;
use std::borrow::Cow;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

/// The threads each graph runs on, at most: more only contend over the
/// loop's small matrices, as the export's README measures.
const THREADS: usize = 4;

/// The latent the first step reads: NaN, which the FlowLM takes for its
/// BOS, as Kyutai's model does.
const BOS: [f32; LATENT] = [f32::NAN; LATENT];

/// What say gives a graph and reads from it besides its state, by name.
struct Io {
    inputs: &'static [&'static str],
    outputs: &'static [&'static str],
}

const CONDITIONER: Io = Io {
    inputs: &["token_ids"],
    outputs: &["embeddings"],
};
const FLOWLM: Io = Io {
    inputs: &["sequence", "text_embeddings"],
    outputs: &["conditioning", "eos_logit"],
};
const FLOW: Io = Io {
    inputs: &["c", "s", "t", "x"],
    outputs: &["flow_dir"],
};
const MIMI: Io = Io {
    inputs: &["latent"],
    outputs: &["audio_frame"],
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Dtype {
    Float32,
    Int64,
    Bool,
}

/// What a state tensor starts as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Fill {
    Nan,
    Zeros,
    Ones,
    /// Zeros, of a shape with no elements.
    Empty,
}

/// One tensor of a graph's state: the input it is given as and the output
/// it comes back as, the module and key of Kyutai's model it is, and its
/// type, shape and first values.
#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Entry {
    input_name: String,
    output_name: String,
    module: String,
    key: String,
    dtype: Dtype,
    shape: Vec<usize>,
    fill: Fill,
}

/// The state of the FlowLM and of Mimi, as `bundle.json` lays it out.
#[derive(Debug, Deserialize)]
struct Manifest {
    #[serde(rename = "flow_lm_state_manifest")]
    flowlm: Vec<Entry>,
    #[serde(rename = "mimi_state_manifest")]
    mimi: Vec<Entry>,
}

impl Manifest {
    /// The manifest of the bundle in `bundle`.
    fn read(bundle: &Path) -> Result<Manifest> {
        let path = bundle.join(MANIFEST);
        let json = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        serde_json::from_slice(&json).with_context(|| format!("read {}", path.display()))
    }
}

/// A state tensor's values, in its type.
#[derive(Debug, Clone, PartialEq)]
enum Values {
    F32(Vec<f32>),
    I64(Vec<i64>),
    Bool(Vec<bool>),
}

/// What `entry` starts as.
fn filled(entry: &Entry) -> Values {
    let n = entry.shape.iter().product();
    let one = entry.fill == Fill::Ones;
    match entry.dtype {
        Dtype::Float32 => Values::F32(vec![
            match entry.fill {
                Fill::Nan => f32::NAN,
                Fill::Ones => 1.0,
                Fill::Zeros | Fill::Empty => 0.0,
            };
            n
        ]),
        Dtype::Int64 => Values::I64(vec![i64::from(one); n]),
        Dtype::Bool => Values::Bool(vec![one; n]),
    }
}

/// The layer of the transformer whose attention `module` is.
fn layer(module: &str) -> Option<usize> {
    module
        .strip_prefix("transformer.layers.")?
        .strip_suffix(".self_attn")?
        .parse()
        .ok()
}

/// The transformer's layers, by the caches the FlowLM's state holds.
fn layers(flowlm: &[Entry]) -> usize {
    flowlm
        .iter()
        .filter(|e| e.key == "cache" && layer(&e.module).is_some())
        .count()
}

/// The FlowLM's state once it has heard `voice`, as the export's wrapper
/// reads a voice's state into it: each layer's K and V in the first of
/// its cache's positions, the rest as the manifest fills them, and its
/// step after them.
fn voiced(flowlm: &[Entry], voice: &Snapshot) -> Result<Vec<Values>> {
    let layers = layers(flowlm);
    ensure!(
        voice.layers.len() == layers,
        "a voice of {} layers for a model of {layers}",
        voice.layers.len()
    );
    flowlm
        .iter()
        .map(|entry| {
            let mut values = filled(entry);
            let Some(i) = layer(&entry.module) else {
                return Ok(values);
            };
            let (k, v) = voice
                .layers
                .get(i)
                .with_context(|| format!("a voice without layer {i}"))?;
            match (entry.key.as_str(), &mut values) {
                ("cache", Values::F32(cache)) => {
                    let [2, 1, positions, 16, 64] = entry.shape[..] else {
                        bail!("layer {i}'s cache is {:?}", entry.shape);
                    };
                    ensure!(
                        voice.positions <= positions,
                        "a voice of {} positions for a cache of {positions}",
                        voice.positions
                    );
                    cache[..k.len()].copy_from_slice(k);
                    cache[positions * DIM..positions * DIM + v.len()].copy_from_slice(v);
                }
                ("step", Values::I64(step)) => step.fill(voice.positions as i64),
                _ => {}
            }
            Ok(values)
        })
        .collect()
}

/// A tensor of `shape` holding `values`.
fn tensor(shape: &[usize], values: Values) -> Result<DynValue> {
    let shape = shape.to_vec();
    Ok(match values {
        Values::F32(v) => Tensor::from_array((shape, v))?.into_dyn(),
        Values::I64(v) => Tensor::from_array((shape, v))?.into_dyn(),
        Values::Bool(v) => Tensor::from_array((shape, v))?.into_dyn(),
    })
}

/// Fails unless the graph `file`, of `inputs` and `outputs`, takes exactly
/// what `io` and `states` give it and gives what they read.
fn check(
    file: &str,
    io: &Io,
    states: &[Entry],
    inputs: &[String],
    outputs: &[String],
) -> Result<()> {
    let given: Vec<&str> = io
        .inputs
        .iter()
        .copied()
        .chain(states.iter().map(|e| e.input_name.as_str()))
        .collect();
    let read = io
        .outputs
        .iter()
        .copied()
        .chain(states.iter().map(|e| e.output_name.as_str()));
    let lacks = |found: &[String], name: &str| !found.iter().any(|f| f == name);
    let missing: Vec<&str> = given
        .iter()
        .copied()
        .filter(|g| lacks(inputs, g))
        .chain(read.filter(|r| lacks(outputs, r)))
        .collect();
    let unknown: Vec<&String> = inputs
        .iter()
        .filter(|i| !given.contains(&i.as_str()))
        .collect();
    ensure!(
        missing.is_empty() && unknown.is_empty(),
        "{file} lacks {missing:?} and takes {unknown:?}, which speech does not give"
    );
    Ok(())
}

/// The graph at `path`, in `environment`, on the CPU and at most `THREADS`
/// threads, refused unless it takes and gives what `io` and `states` name.
/// Left to choose, ONNX Runtime puts what it can of a graph on whatever
/// accelerator it finds: on a Mac, Core ML.
fn open(environment: &Environment, path: &Path, io: &Io, states: &[Entry]) -> Result<Graph> {
    let threads = std::thread::available_parallelism().map_or(THREADS, |n| n.get().min(THREADS));
    // The builder's error embeds non-Send ONNX Runtime pointers, so it is
    // rendered to a message rather than crossing `?`.
    let graph = Graph::builder(environment)?
        .with_auto_device(AutoDevicePolicy::PreferCPU)
        .map_err(|e| anyhow!("choose the CPU: {e}"))?
        .with_intra_threads(threads)
        .map_err(|e| anyhow!("configure threads: {e}"))?
        .with_inter_threads(1)
        .map_err(|e| anyhow!("configure threads: {e}"))?
        .commit_from_file(path)
        .with_context(|| format!("loading {}", path.display()))?;
    let names = |outlets: &[Outlet]| -> Vec<String> {
        outlets.iter().map(|o| o.name().to_string()).collect()
    };
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    check(
        &file,
        io,
        states,
        &names(graph.inputs()),
        &names(graph.outputs()),
    )?;
    Ok(graph)
}

/// The graphs a session runs a frame through.
struct Graphs {
    flowlm: Graph,
    flow: Graph,
    mimi: Graph,
}

pub struct Onnx {
    /// Apart from the others, as the text is embedded before its session.
    conditioner: Mutex<Graph>,
    /// Held by each session, so one runs at a time.
    graphs: Mutex<Graphs>,
    manifest: Manifest,
    layers: usize,
}

impl Onnx {
    /// Loads the bundle in `bundle`, a language's directory in the cache,
    /// in `environment`.
    pub fn load(bundle: &Path, environment: &Environment) -> Result<Onnx> {
        let started = Instant::now();
        let manifest = Manifest::read(bundle)?;
        let layers = layers(&manifest.flowlm);
        ensure!(layers > 0, "{MANIFEST} gives the FlowLM no cache");
        let [conditioner, flowlm, flow, mimi] = GRAPHS.map(|file| bundle.join(file));
        let onnx = Onnx {
            conditioner: Mutex::new(open(environment, &conditioner, &CONDITIONER, &[])?),
            graphs: Mutex::new(Graphs {
                flowlm: open(environment, &flowlm, &FLOWLM, &manifest.flowlm)?,
                flow: open(environment, &flow, &FLOW, &[])?,
                mimi: open(environment, &mimi, &MIMI, &manifest.mimi)?,
            }),
            manifest,
            layers,
        };
        tracing::info!(
            "Pocket's ONNX graphs loaded from {} in {:.2} s",
            bundle.display(),
            started.elapsed().as_secs_f32()
        );
        Ok(onnx)
    }
}

impl Backend for Onnx {
    fn embed(&self, ids: &[u32]) -> Result<Vec<f32>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let tokens: Vec<i64> = ids.iter().map(|&id| i64::from(id)).collect();
        let tokens = Tensor::from_array(([1, ids.len()], tokens))?;
        let mut conditioner = lock(&self.conditioner);
        let out = conditioner
            .run(ort::inputs!["token_ids" => tokens])
            .context("Pocket's text conditioner")?;
        let (_, embeddings) = out["embeddings"].try_extract_tensor::<f32>()?;
        ensure!(
            embeddings.len() == ids.len() * DIM,
            "the text conditioner gave {} values for {} tokens",
            embeddings.len(),
            ids.len()
        );
        Ok(embeddings.to_vec())
    }

    fn bos(&self) -> &[f32] {
        &BOS
    }

    fn session(&self, voice: &Snapshot, text: &[f32]) -> Result<Box<dyn Session + '_>> {
        let graphs = lock(&self.graphs);
        let manifest = &self.manifest;
        let flowlm = voiced(&manifest.flowlm, voice)?
            .into_iter()
            .zip(&manifest.flowlm)
            .map(|(values, entry)| tensor(&entry.shape, values))
            .collect::<Result<_>>()?;
        let mimi = manifest
            .mimi
            .iter()
            .map(|entry| tensor(&entry.shape, filled(entry)))
            .collect::<Result<_>>()?;
        let mut session = OnnxSession {
            manifest,
            graphs,
            flowlm,
            mimi,
        };
        let tokens = text.len() / DIM;
        if tokens > 0 {
            let nothing = Tensor::from_array(([1, 0, LATENT], Vec::<f32>::new()))?;
            let text = Tensor::from_array(([1, tokens, DIM], text.to_vec()))?;
            session.flowlm(nothing, text).context("Pocket's prefill")?;
        }
        Ok(Box::new(session))
    }

    fn layers(&self) -> usize {
        self.layers
    }

    /// The FlowLM over an empty sequence and `conditioning` as the text,
    /// from the manifest's fresh state, as `session` takes a text in; and
    /// the first rows of each layer's cache it gives back.
    fn prefill(&self, conditioning: &[f32]) -> Result<Snapshot> {
        ensure!(
            conditioning.len().is_multiple_of(DIM),
            "a conditioning of {} values, not rows of {DIM}",
            conditioning.len()
        );
        let positions = conditioning.len() / DIM;
        let manifest = &self.manifest;
        let flowlm = manifest
            .flowlm
            .iter()
            .map(|entry| tensor(&entry.shape, filled(entry)))
            .collect::<Result<_>>()?;
        let mut session = OnnxSession {
            manifest,
            graphs: lock(&self.graphs),
            flowlm,
            mimi: Vec::new(),
        };
        if positions > 0 {
            let nothing = Tensor::from_array(([1, 0, LATENT], Vec::<f32>::new()))?;
            let text = Tensor::from_array(([1, positions, DIM], conditioning.to_vec()))?;
            session.flowlm(nothing, text).context("Pocket's prefill")?;
        }
        let mut layers = vec![None; self.layers];
        for (entry, value) in manifest.flowlm.iter().zip(&session.flowlm) {
            let Some(i) = layer(&entry.module).filter(|_| entry.key == "cache") else {
                continue;
            };
            let (shape, cache) = value.try_extract_tensor::<f32>()?;
            let shape: Vec<usize> = shape
                .iter()
                .map(|&d| usize::try_from(d))
                .collect::<Result<_, _>>()?;
            let slot = layers
                .get_mut(i)
                .with_context(|| format!("a cache for layer {i} of {}", self.layers))?;
            *slot = Some(rows(cache, &shape, positions).with_context(|| format!("layer {i}"))?);
        }
        let layers = layers
            .into_iter()
            .enumerate()
            .map(|(i, rows)| rows.with_context(|| format!("no cache for layer {i}")))
            .collect::<Result<_>>()?;
        Ok(Snapshot { layers, positions })
    }
}

/// The first `positions` rows of K and of V in `cache`, a layer's of
/// `shape`, `[2, 1, P, 16, 64]`: K's P rows, then V's.
fn rows(cache: &[f32], shape: &[usize], positions: usize) -> Result<(Vec<f32>, Vec<f32>)> {
    let [2, 1, p, 16, 64] = shape[..] else {
        bail!("a cache of {shape:?}");
    };
    ensure!(
        cache.len() == 2 * p * DIM && positions <= p,
        "{positions} positions of a cache of {p}"
    );
    let (k, v) = cache.split_at(p * DIM);
    Ok((k[..positions * DIM].to_vec(), v[..positions * DIM].to_vec()))
}

/// A chunk's state: the FlowLM's and Mimi's, each as the last call gave it.
struct OnnxSession<'a> {
    manifest: &'a Manifest,
    graphs: MutexGuard<'a, Graphs>,
    flowlm: Vec<DynValue>,
    mimi: Vec<DynValue>,
}

/// `states`' inputs, each of `values`.
fn given<'a>(
    states: &'a [Entry],
    values: &'a [DynValue],
) -> impl Iterator<Item = (Cow<'a, str>, SessionInputValue<'a>)> {
    states.iter().zip(values).map(|(e, v)| {
        (
            Cow::Borrowed(e.input_name.as_str()),
            SessionInputValue::from(v),
        )
    })
}

/// `states`' outputs, taken from `out` to be their inputs next.
fn carried(states: &[Entry], out: &mut SessionOutputs) -> Result<Vec<DynValue>> {
    states
        .iter()
        .map(|e| {
            out.remove(&e.output_name)
                .with_context(|| format!("no {}", e.output_name))
        })
        .collect()
}

impl OnnxSession<'_> {
    /// The FlowLM over `sequence` and `text`, its state carried on: its
    /// output, `DIM` wide, and the logit that it is done.
    fn flowlm(&mut self, sequence: Tensor<f32>, text: Tensor<f32>) -> Result<(Vec<f32>, f32)> {
        let mut inputs = vec![
            (Cow::from("sequence"), SessionInputValue::from(sequence)),
            (Cow::from("text_embeddings"), SessionInputValue::from(text)),
        ];
        inputs.extend(given(&self.manifest.flowlm, &self.flowlm));
        let mut out = self.graphs.flowlm.run(inputs)?;
        let conditioning = out["conditioning"].try_extract_tensor::<f32>()?.1.to_vec();
        let eos = *out["eos_logit"]
            .try_extract_tensor::<f32>()?
            .1
            .first()
            .context("no EOS logit")?;
        self.flowlm = carried(&self.manifest.flowlm, &mut out)?;
        Ok((conditioning, eos))
    }
}

impl Session for OnnxSession<'_> {
    fn step(&mut self, latent: &[f32]) -> Result<(Vec<f32>, f32)> {
        let sequence = Tensor::from_array(([1, 1, LATENT], latent.to_vec()))?;
        let nothing = Tensor::from_array(([1, 0, DIM], Vec::<f32>::new()))?;
        let (out, eos) = self.flowlm(sequence, nothing).context("Pocket's FlowLM")?;
        ensure!(
            out.len() == DIM,
            "the FlowLM gave {} values, not {DIM}",
            out.len()
        );
        Ok((out, eos))
    }

    fn flow(&mut self, transformer_out: &[f32], noise: &[f32]) -> Result<Vec<f32>> {
        let row = |values: &[f32]| Tensor::from_array(([1, values.len()], values.to_vec()));
        let out = self
            .graphs
            .flow
            .run(ort::inputs![
                "c" => row(transformer_out)?,
                "s" => row(&[0.0])?,
                "t" => row(&[1.0])?,
                "x" => row(noise)?,
            ])
            .context("Pocket's flow")?;
        let (_, direction) = out["flow_dir"].try_extract_tensor::<f32>()?;
        ensure!(
            direction.len() == LATENT,
            "the flow gave {} values, not {LATENT}",
            direction.len()
        );
        // One Euler step, the export's default: from the noise at 0 along
        // the direction there to the latent at 1.
        Ok(noise.iter().zip(direction).map(|(x, v)| x + v).collect())
    }

    fn decode(&mut self, latent: &[f32]) -> Result<Vec<f32>> {
        let latent = Tensor::from_array(([1, 1, LATENT], latent.to_vec()))?;
        let mut inputs = vec![(Cow::from("latent"), SessionInputValue::from(latent))];
        inputs.extend(given(&self.manifest.mimi, &self.mimi));
        let mut out = self.graphs.mimi.run(inputs).context("Pocket's Mimi")?;
        let audio = out["audio_frame"].try_extract_tensor::<f32>()?.1.to_vec();
        ensure!(
            audio.len() == FRAME,
            "Mimi gave {} samples, not {FRAME}",
            audio.len()
        );
        self.mimi = carried(&self.manifest.mimi, &mut out)?;
        Ok(audio)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::Language;
    use crate::tts::pocket::clips::{
        DUTCH, ENGLISH, FRENCH, linked, out, peak, pinned, whole, write,
    };
    use crate::tts::pocket::packs::Format;
    use crate::tts::pocket::{Backend, DIM, Pocket, SAMPLE_RATE, safetensors};

    /// A manifest entry of `module`'s `key`.
    fn entry(module: &str, key: &str, dtype: Dtype, shape: &[usize], fill: Fill) -> Entry {
        Entry {
            input_name: format!("{module}/{key}"),
            output_name: format!("out {module}/{key}"),
            module: module.into(),
            key: key.into(),
            dtype,
            shape: shape.to_vec(),
            fill,
        }
    }

    /// The FlowLM's state as the export lays it out, for `layers` layers of
    /// a cache of `positions`.
    fn flowlm(layers: usize, positions: usize) -> Vec<Entry> {
        (0..layers)
            .flat_map(|i| {
                let module = format!("transformer.layers.{i}.self_attn");
                [
                    entry(
                        &module,
                        "cache",
                        Dtype::Float32,
                        &[2, 1, positions, 16, 64],
                        Fill::Nan,
                    ),
                    entry(&module, "current_end", Dtype::Float32, &[0], Fill::Empty),
                    entry(&module, "step", Dtype::Int64, &[1], Fill::Zeros),
                ]
            })
            .collect()
    }

    #[test]
    fn a_bundle_s_manifests_are_read_from_its_json() {
        let dir = tempfile::tempdir().unwrap();
        let json = r#"{
            "schema_version": 2,
            "sample_rate": 24000,
            "flow_lm_state_manifest": [
                {"dtype": "float32", "fill": "nan", "index": 0, "input_name": "state_0",
                 "key": "cache", "module": "transformer.layers.0.self_attn",
                 "output_name": "out_state_0", "path": "transformer.layers.0.self_attn/cache",
                 "shape": [2, 1, 1000, 16, 64]},
                {"dtype": "int64", "fill": "zeros", "index": 1, "input_name": "state_1",
                 "key": "step", "module": "transformer.layers.0.self_attn",
                 "output_name": "out_state_1", "path": "transformer.layers.0.self_attn/step",
                 "shape": [1]}
            ],
            "mimi_state_manifest": [
                {"dtype": "bool", "fill": "ones", "index": 0, "input_name": "state_0",
                 "key": "first", "module": "decoder.model.0", "output_name": "out_state_0",
                 "path": "decoder.model.0/first", "shape": [1]},
                {"dtype": "float32", "fill": "empty", "index": 1, "input_name": "state_1",
                 "key": "previous", "module": "decoder.model.3.block.3",
                 "output_name": "out_state_1", "path": "decoder.model.3.block.3/previous",
                 "shape": [1, 128, 0]}
            ]
        }"#;
        std::fs::write(dir.path().join("bundle.json"), json).unwrap();
        let manifest = Manifest::read(dir.path()).unwrap();
        assert_eq!(
            manifest.flowlm,
            [
                Entry {
                    input_name: "state_0".into(),
                    output_name: "out_state_0".into(),
                    module: "transformer.layers.0.self_attn".into(),
                    key: "cache".into(),
                    dtype: Dtype::Float32,
                    shape: vec![2, 1, 1000, 16, 64],
                    fill: Fill::Nan,
                },
                Entry {
                    input_name: "state_1".into(),
                    output_name: "out_state_1".into(),
                    module: "transformer.layers.0.self_attn".into(),
                    key: "step".into(),
                    dtype: Dtype::Int64,
                    shape: vec![1],
                    fill: Fill::Zeros,
                },
            ]
        );
        assert_eq!(
            manifest
                .mimi
                .iter()
                .map(|e| (e.dtype, e.fill))
                .collect::<Vec<_>>(),
            [(Dtype::Bool, Fill::Ones), (Dtype::Float32, Fill::Empty)]
        );
        std::fs::write(
            dir.path().join("bundle.json"),
            json.replace(r#""dtype": "bool""#, r#""dtype": "float16""#),
        )
        .unwrap();
        let e = Manifest::read(dir.path()).unwrap_err();
        assert!(format!("{e:#}").contains("float16"), "{e:#}");
    }

    #[test]
    fn each_state_starts_as_its_manifest_fills_it() {
        let state = |dtype, fill, shape: &[usize]| filled(&entry("m", "k", dtype, shape, fill));
        let Values::F32(nan) = state(Dtype::Float32, Fill::Nan, &[2, 3]) else {
            panic!("not single precision");
        };
        assert!(nan.len() == 6 && nan.iter().all(|x| x.is_nan()), "{nan:?}");
        assert_eq!(
            state(Dtype::Float32, Fill::Empty, &[1, 128, 0]),
            Values::F32(vec![])
        );
        assert_eq!(
            state(Dtype::Float32, Fill::Zeros, &[1, 2]),
            Values::F32(vec![0.0; 2])
        );
        assert_eq!(state(Dtype::Int64, Fill::Zeros, &[1]), Values::I64(vec![0]));
        assert_eq!(
            state(Dtype::Bool, Fill::Ones, &[1]),
            Values::Bool(vec![true])
        );
        assert_eq!(
            state(Dtype::Bool, Fill::Zeros, &[2]),
            Values::Bool(vec![false; 2])
        );
    }

    #[test]
    fn a_voice_fills_the_first_positions_of_each_layer_s_cache_and_sets_its_step() {
        let manifest = flowlm(2, 4);
        // K rows of 1000 * layer + position, V rows the negative.
        let voice = safetensors::snapshot(&safetensors::fake::voice(2, 3)).unwrap();
        let state = voiced(&manifest, &voice).unwrap();
        assert_eq!(state.len(), 6);
        let Values::F32(cache) = &state[3] else {
            panic!("layer 1's cache is not single precision");
        };
        assert_eq!(cache.len(), 2 * 4 * DIM);
        for p in 0..3 {
            assert_eq!(cache[p * DIM], 1000.0 + p as f32, "K at {p}");
            assert_eq!(cache[(p + 1) * DIM - 1], 1000.0 + p as f32, "K at {p}");
            assert_eq!(cache[(4 + p) * DIM], -(1000.0 + p as f32), "V at {p}");
        }
        assert!(
            cache[3 * DIM..4 * DIM].iter().all(|x| x.is_nan()),
            "K past it"
        );
        assert!(cache[7 * DIM..].iter().all(|x| x.is_nan()), "V past it");
        assert_eq!(state[4], Values::F32(vec![]), "current_end as it was");
        assert_eq!(state[5], Values::I64(vec![3]), "the step after the voice");
        let long = safetensors::snapshot(&safetensors::fake::voice(2, 5)).unwrap();
        assert!(voiced(&manifest, &long).is_err(), "longer than the cache");
        let one = safetensors::snapshot(&safetensors::fake::voice(1, 3)).unwrap();
        assert!(voiced(&manifest, &one).is_err(), "a layer short");
    }

    #[test]
    fn a_graph_without_the_state_its_manifest_names_is_refused() {
        let manifest = flowlm(1, 4);
        let names = |n: &[&str]| -> Vec<String> { n.iter().map(|s| s.to_string()).collect() };
        let mut inputs = names(FLOWLM.inputs);
        inputs.extend(manifest.iter().map(|e| e.input_name.clone()));
        let mut outputs = names(FLOWLM.outputs);
        outputs.extend(manifest.iter().map(|e| e.output_name.clone()));
        check("main.onnx", &FLOWLM, &manifest, &inputs, &outputs).unwrap();
        let e = check("main.onnx", &FLOWLM, &manifest, &inputs[1..], &outputs).unwrap_err();
        assert!(e.to_string().contains("main.onnx"), "{e}");
        assert!(
            check("main.onnx", &FLOWLM, &manifest, &inputs, &outputs[..4]).is_err(),
            "an output of its state missing"
        );
        let mut more = inputs.clone();
        more.push("state_9".into());
        assert!(
            check("main.onnx", &FLOWLM, &manifest, &more, &outputs).is_err(),
            "an input nothing gives"
        );
    }

    /// Pocket through ONNX Runtime over a cache of links to the packs
    /// (`clips::linked`), never fetching.
    fn pocket() -> (tempfile::TempDir, Pocket) {
        let cache = linked();
        let pocket = Pocket::with_loader(
            cache.path(),
            pinned(cache.path().to_path_buf()),
            Format::Onnx,
            |bundle| {
                let environment = crate::tts::environment()?;
                Ok(Box::new(Onnx::load(bundle, &environment)?) as Box<dyn Backend>)
            },
        )
        .unwrap();
        (cache, pocket)
    }

    #[test]
    #[ignore = "needs lineofflight's ONNX bundles"]
    fn english_2026_10_says_the_bakeoff_sentences_through_onnx() {
        let (cache, pocket) = pocket();
        assert_eq!(pocket.engine(), "ONNX Runtime");
        assert_eq!(
            Format::Onnx.dir(cache.path(), Language::English).unwrap(),
            cache
                .path()
                .join("pocket-tts-onnx-lineofflight/onnx/english_2026-10")
        );
        let dir = out("onnx");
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

    /// As Core ML's: the third sentence's number now and then comes out as
    /// babble a few seconds long.
    #[test]
    #[ignore = "needs lineofflight's ONNX bundles"]
    fn dutch_says_its_sentences_through_onnx() {
        let (cache, pocket) = pocket();
        whole(cache.path(), Language::Dutch);
        let dir = out("onnx");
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

    #[test]
    #[ignore = "needs lineofflight's ONNX bundles"]
    fn french_6_layer_says_its_sentences_through_onnx() {
        let (cache, pocket) = pocket();
        whole(cache.path(), Language::French);
        assert_eq!(
            Format::Onnx.dir(cache.path(), Language::French).unwrap(),
            cache
                .path()
                .join("pocket-tts-onnx-lineofflight/onnx/french")
        );
        let dir = out("onnx");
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
}
