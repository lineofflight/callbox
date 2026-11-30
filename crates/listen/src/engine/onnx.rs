//! Parakeet TDT v3 through ONNX Runtime, everywhere but the Mac, with
//! istupakov's export of NVIDIA's batch model as onnx-asr runs it: the
//! mel spectrogram, the encoder, and the prediction network and joint in
//! one graph, whose logits are the token's and then the duration's. The
//! decoding loop is `tdt`'s.

#![cfg(not(target_os = "macos"))]

use super::tdt::{BLANK, Backend, DURATIONS, Decision, Encoded, HIDDEN, LAYERS, State, Tdt};
use super::window::{FRAME_SAMPLES, Layout};
use anyhow::{Context, Result, anyhow, bail};
use ort::session::Session;
use ort::session::builder::AutoDevicePolicy;
use ort::value::Tensor;
use std::path::Path;
use std::time::Instant;

/// The directory, under the models directory, that holds the export.
pub const DIR: &str = "parakeet-tdt-0.6b-v3-onnx";

const VOCABULARY: &str = "vocab.txt";

/// A graph of the export, and the inputs and outputs listen gives and
/// reads, by name.
struct Graph {
    file: &'static str,
    inputs: &'static [&'static str],
    outputs: &'static [&'static str],
}

/// The mel spectrogram, onnx-asr's NeMo front end of 128 bins.
const PREPROCESSOR: Graph = Graph {
    file: "nemo128.onnx",
    inputs: &["waveforms", "waveforms_lens"],
    outputs: &["features", "features_lens"],
};
const ENCODER: Graph = Graph {
    file: "encoder-model.int8.onnx",
    inputs: &["audio_signal", "length"],
    outputs: &["outputs", "encoded_lengths"],
};
const JOINT: Graph = Graph {
    file: "decoder_joint-model.int8.onnx",
    inputs: &[
        "encoder_outputs",
        "targets",
        "target_length",
        "input_states_1",
        "input_states_2",
    ],
    outputs: &["outputs", "output_states_1", "output_states_2"],
};

/// The joint's logits: one for each of v3's 8,192 pieces and the blank,
/// then one for each duration bin.
const TOKENS: usize = BLANK as usize + 1;
const LOGITS: usize = TOKENS + DURATIONS.len();

pub struct Onnx {
    preprocessor: Session,
    encoder: Session,
    joint: Session,
}

impl Onnx {
    pub fn load(models: &Path) -> Result<Onnx> {
        let dir = models.join(DIR);
        if !dir.join(ENCODER.file).exists() {
            bail!(
                "the ONNX model is not in {}; run `callbox models dictation --fetch`",
                dir.display()
            );
        }
        let started = Instant::now();
        // The encoder takes every core it is given; the front end and the
        // joint are too small to gain from more than one.
        let onnx = Onnx {
            preprocessor: open(&dir, &PREPROCESSOR, Some(1))?,
            encoder: open(&dir, &ENCODER, None)?,
            joint: open(&dir, &JOINT, Some(1))?,
        };
        tracing::info!(
            "Parakeet TDT v3 loaded through ONNX Runtime in {:.2} s",
            started.elapsed().as_secs_f32()
        );
        Ok(onnx)
    }
}

/// `graph` in `dir`, in the process's environment, on the CPU, on
/// `threads` threads or as many as ONNX Runtime likes, refused unless it
/// takes and gives what listen expects. Left to choose, ONNX Runtime
/// puts what it can of each graph on whatever accelerator it finds: on a
/// Mac Core ML, where the steps ran slower.
fn open(dir: &Path, graph: &Graph, threads: Option<usize>) -> Result<Session> {
    let path = dir.join(graph.file);
    // The builder's error embeds non-Send ONNX Runtime pointers, so it is
    // rendered to a message rather than crossing `?`.
    let mut builder = Session::builder(&common::onnx::environment()?)?
        .with_auto_device(AutoDevicePolicy::PreferCPU)
        .map_err(|e| anyhow!("choose the CPU: {e}"))?;
    if let Some(threads) = threads {
        builder = builder
            .with_intra_threads(threads)
            .map_err(|e| anyhow!("configure threads: {e}"))?;
    }
    let session = builder
        .commit_from_file(&path)
        .with_context(|| format!("loading {}", path.display()))?;
    let names = |outlets: &[ort::value::Outlet]| -> Vec<String> {
        outlets.iter().map(|o| o.name().to_string()).collect()
    };
    check(graph, &names(session.inputs()), &names(session.outputs()))?;
    Ok(session)
}

/// Whether a graph with `inputs` and `outputs` is the one `graph` names:
/// the same inputs, in any order, and the outputs read among its own.
fn check(graph: &Graph, inputs: &[String], outputs: &[String]) -> Result<()> {
    let has = |found: &[String], name: &str| found.iter().any(|f| f == name);
    let same_inputs =
        inputs.len() == graph.inputs.len() && graph.inputs.iter().all(|i| has(inputs, i));
    let has_outputs = graph.outputs.iter().all(|o| has(outputs, o));
    if !(same_inputs && has_outputs) {
        bail!(
            "{} takes {inputs:?} and gives {outputs:?}, where dictation gives {:?} and reads {:?}",
            graph.file,
            graph.inputs,
            graph.outputs
        );
    }
    Ok(())
}

/// The token the joint's `logits` choose, and the duration bin: the
/// likeliest of the first `TOKENS`, and of the rest.
fn pick(logits: &[f32]) -> Result<(i32, usize)> {
    if logits.len() != LOGITS {
        bail!("the joint gave {} logits, not {LOGITS}", logits.len());
    }
    let likeliest = |values: &[f32]| {
        values
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or(0, |(i, _)| i)
    };
    let (tokens, bins) = logits.split_at(TOKENS);
    Ok((likeliest(tokens) as i32, likeliest(bins)))
}

impl Backend for Onnx {
    fn name(&self) -> &'static str {
        "Parakeet TDT v3 on ONNX Runtime"
    }

    /// The front end and the encoder hear only the audio, which they take
    /// at any length from a frame up; the window's silence would cost the
    /// encoder alone.
    fn encode(&mut self, window: &[f32], valid: usize) -> Result<Encoded> {
        let n = valid.max(FRAME_SAMPLES).min(window.len());
        let audio = Tensor::from_array(([1usize, n], window[..n].to_vec()))?;
        let length = Tensor::from_array(([1usize], vec![n as i64]))?;
        let mut out = self.preprocessor.run(ort::inputs![
            "waveforms" => audio,
            "waveforms_lens" => length,
        ])?;
        let features = out.remove("features").context("no features")?;
        let lengths = out.remove("features_lens").context("no features_lens")?;
        let out = self.encoder.run(ort::inputs![
            "audio_signal" => features,
            "length" => lengths,
        ])?;
        let (shape, data) = out["outputs"].try_extract_tensor::<f32>()?;
        let [_, dim, frames] = shape[..] else {
            bail!("the encoder gave an output of shape {shape}");
        };
        let (dim, frames) = (dim.max(0) as usize, frames.max(0) as usize);
        let (_, reported) = out["encoded_lengths"].try_extract_tensor::<i64>()?;
        let valid = reported
            .first()
            .map_or(0, |&n| n.max(0) as usize)
            .min(frames);
        Ok(Encoded {
            data: data.to_vec(),
            dim,
            frames,
            valid,
        })
    }

    fn joint(&mut self, frame: &[f32], last: i32, state: &State) -> Result<Decision> {
        let shape = [LAYERS, 1, HIDDEN];
        let out = self.joint.run(ort::inputs![
            "encoder_outputs" => Tensor::from_array(([1usize, frame.len(), 1], frame.to_vec()))?,
            "targets" => Tensor::from_array(([1usize, 1], vec![last]))?,
            "target_length" => Tensor::from_array(([1usize], vec![1i32]))?,
            "input_states_1" => Tensor::from_array((shape, state.h.clone()))?,
            "input_states_2" => Tensor::from_array((shape, state.c.clone()))?,
        ])?;
        let (token, bin) = pick(out["outputs"].try_extract_tensor::<f32>()?.1)?;
        let state = State {
            h: out["output_states_1"]
                .try_extract_tensor::<f32>()?
                .1
                .to_vec(),
            c: out["output_states_2"]
                .try_extract_tensor::<f32>()?
                .1
                .to_vec(),
        };
        Ok(Decision {
            token,
            duration: DURATIONS[bin],
            state,
        })
    }
}

/// Load v3 to stream with `layout`, its vocabulary beside it.
pub fn load(models: &Path, layout: Layout) -> Result<Tdt<Onnx>> {
    let backend = Onnx::load(models)?;
    let pieces = vocabulary(&models.join(DIR).join(VOCABULARY))?;
    Ok(Tdt::new(backend, pieces, layout))
}

/// A SentencePiece vocabulary as onnx-asr reads it, a piece and its id a
/// line, by id, with `▁` as a space.
fn vocabulary(path: &Path) -> Result<Vec<String>> {
    let read = || -> Result<Vec<String>> {
        let mut pieces = Vec::new();
        for line in std::fs::read_to_string(path)?.lines() {
            let Some((piece, id)) = line.rsplit_once(' ') else {
                continue;
            };
            let id: usize = id.parse()?;
            if id >= pieces.len() {
                pieces.resize(id + 1, String::new());
            }
            pieces[id] = piece.replace('\u{2581}', " ");
        }
        Ok(pieces)
    };
    read().with_context(|| format!("reading {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocab_txt_reads_pieces_by_id() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocab.txt");
        std::fs::write(&path, "<unk> 0\n\u{2581}the 1\n<blk> 2\n").unwrap();
        assert_eq!(vocabulary(&path).unwrap(), ["<unk>", " the", "<blk>"]);
    }

    #[test]
    fn the_token_and_the_duration_are_each_the_likeliest_of_their_logits() {
        let mut logits = vec![0.0; LOGITS];
        logits[42] = 3.0;
        logits[TOKENS + 2] = 1.0;
        assert_eq!(pick(&logits).unwrap(), (42, 2));
        logits[BLANK as usize] = 5.0;
        assert_eq!(pick(&logits).unwrap(), (BLANK, 2));
        assert!(pick(&logits[1..]).is_err());
    }

    #[test]
    fn a_graph_named_otherwise_is_refused_with_the_names_found() {
        let names = |n: &[&str]| -> Vec<String> { n.iter().map(|s| s.to_string()).collect() };
        let outputs = names(&["features_lens", "features"]);
        check(
            &PREPROCESSOR,
            &names(&["waveforms_lens", "waveforms"]),
            &outputs,
        )
        .unwrap();
        let error = check(
            &PREPROCESSOR,
            &names(&["audio", "waveforms_lens"]),
            &outputs,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("nemo128.onnx takes [\"audio\""), "{error}");
        let more = names(&[
            "outputs",
            "output_states_1",
            "output_states_2",
            "prednet_lengths",
        ]);
        check(&JOINT, &names(JOINT.inputs), &more).unwrap();
        assert!(check(&JOINT, &names(JOINT.inputs), &more[1..]).is_err());
    }
}
