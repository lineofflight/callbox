//! Greedy RNN-T decoding over the Core ML prediction network and the
//! single-step joint, which picks the token itself. Ported from
//! FluidAudio's `UnifiedRnntDecoder`. Only the LSTM state and the last
//! token carry from one window to the next.
//!
//! The same joint scores the vocabulary's terms (`engine::bias`): beside
//! its pick it gives the 64 best tokens' logits and the pick's
//! probability, which place every one of them on the log scale, and bound
//! the rest by the 64th.

use crate::engine::bias::{Joint, Probs};
use anyhow::Result;
use common::coreml as ml;
use objc2::rc::Retained;
use objc2_core_ml::{MLModel, MLMultiArray};
use objc2_foundation::NSString;

const LAYERS: usize = 2;
const HIDDEN: usize = 640;
/// The blank token, one past the vocabulary.
pub const BLANK: i32 = 1024;
const MAX_SYMBOLS_PER_FRAME: usize = 10;

struct Names {
    targets: Retained<NSString>,
    target_length: Retained<NSString>,
    h_in: Retained<NSString>,
    c_in: Retained<NSString>,
    decoder: Retained<NSString>,
    h_out: Retained<NSString>,
    c_out: Retained<NSString>,
    encoder_step: Retained<NSString>,
    decoder_step: Retained<NSString>,
    token_id: Retained<NSString>,
    token_prob: Retained<NSString>,
    top_k_ids: Retained<NSString>,
    top_k_logits: Retained<NSString>,
}

/// The prediction network's output for one token, and its state after it.
#[derive(Clone)]
pub struct Step {
    output: Retained<MLMultiArray>,
    h: Retained<MLMultiArray>,
    c: Retained<MLMultiArray>,
}

/// A token decoded: at which of the frames given, and the prediction
/// network's step the joint picked it with.
pub struct Emitted {
    pub id: i32,
    pub frame: usize,
    pub step: Step,
}

pub struct Rnnt {
    decoder: Retained<MLModel>,
    joint: Retained<MLModel>,
    names: Names,
    zero: Retained<MLMultiArray>,
    /// The LSTM state before `last` was fed to it.
    h: Retained<MLMultiArray>,
    c: Retained<MLMultiArray>,
    last: i32,
}

impl Rnnt {
    pub fn new(decoder: Retained<MLModel>, joint: Retained<MLModel>) -> Result<Rnnt> {
        let name = NSString::from_str;
        let zero = ml::array_f32(&[LAYERS, 1, HIDDEN], &[0.0; LAYERS * HIDDEN])?;
        Ok(Rnnt {
            decoder,
            joint,
            names: Names {
                targets: name("targets"),
                target_length: name("target_length"),
                h_in: name("h_in"),
                c_in: name("c_in"),
                decoder: name("decoder"),
                h_out: name("h_out"),
                c_out: name("c_out"),
                encoder_step: name("encoder_step"),
                decoder_step: name("decoder_step"),
                token_id: name("token_id"),
                token_prob: name("token_prob"),
                top_k_ids: name("top_k_ids"),
                top_k_logits: name("top_k_logits"),
            },
            h: zero.clone(),
            c: zero.clone(),
            zero,
            last: BLANK,
        })
    }

    pub fn reset(&mut self) {
        // Core ML never writes to its inputs, so the zero state is shared.
        self.h = self.zero.clone();
        self.c = self.zero.clone();
        self.last = BLANK;
    }

    /// One encoder frame as the joint takes it, from the encoder's output
    /// `encoded`, `dim` values a frame over `length` frames (row-major
    /// `[dim, length]`).
    pub fn frame(
        encoded: &[f32],
        dim: usize,
        length: usize,
        t: usize,
    ) -> Result<Retained<MLMultiArray>> {
        let column: Vec<f32> = (0..dim).map(|d| encoded[d * length + t]).collect();
        ml::array_f32(&[1, dim, 1], &column)
    }

    /// Decode `frames`, in order, and return the tokens emitted.
    pub fn decode(&mut self, frames: &[Retained<MLMultiArray>]) -> Result<Vec<Emitted>> {
        let mut tokens = Vec::new();
        let (mut token, mut h, mut c) = (self.last, self.h.clone(), self.c.clone());
        let mut step = self.predict(token, &h, &c)?;
        for (t, frame) in frames.iter().enumerate() {
            for _ in 0..MAX_SYMBOLS_PER_FRAME {
                let out = self.joint(frame, &step)?;
                let id = ml::read_i32(&*ml::output(&out, &self.names.token_id)?)?
                    .first()
                    .copied()
                    .unwrap_or(BLANK);
                if id == BLANK {
                    break;
                }
                tokens.push(Emitted {
                    id,
                    frame: t,
                    step: step.clone(),
                });
                (token, h, c) = (id, step.h, step.c);
                step = self.predict(token, &h, &c)?;
            }
        }
        // Keep the state only once the whole pass has gone through.
        (self.last, self.h, self.c) = (token, h, c);
        Ok(tokens)
    }

    fn joint(&self, frame: &MLMultiArray, step: &Step) -> Result<ml::Output> {
        ml::predict(
            &self.joint,
            &[
                (&self.names.encoder_step, frame),
                (&self.names.decoder_step, &step.output),
            ],
        )
    }

    fn predict(&self, token: i32, h: &MLMultiArray, c: &MLMultiArray) -> Result<Step> {
        let targets = ml::array_i32(&[1, 1], &[token])?;
        let length = ml::array_i32(&[1], &[1])?;
        let out = ml::predict(
            &self.decoder,
            &[
                (&self.names.targets, &targets),
                (&self.names.target_length, &length),
                (&self.names.h_in, h),
                (&self.names.c_in, c),
            ],
        )?;
        Ok(Step {
            output: ml::output(&out, &self.names.decoder)?,
            h: ml::output(&out, &self.names.h_out)?,
            c: ml::output(&out, &self.names.c_out)?,
        })
    }
}

/// The joint's 64 best tokens at one frame, each on the log scale, and
/// the 64th's score, which no other token beats.
pub struct TopK {
    ids: Vec<i32>,
    log_probs: Vec<f32>,
    floor: f32,
}

impl Probs for TopK {
    fn log_prob(&self, token: i32) -> f32 {
        self.ids
            .iter()
            .position(|&id| id == token)
            .map_or(self.floor, |i| self.log_probs[i])
    }
}

/// The decoder as rescoring runs it, over the encoder frames kept, of
/// which `frames[0]` is frame `first` of the dictation.
pub struct Scorer<'a> {
    pub rnnt: &'a Rnnt,
    pub frames: &'a [Retained<MLMultiArray>],
    pub first: usize,
}

impl Joint for Scorer<'_> {
    type State = Step;
    type Probs = TopK;

    fn blank(&self) -> i32 {
        BLANK
    }

    fn advance(&mut self, state: &Step, token: i32) -> Result<Step> {
        self.rnnt.predict(token, &state.h, &state.c)
    }

    fn probs(&mut self, frame: usize, state: &Step) -> Result<TopK> {
        let frame = frame
            .checked_sub(self.first)
            .and_then(|i| self.frames.get(i))
            .ok_or_else(|| anyhow::anyhow!("frame {frame} is no longer kept"))?;
        let out = self.rnnt.joint(frame, state)?;
        let names = &self.rnnt.names;
        let ids = ml::read_i32(&*ml::output(&out, &names.top_k_ids)?)?;
        let (logits, _) = ml::read_f32(&*ml::output(&out, &names.top_k_logits)?)?;
        let (prob, _) = ml::read_f32(&*ml::output(&out, &names.token_prob)?)?;
        // The pick's logit and probability place the partition function:
        // log Z = logit - log p.
        let (Some(&top), Some(&p)) = (logits.first(), prob.first()) else {
            anyhow::bail!("the joint gave no top tokens");
        };
        let log_z = top - p.max(f32::MIN_POSITIVE).ln();
        let log_probs: Vec<f32> = logits.iter().map(|l| l - log_z).collect();
        let floor = log_probs.last().copied().unwrap_or(f32::NEG_INFINITY);
        Ok(TopK {
            ids,
            log_probs,
            floor,
        })
    }
}
