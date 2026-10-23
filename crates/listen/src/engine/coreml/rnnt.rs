//! Greedy RNN-T decoding over the Core ML prediction network and the
//! single-step joint, which picks the token itself. Ported from
//! FluidAudio's `UnifiedRnntDecoder`. Only the LSTM state and the last
//! token carry from one window to the next.

use anyhow::Result;
use common::coreml as ml;
use objc2::rc::Retained;
use objc2_core_ml::{MLModel, MLMultiArray};
use objc2_foundation::NSString;
use std::ops::Range;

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
}

/// The prediction network's output for one token, and its state after it.
struct Step {
    output: Retained<MLMultiArray>,
    h: Retained<MLMultiArray>,
    c: Retained<MLMultiArray>,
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

    /// Decode `frames` of the encoder output `encoded`, `dim` values per
    /// frame over `length` frames (row-major `[dim, length]`), and return
    /// the tokens emitted.
    pub fn decode(
        &mut self,
        encoded: &[f32],
        dim: usize,
        length: usize,
        frames: Range<usize>,
    ) -> Result<Vec<i32>> {
        let mut tokens = Vec::new();
        let (mut token, mut h, mut c) = (self.last, self.h.clone(), self.c.clone());
        let mut step = self.predict(token, &h, &c)?;
        let mut column = vec![0.0; dim];
        for t in frames {
            for (d, x) in column.iter_mut().enumerate() {
                *x = encoded[d * length + t];
            }
            let frame = ml::array_f32(&[1, dim, 1], &column)?;
            for _ in 0..MAX_SYMBOLS_PER_FRAME {
                let out = ml::predict(
                    &self.joint,
                    &[
                        (&self.names.encoder_step, &frame),
                        (&self.names.decoder_step, &step.output),
                    ],
                )?;
                let id = ml::read_i32(&*ml::output(&out, &self.names.token_id)?)?
                    .first()
                    .copied()
                    .unwrap_or(BLANK);
                if id == BLANK {
                    break;
                }
                tokens.push(id);
                (token, h, c) = (id, step.h, step.c);
                step = self.predict(token, &h, &c)?;
            }
        }
        // Keep the state only once the whole pass has gone through.
        (self.last, self.h, self.c) = (token, h, c);
        Ok(tokens)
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
