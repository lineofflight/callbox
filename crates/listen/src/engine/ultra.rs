//! Parakeet Ultra through Core ML, the encoder on the Neural Engine: the
//! one recogniser on a Mac, for English and for any language. Ultra is
//! Moondream's post-trained Parakeet TDT v3, which hears the same 25
//! languages (<https://huggingface.co/moondream/parakeet-ultra>), as
//! FluidInference converted it with v3's inputs and outputs, so v3's
//! backend and window run it (`coreml`, `tdt`).
//!
//! It streams only to show the words as they come, to the menu bar's
//! window and to a client, and, where dictations are heard again, only
//! while they are wanted (`Recognizer::preview`), catching up then on what
//! it missed. A dictation is typed once it ends, so then it
//! is heard whole, in one pass of the 15 s encoder, every word with all
//! the others in view, and with the vocabulary scored by Ultra's joint,
//! whose top 64 tokens `bias` reads; that hearing is typed in place of
//! the stream (`Recognizer::reread`). A dictation over 15 s, its long
//! pauses cut already (`crate::pauses`), is heard whole in pieces, each
//! cut where it is quietest.
//!
//! Ultra tells the languages apart itself and can't be told one. A short
//! stretch it can take for another, and then spells an English word in
//! Cyrillic. Kept to English (`Ultra::keep_to`), a whole pass picks only
//! pieces English is spelt with. The stream picks any: it is shown while
//! you speak, and is all that `woofer transcribe` has.

use super::bias::{self, Joint, Pending, Probs, Terms, Token};
use super::coreml::{self, CoreMl};
use super::tdt::{self, BLANK, Backend, DURATIONS, MAX_SYMBOLS_PER_FRAME, Tdt};
use super::window::{FRAME_SAMPLES, Layout};
use super::{CHUNK, HOLDBACK, Recognizer, SAMPLE_RATE};
use crate::config::Language;
use crate::vocabulary::Vocabulary;
use anyhow::{Context, Result};
use common::coreml as ml;
pub use common::coreml::Placement;
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_ml::{MLComputeUnits, MLModel, MLMultiArray};
use objc2_foundation::NSString;
use std::path::Path;
use std::time::Instant;

/// The directory, under the models directory, that holds the export, and
/// the file fetched last, there only once the download is whole.
pub const DIR: &str = "parakeet-ultra-coreml";
pub const MARKER: &str = "Encoder.mlmodelc/weights/weight.bin";
pub const MODEL: (&str, &str) = (DIR, MARKER);

const ENCODER: &str = "Encoder.mlmodelc";
/// v3's joint with the top 64 tokens beside its pick.
const JOINT: &str = "JointDecisionv3.mlmodelc";
const VOCABULARY: &str = "parakeet_v3_vocab.json";

/// The encoder's input: 15 s, whatever is heard.
const SAMPLES: usize = 240_000;

/// A piece of a dictation over 15 s is cut from 8 s into it to 14.9 s,
/// at the middle of its quietest 400 ms: 20 ms frames, 10 either side.
const CUT_FRAME: usize = 320;
const CUT_SPAN: usize = 10;
const CUT_FROM: usize = 8 * SAMPLE_RATE as usize;
const CUT_TO: usize = SAMPLES - SAMPLE_RATE as usize / 10;

pub struct Ultra {
    /// The stream, shown as it comes, and the encoder it runs.
    stream: Tdt<CoreMl>,
    net: Net,
    pieces: Vec<String>,
    pending: Pending<Step>,
    /// Dictations are heard again whole.
    reread: bool,
    /// The words are wanted as they come, so the stream runs; while
    /// dictations are heard again, only then.
    preview: bool,
    /// The dictation so far, while dictations are heard again, and how
    /// much of it the stream has heard.
    whole: Vec<f32>,
    streamed: usize,
    /// The dictation `finish` last ended, until `reset` makes it the one
    /// before, if it fits the encoder.
    last: Vec<f32>,
    before: Vec<f32>,
    /// `last` heard again, by `finish` or `reread`.
    again: Option<String>,
}

// SAFETY: the Core ML objects are owned by this one value and only touched
// through `&mut self`, so never from two threads at once, and Core ML's
// models and arrays are not tied to the thread that made them.
unsafe impl Send for Ultra {}

/// Load Ultra from `models`; with `reread`, each dictation is kept to be
/// heard again whole as it ends.
pub fn load(models: &Path, reread: bool) -> Result<Ultra> {
    let dir = models.join(DIR);
    let started = Instant::now();
    let backend = CoreMl::open(&dir, JOINT, "Parakeet Ultra on Core ML")?;
    let (decoder, joint) = backend.steps();
    let pieces = coreml::vocabulary(&dir.join(VOCABULARY))?;
    let net = autoreleasepool(|_| Net::new(decoder, joint))?;
    tracing::debug!(
        "Parakeet Ultra ready in {:.2} s",
        started.elapsed().as_secs_f32()
    );
    let pending = Pending::new(Terms::compile(&Vocabulary::default(), &pieces), bias::BOOST);
    Ok(Ultra {
        stream: Tdt::new(backend, pieces.clone(), Layout::v3(CHUNK, HOLDBACK)),
        net,
        pieces,
        pending,
        reread,
        preview: true,
        whole: Vec::new(),
        streamed: 0,
        last: Vec::new(),
        before: Vec::new(),
        again: None,
    })
}

/// Where Core ML plans to run the encoder, loaded as here (macOS 14.4 and
/// later).
pub fn placement(models: &Path) -> Result<Placement> {
    let path = models.join(DIR).join(ENCODER);
    autoreleasepool(|_| ml::placement(&path, MLComputeUnits::CPUAndNeuralEngine))
}

/// A stretch heard in one pass: each token with its frame and the
/// prediction network's step it was picked with, and the encoder's frames
/// that hold audio, as the joint takes them.
struct Heard {
    tokens: Vec<Token<Step>>,
    frames: Vec<Retained<MLMultiArray>>,
}

impl Ultra {
    /// Hear `language` from now on: English alone, in the letters it is
    /// spelt in, or any.
    pub fn keep_to(&mut self, language: Language) {
        self.net.allowed = match language {
            Language::English => Some(self.pieces.iter().map(|piece| english(piece)).collect()),
            Language::Any => None,
        };
    }

    /// `samples`, no more than the encoder hears, in one pass.
    fn pass(&mut self, samples: &[f32]) -> Result<Heard> {
        let encoded = self.stream.backend_mut().encode(samples, samples.len())?;
        let heard = encoded.valid.min(samples.len().div_ceil(FRAME_SAMPLES));
        let mut column = vec![0.0; encoded.dim];
        let frames = (0..heard)
            .map(|t| {
                encoded.frame(t, &mut column);
                ml::array_f32(&[1, encoded.dim, 1], &column)
            })
            .collect::<Result<Vec<_>>>()?;
        let tokens = self.net.decode(&frames)?;
        Ok(Heard { tokens, frames })
    }

    /// `tokens` given out as text, the vocabulary's terms scored on
    /// `frames`.
    fn resolve(
        &mut self,
        tokens: Vec<Token<Step>>,
        frames: &[Retained<MLMultiArray>],
    ) -> Result<String> {
        self.pending.reset();
        for token in tokens {
            self.pending.push(token);
        }
        let mut scorer = Scorer {
            net: &self.net,
            frames,
        };
        let text = self.pending.resolve(&mut scorer, frames.len());
        self.pending.reset();
        text
    }

    /// The dictation `samples`, no more than the encoder hears, heard
    /// whole: kept as heard again, and of the stream's words what it has
    /// not typed.
    fn finish_whole(&mut self, samples: &[f32]) -> Result<String> {
        let started = Instant::now();
        let Heard { tokens, frames } = self.pass(samples)?;
        let typed: Vec<(i32, usize)> = tokens.iter().map(|t| (t.id, t.frame)).collect();
        self.again = Some(self.resolve(tokens, &frames)?);
        tracing::debug!(
            "heard {:.1} s whole in {} ms",
            samples.len() as f32 / SAMPLE_RATE as f32,
            started.elapsed().as_millis()
        );
        Ok(self.stream.finish_with(&typed))
    }

    /// The dictation `samples`, over what the encoder hears, heard whole a
    /// piece at a time.
    fn hear_long(&mut self, samples: &[f32]) -> Result<String> {
        let started = Instant::now();
        let pieces = split(samples);
        let mut text = String::new();
        for piece in &pieces {
            let Heard { tokens, frames } = self.pass(piece)?;
            text.push_str(&self.resolve(tokens, &frames)?);
        }
        tracing::debug!(
            "heard {:.1} s again in {} pieces in {} ms",
            samples.len() as f32 / SAMPLE_RATE as f32,
            pieces.len(),
            started.elapsed().as_millis()
        );
        Ok(text)
    }

    /// The dictation before and the last as one stretch, if both fit
    /// what the encoder hears: what is heard of each.
    fn hear_joined(&mut self) -> Result<Option<(String, String)>> {
        let (before, after) = (&self.before, &self.last);
        if before.is_empty() || after.is_empty() || before.len() + after.len() > SAMPLES {
            return Ok(None);
        }
        let samples = [before.as_slice(), after.as_slice()].concat();
        let at = before.len() / FRAME_SAMPLES;
        let Heard { mut tokens, frames } = self.pass(&samples)?;
        // The first word begun once the second stretch has.
        let second = tokens
            .iter()
            .position(|token| {
                token.frame >= at
                    && self
                        .pieces
                        .get(token.id as usize)
                        .is_some_and(|piece| piece.starts_with(' '))
            })
            .unwrap_or(tokens.len());
        let then = tokens.split_off(second);
        let heard = self.resolve(tokens, &frames)?;
        let then = self.resolve(then, &frames)?;
        Ok(Some((heard, then)))
    }
}

impl Recognizer for Ultra {
    fn name(&self) -> &'static str {
        "Parakeet Ultra on Core ML"
    }

    /// The dictation `finish` ended becomes the one before the next.
    fn reset(&mut self) {
        self.stream.reset();
        self.pending.reset();
        let last = std::mem::take(&mut self.last);
        self.before = if last.len() <= SAMPLES {
            last
        } else {
            Vec::new()
        };
        self.whole.clear();
        self.streamed = 0;
        self.again = None;
    }

    fn bias(&mut self, vocabulary: &Vocabulary) {
        self.pending = Pending::new(Terms::compile(vocabulary, &self.pieces), bias::BOOST);
    }

    fn preview(&mut self, on: bool) {
        self.preview = on;
    }

    /// While dictations are heard again and nobody wants the words as
    /// they come, the dictation is only kept, for `finish` to hear whole;
    /// once they are wanted, the stream hears what it missed first.
    fn push(&mut self, samples: &[f32]) -> Result<String> {
        if !self.reread {
            return self.stream.push(samples);
        }
        self.whole.extend_from_slice(samples);
        if !self.preview {
            return Ok(String::new());
        }
        let from = std::mem::replace(&mut self.streamed, self.whole.len());
        self.stream.push(&self.whole[from..])
    }

    /// The stream's look, while it streams: while it only keeps the
    /// dictation, it has heard nothing to look at.
    fn peek(&mut self) -> Result<Option<String>> {
        if self.reread && !self.preview {
            return Ok(None);
        }
        self.stream.peek()
    }

    /// Heard whole now where it fits the encoder, which is what `reread`
    /// gives; any other is heard out as far as it streamed. Either way the
    /// dictation is kept for `reread` and `rejoin` until the next
    /// `reset`.
    fn finish(&mut self) -> Result<String> {
        let whole = std::mem::take(&mut self.whole);
        self.streamed = 0;
        self.again = None;
        let text = if self.reread && !whole.is_empty() && whole.len() <= SAMPLES {
            let text = autoreleasepool(|_| self.finish_whole(&whole));
            if text.is_err() {
                self.stream.reset();
            }
            text
        } else {
            self.stream.finish()
        };
        if self.reread {
            self.last = whole;
        }
        text
    }

    fn reread(&mut self) -> Result<Option<String>> {
        if !self.reread {
            return Ok(None);
        }
        if let Some(again) = &self.again {
            return Ok(Some(again.clone()));
        }
        if self.last.is_empty() {
            return Ok(None);
        }
        let last = std::mem::take(&mut self.last);
        let heard = autoreleasepool(|_| self.hear_long(&last));
        self.last = last;
        self.again = Some(heard?);
        Ok(self.again.clone())
    }

    fn rejoin(&mut self) -> Result<Option<(String, String)>> {
        if !self.reread {
            return Ok(None);
        }
        autoreleasepool(|_| self.hear_joined())
    }

    fn forget(&mut self) {
        self.last = Vec::new();
        self.before = Vec::new();
        self.again = None;
    }
}

/// `audio` cut into pieces the encoder hears whole: each cut from 8 s
/// into the piece to 14.9 s, at the middle of the quietest 400 ms there.
/// Ordinary speech breathes within 7 s; with no quiet at all, a word may
/// be cut in two.
fn split(audio: &[f32]) -> Vec<&[f32]> {
    let energy: Vec<f32> = audio
        .chunks(CUT_FRAME)
        .map(|f| f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32)
        .collect();
    let mut pieces = Vec::new();
    let mut start = 0;
    while audio.len() - start > SAMPLES {
        let first = (start + CUT_FROM) / CUT_FRAME;
        let last = (start + CUT_TO) / CUT_FRAME;
        let mut best = (f32::INFINITY, last);
        for c in first..=last {
            let (lo, hi) = (c - CUT_SPAN, (c + CUT_SPAN).min(energy.len()));
            let mean = energy[lo..hi].iter().sum::<f32>() / (hi - lo) as f32;
            if mean <= best.0 {
                best = (mean, c);
            }
        }
        let cut = best.1 * CUT_FRAME;
        pieces.push(&audio[start..cut]);
        start = cut;
    }
    pieces.push(&audio[start..]);
    pieces
}

/// Whether English is spelt with `piece`: ASCII, the accented letters of
/// its loan words, as in "fiancé", and the pound and euro signs, but no
/// marker, as `<unk>` is. Without the accents "fiancé" is heard as
/// "fiancet".
fn english(piece: &str) -> bool {
    let marker = piece.len() > 1 && piece.starts_with('<') && piece.ends_with('>');
    !marker
        && piece
            .chars()
            .all(|c| c.is_ascii() || matches!(c, '£' | '€' | 'À'..='Ö' | 'Ø'..='ö' | 'ø'..='ÿ'))
}

/// The likeliest of the joint's best `ids`, by their `logits`, that is
/// `allowed`, or none. The blank, past the last piece, never is.
fn likeliest(ids: &[i32], logits: &[f32], allowed: &[bool]) -> Option<i32> {
    ids.iter()
        .zip(logits)
        .filter(|(id, _)| may(allowed, **id))
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(&id, _)| id)
}

fn may(allowed: &[bool], id: i32) -> bool {
    usize::try_from(id).is_ok_and(|id| allowed.get(id) == Some(&true))
}

/// The prediction network's output for the tokens so far, and its state
/// after them.
#[derive(Clone)]
pub struct Step {
    output: Retained<MLMultiArray>,
    h: Retained<MLMultiArray>,
    c: Retained<MLMultiArray>,
}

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
    duration: Retained<NSString>,
    token_prob: Retained<NSString>,
    top_k_ids: Retained<NSString>,
    top_k_logits: Retained<NSString>,
}

/// The prediction network and joint as a whole pass decodes with them,
/// each token's step kept for the vocabulary to be scored from.
struct Net {
    decoder: Retained<MLModel>,
    joint: Retained<MLModel>,
    names: Names,
    zero: Retained<MLMultiArray>,
    /// Which pieces may be picked, by id, or all of them.
    allowed: Option<Vec<bool>>,
}

impl Net {
    fn new(decoder: Retained<MLModel>, joint: Retained<MLModel>) -> Result<Net> {
        let name = NSString::from_str;
        Ok(Net {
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
                duration: name("duration"),
                token_prob: name("token_prob"),
                top_k_ids: name("top_k_ids"),
                top_k_logits: name("top_k_logits"),
            },
            zero: ml::array_f32(
                &[tdt::LAYERS, 1, tdt::HIDDEN],
                &[0.0; tdt::LAYERS * tdt::HIDDEN],
            )?,
            allowed: None,
        })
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

    fn joint(&self, frame: &MLMultiArray, step: &Step) -> Result<ml::Output> {
        ml::predict(
            &self.joint,
            &[
                (&self.names.encoder_step, frame),
                (&self.names.decoder_step, &step.output),
            ],
        )
    }

    /// The token the joint picks for `frame` after `step`, and the frames
    /// it advances. A piece not `allowed` gives way to the likeliest that
    /// is; with none among the joint's best, nothing was said.
    fn decide(&self, frame: &MLMultiArray, step: &Step) -> Result<(i32, usize)> {
        let out = self.joint(frame, step)?;
        let first = |name: &NSString| -> Result<i32> {
            ml::read_i32(&*ml::output(&out, name)?)?
                .first()
                .copied()
                .with_context(|| format!("the joint gave no {name}"))
        };
        let token = first(&self.names.token_id)?;
        let bin = first(&self.names.duration)?;
        let duration = *usize::try_from(bin)
            .ok()
            .and_then(|bin| DURATIONS.get(bin))
            .with_context(|| format!("the joint gave duration bin {bin}"))?;
        if let Some(allowed) = &self.allowed
            && token != BLANK
            && !may(allowed, token)
        {
            let ids = ml::read_i32(&*ml::output(&out, &self.names.top_k_ids)?)?;
            let (logits, _) = ml::read_f32(&*ml::output(&out, &self.names.top_k_logits)?)?;
            return Ok((likeliest(&ids, &logits, allowed).unwrap_or(BLANK), duration));
        }
        Ok((token, duration))
    }

    /// Decode `frames` as `tdt::decode` decodes a dictation's last window,
    /// from a fresh prediction network and with the flush that looks
    /// again at the last two frames; each token with the step it was
    /// picked with.
    fn decode(&self, frames: &[Retained<MLMultiArray>]) -> Result<Vec<Token<Step>>> {
        let mut step = self.predict(BLANK, &self.zero, &self.zero)?;
        let mut tokens = Vec::new();
        let (mut t, mut symbols) = (0, 0);
        while t < frames.len() {
            let (id, duration) = self.decide(&frames[t], &step)?;
            if id == BLANK {
                t += duration.max(1);
                symbols = 0;
                continue;
            }
            let next = self.predict(id, &step.h, &step.c)?;
            tokens.push(Token {
                id,
                frame: t,
                state: std::mem::replace(&mut step, next),
            });
            symbols += 1;
            if duration > 0 {
                t += duration;
                symbols = 0;
            } else if symbols >= MAX_SYMBOLS_PER_FRAME {
                t += 1;
                symbols = 0;
            }
        }
        let Some(end) = frames.len().checked_sub(1) else {
            return Ok(tokens);
        };
        let mut blanks = 0;
        for i in 0..tdt::FLUSH_STEPS {
            if blanks >= tdt::FLUSH_BLANKS {
                break;
            }
            let frame = if i % 3 == 2 {
                end.saturating_sub(1)
            } else {
                end
            };
            let (id, _) = self.decide(&frames[frame], &step)?;
            if id == BLANK {
                blanks += 1;
                continue;
            }
            blanks = 0;
            let next = self.predict(id, &step.h, &step.c)?;
            tokens.push(Token {
                id,
                frame,
                state: std::mem::replace(&mut step, next),
            });
        }
        Ok(tokens)
    }
}

/// The joint's 64 best tokens at one frame, each on the log scale, and
/// the 64th's score, which no other token beats.
struct TopK {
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

/// The prediction network and joint as rescoring runs them, over the
/// frames of one pass.
struct Scorer<'a> {
    net: &'a Net,
    frames: &'a [Retained<MLMultiArray>],
}

impl Joint for Scorer<'_> {
    type State = Step;
    type Probs = TopK;

    fn blank(&self) -> i32 {
        BLANK
    }

    fn advance(&mut self, state: &Step, token: i32) -> Result<Step> {
        self.net.predict(token, &state.h, &state.c)
    }

    fn probs(&mut self, frame: usize, state: &Step) -> Result<TopK> {
        let frame = self
            .frames
            .get(frame)
            .with_context(|| format!("no frame {frame}"))?;
        let out = self.net.joint(frame, state)?;
        let names = &self.net.names;
        let ids = ml::read_i32(&*ml::output(&out, &names.top_k_ids)?)?;
        let (logits, _) = ml::read_f32(&*ml::output(&out, &names.top_k_logits)?)?;
        let (prob, _) = ml::read_f32(&*ml::output(&out, &names.token_prob)?)?;
        // The pick's logit and probability place the partition function:
        // log Z = logit - log p. The top 64 are of all 8,193 tokens'
        // logits, the blank's among them, before the softmax.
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

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: usize = SAMPLE_RATE as usize;

    #[test]
    fn english_is_spelt_in_its_own_letters_digits_and_signs() {
        for piece in [
            " the", "'s", "ing", " 10", "%", "?", " £", "€", "-", "é", " façade",
        ] {
            assert!(english(piece), "{piece:?}");
        }
        for piece in [" Да", "ом", " και", "ł", "ă", "ž", "×"] {
            assert!(!english(piece), "{piece:?}");
        }
        for marker in ["<unk>", "<pad>", "<|de|>", "<|nospeech|>"] {
            assert!(!english(marker), "{marker:?} is no word");
        }
        assert!(english("<"), "a sign, no marker");
    }

    #[test]
    fn a_word_not_english_gives_way_to_the_likeliest_that_is() {
        let allowed = [true, false, true, true];
        let blank = allowed.len() as i32;
        let pick = |ids: &[i32], logits: &[f32]| likeliest(ids, logits, &allowed);
        assert_eq!(pick(&[1, 3, 0, 2], &[9.0, 5.0, 4.0, 1.0]), Some(3));
        assert_eq!(pick(&[1, 0, 3], &[9.0, 4.0, 5.0]), Some(3), "in no order");
        assert_eq!(pick(&[1, blank, 2], &[9.0, 8.0, 1.0]), Some(2), "no blank");
        assert_eq!(pick(&[1, blank], &[9.0, 8.0]), None);
        assert_eq!(pick(&[], &[]), None);
    }

    /// Speech, as far as a cut can tell: noise at `level`, never quiet.
    fn speech(n: usize, level: f32, seed: &mut u32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                level * ((*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0)
            })
            .collect()
    }

    /// `seconds` of speech, silent over each of `gaps`, in seconds.
    fn with_gaps(seconds: f32, gaps: &[(f32, f32)]) -> Vec<f32> {
        let at = |s: f32| (s * SECOND as f32) as usize;
        let mut audio = speech(at(seconds), 0.3, &mut 1);
        for &(from, to) in gaps {
            audio[at(from)..at(to)].fill(0.0);
        }
        audio
    }

    /// Where the pieces start, each but the first, in samples; and that
    /// they are `audio` itself, in order, none dropped or heard twice,
    /// each but the last from 8 s to 15 s.
    fn cuts(audio: &[f32]) -> Vec<usize> {
        let pieces = split(audio);
        let mut at = 0;
        let mut cuts = Vec::new();
        for (i, piece) in pieces.iter().enumerate() {
            assert_eq!(piece.as_ptr(), audio[at..].as_ptr(), "piece {i}");
            assert!(piece.len() <= SAMPLES, "piece {i}: {}", piece.len());
            if i + 1 < pieces.len() {
                assert!(piece.len() >= 8 * SECOND, "piece {i}: {}", piece.len());
            }
            at += piece.len();
            cuts.push(at);
        }
        assert_eq!(at, audio.len(), "all of it");
        cuts.pop();
        cuts
    }

    #[test]
    fn a_dictation_the_encoder_hears_whole_is_not_cut() {
        for n in [0, 1_000, SAMPLES - 1, SAMPLES] {
            let audio = speech(n, 0.3, &mut 1);
            assert_eq!(split(&audio), [&audio[..]], "{n}");
        }
    }

    #[test]
    fn a_dictation_over_15_s_is_cut_in_its_pauses() {
        let gaps = [(10.0, 10.5), (21.5, 22.0), (33.0, 33.5)];
        for (seconds, gaps) in [(16.0, &gaps[..1]), (40.0, &gaps[..])] {
            let audio = with_gaps(seconds, gaps);
            let cuts = cuts(&audio);
            assert_eq!(cuts.len(), gaps.len(), "{seconds} s: {cuts:?}");
            for (cut, &(from, to)) in cuts.iter().zip(gaps) {
                let seconds = *cut as f32 / SECOND as f32;
                assert!(from < seconds && seconds < to, "cut at {seconds} s");
            }
        }
    }

    /// The test recordings twice over, half a second apart, as
    /// `tests/ultra.rs` hears them: 69 s.
    #[test]
    fn a_minute_is_cut_in_its_pauses() {
        let mut gaps = Vec::new();
        let mut at = 0.0;
        for spoken in [1.5, 4.8, 4.8, 4.2, 4.8, 11.7].repeat(2) {
            at += spoken;
            gaps.push((at, at + 0.5));
            at += 0.5;
        }
        let audio = with_gaps(at, &gaps);
        for cut in cuts(&audio) {
            let seconds = cut as f32 / SECOND as f32;
            let quiet = gaps
                .iter()
                .any(|&(from, to)| from < seconds && seconds < to);
            assert!(quiet, "cut at {seconds} s, outside the pauses {gaps:?}");
        }
    }

    /// With no pause, the cut is at the middle of the quietest 400 ms, or,
    /// all alike, as late as it may be.
    #[test]
    fn speech_with_no_pause_is_cut_where_it_is_quietest() {
        let mut audio = speech(20 * SECOND, 0.3, &mut 2);
        let quieter = 11 * SECOND - 200 * SECOND / 1000;
        audio[quieter..quieter + 400 * SECOND / 1000]
            .iter_mut()
            .for_each(|s| *s *= 0.5);
        assert_eq!(cuts(&audio), [11 * SECOND]);
        let level = vec![0.3; 50 * SECOND];
        let cuts = cuts(&level);
        assert_eq!(cuts.len(), 3, "{cuts:?}");
        assert_eq!(cuts[0], CUT_TO / CUT_FRAME * CUT_FRAME);
    }
}
