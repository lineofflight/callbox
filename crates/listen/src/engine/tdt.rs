//! Parakeet TDT v3, streamed: NeMo's greedy token-and-duration decoder over
//! a backend that encodes a window and decides one step, fed by the
//! windower, as FluidAudio's `TdtDecoderV3` and `AsrManager` run it
//! (Apache-2.0, <https://github.com/FluidInference/FluidAudio>).
//!
//! v3 has no streaming export: each step encodes the 15 s window ending at
//! the audio heard and decodes all of it again from a fresh prediction
//! network, as FluidAudio decodes every streaming window (its issues #855
//! and #897): carried into the next window, the network's state goes quiet
//! after a sentence's last word and loses the rest. Of each decode, the
//! words before the right context held back are typed, once whole, past
//! the last word typed; nothing else carries from one step to the next.
//!
//! What FluidAudio adds on top is not ported: vocabulary boosting, the
//! language filter, the English blocklist and the top-k it needs, the
//! recovery ladder for a window decoded to nothing (#909), the per-chunk
//! token cap, a second token on one frame forced a frame on, and retiring
//! a word already given, which listen has typed.

use super::Recognizer;
use super::window::{FRAME_SAMPLES, Layout, Plan, Windower};
use anyhow::{Context, Result};
use std::ops::Range;

/// The blank token, one past v3's 8,192 pieces.
pub const BLANK: i32 = 8192;
/// The frames each of the duration head's bins advances.
pub const DURATIONS: [usize; 5] = [0, 1, 2, 3, 4];
/// Tokens on one frame before it is left whatever the model says.
pub const MAX_SYMBOLS_PER_FRAME: usize = 10;
/// The prediction network's LSTM: layers, and values in each.
pub const LAYERS: usize = 2;
pub const HIDDEN: usize = 640;

/// The end of a dictation looks again at its last two frames, for words
/// said right at the end, until this many blanks in a row or this many
/// decisions in all; FluidAudio's last-chunk flush.
const FLUSH_BLANKS: usize = 5;
const FLUSH_STEPS: usize = 10;

/// How far apart, in frames, two decodes may place the same word: twice
/// FluidAudio's emission jitter between windows.
const TOLERANCE: usize = 10;

/// The encoder's output for one window.
pub struct Encoded {
    /// Row-major `[dim, frames]`.
    pub data: Vec<f32>,
    pub dim: usize,
    pub frames: usize,
    /// The frames that hold audio; the rest are padding.
    pub valid: usize,
}

impl Encoded {
    /// Frame `t`, gathered from its column.
    fn frame(&self, t: usize, into: &mut [f32]) {
        for (d, x) in into.iter_mut().enumerate() {
            *x = self.data[d * self.frames + t];
        }
    }
}

/// The prediction network's LSTM state, `[LAYERS, 1, HIDDEN]` each.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub h: Vec<f32>,
    pub c: Vec<f32>,
}

impl State {
    pub fn zero() -> State {
        State {
            h: vec![0.0; LAYERS * HIDDEN],
            c: vec![0.0; LAYERS * HIDDEN],
        }
    }
}

/// One step: the token for a frame, blank or not, the frames it advances,
/// and the network's state after the last token was fed to it.
pub struct Decision {
    pub token: i32,
    pub duration: usize,
    pub state: State,
}

/// What runs the model: Core ML on a Mac, ONNX Runtime elsewhere.
pub trait Backend: Send {
    /// How it runs, for the log.
    fn name(&self) -> &'static str;

    /// Encode `window`, of which the first `valid` samples are audio and the
    /// rest silence; the backend pads it on to the model's input.
    fn encode(&mut self, window: &[f32], valid: usize) -> Result<Encoded>;

    /// Feed `last` through the prediction network from `state`, and decide
    /// the token and its duration for `frame`. A backend may cache the
    /// network's output for a repeated `(last, state)`, as a blank leaves
    /// both as they were.
    fn joint(&mut self, frame: &[f32], last: i32, state: &State) -> Result<Decision>;
}

/// Decode `frames` of `encoded` from a fresh prediction network, `BLANK`
/// and a zero state, and return each token with the frame it was emitted
/// at. A blank advances at least a frame and leaves the network be; a
/// token advances by its duration, and a frame that has taken
/// `MAX_SYMBOLS_PER_FRAME` tokens is left. `last_chunk` ends the dictation
/// with the flush.
pub fn decode<B: Backend>(
    backend: &mut B,
    encoded: &Encoded,
    frames: Range<usize>,
    last_chunk: bool,
) -> Result<Vec<(i32, usize)>> {
    let (mut last, mut state) = (BLANK, State::zero());
    let mut tokens = Vec::new();
    let mut column = vec![0.0; encoded.dim];
    let mut t = frames.start;
    let mut symbols = 0;
    while t < frames.end {
        encoded.frame(t, &mut column);
        let decision = backend.joint(&column, last, &state)?;
        if decision.token == BLANK {
            t += decision.duration.max(1);
            symbols = 0;
            continue;
        }
        tokens.push((decision.token, t));
        (last, state) = (decision.token, decision.state);
        symbols += 1;
        if decision.duration > 0 {
            t += decision.duration;
            symbols = 0;
        } else if symbols >= MAX_SYMBOLS_PER_FRAME {
            t += 1;
            symbols = 0;
        }
    }

    if last_chunk && frames.end > frames.start {
        let end = frames.end;
        let mut blanks = 0;
        for step in 0..FLUSH_STEPS {
            if blanks >= FLUSH_BLANKS {
                break;
            }
            let frame = if step % 3 == 2 {
                end.saturating_sub(2).max(frames.start)
            } else {
                end - 1
            };
            encoded.frame(frame, &mut column);
            let decision = backend.joint(&column, last, &state)?;
            if decision.token == BLANK {
                blanks += 1;
            } else {
                blanks = 0;
                tokens.push((decision.token, frame));
                (last, state) = (decision.token, decision.state);
            }
        }
    }
    Ok(tokens)
}

/// The last word typed: what it says, lower case and without punctuation,
/// and the frames, in the dictation, of its first and last tokens.
#[derive(Clone, Debug, PartialEq)]
struct Typed {
    core: String,
    start: usize,
    end: usize,
}

/// Whether `piece` begins a word: SentencePiece's `▁`, read as a space.
fn starts_word(piece: &str) -> bool {
    piece.starts_with(' ')
}

/// What a word's pieces say, for telling two readings of it apart: lower
/// case, without the spaces and punctuation at its edges.
fn core(pieces: &[&str]) -> String {
    pieces
        .concat()
        .to_lowercase()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_string()
}

/// Of a window's `tokens`, with their frames in the dictation, the ones to
/// type now and the last word typed after them. Typed are the words
/// before `boundary`, each once the next has begun (all of them with
/// `last`), that come after `typed`: the same word read again within
/// `TOLERANCE` frames of it, or failing that, past its last frame.
fn seam(
    tokens: &[(i32, usize)],
    pieces: &[String],
    typed: Option<&Typed>,
    boundary: usize,
    last: bool,
) -> (Range<usize>, Option<Typed>) {
    let piece = |i: usize| -> &str { pieces.get(tokens[i].0 as usize).map_or("", String::as_str) };
    let before = tokens.partition_point(|&(_, frame)| frame < boundary);
    let end = if last {
        tokens.len()
    } else {
        (0..=before)
            .rev()
            .find(|&i| i < tokens.len() && starts_word(piece(i)))
            .unwrap_or(0)
    };
    // The words of tokens[..end], a word beginning at each `▁`.
    let mut words: Vec<Range<usize>> = Vec::new();
    for i in 0..end {
        match words.last_mut() {
            Some(word) if !starts_word(piece(i)) => word.end = i + 1,
            _ => words.push(i..i + 1),
        }
    }
    let said = |word: &Range<usize>| core(&word.clone().map(piece).collect::<Vec<_>>());
    let from = match typed {
        None => 0,
        Some(typed) => words
            .iter()
            .enumerate()
            .filter(|(_, w)| tokens[w.start].1.abs_diff(typed.start) <= TOLERANCE)
            .filter(|(_, w)| said(w) == typed.core)
            .min_by_key(|(_, w)| tokens[w.start].1.abs_diff(typed.start))
            .map(|(k, _)| k + 1)
            .unwrap_or_else(|| {
                words
                    .iter()
                    .position(|w| tokens[w.start].1 > typed.end)
                    .unwrap_or(words.len())
            }),
    };
    let Some(newest) = words.get(from..).and_then(<[_]>::last) else {
        return (end..end, typed.cloned());
    };
    let typed = Typed {
        core: said(newest),
        start: tokens[newest.start].1,
        end: tokens[newest.end - 1].1,
    };
    (words[from].start..end, Some(typed))
}

/// A streaming recogniser over `B`: the windower, the audio still in reach
/// of a window, and the last word typed.
pub struct Tdt<B: Backend> {
    backend: B,
    pieces: Vec<String>,
    layout: Layout,
    windower: Windower,
    /// Audio heard and still in reach of a window; `samples[0]` is sample
    /// `start` of the dictation.
    samples: Vec<f32>,
    start: usize,
    window: Vec<f32>,
    typed: Option<Typed>,
}

impl<B: Backend> Tdt<B> {
    /// `pieces` are the vocabulary by id, `▁` already a space.
    pub fn new(backend: B, pieces: Vec<String>, layout: Layout) -> Tdt<B> {
        Tdt {
            backend,
            pieces,
            layout,
            windower: Windower::new(layout),
            samples: Vec::new(),
            start: 0,
            window: vec![0.0; layout.window_samples()],
            typed: None,
        }
    }

    /// The samples kept, which stay within a window of the end.
    pub fn kept(&self) -> usize {
        self.samples.len()
    }

    /// Run every step the audio heard allows, or, with `last`, all the rest.
    fn hear(&mut self, last: bool) -> Result<String> {
        let mut text = String::new();
        let total = self.start + self.samples.len();
        while let Some(plan) = self.windower.next(total, last) {
            self.step(&plan, last && plan.end == total, &mut text)?;
            // Drop the audio no later window reaches.
            let keep = self
                .windower
                .consumed()
                .saturating_sub(self.layout.window_samples());
            if keep > self.start {
                let drop = (keep - self.start).min(self.samples.len());
                self.samples.drain(..drop);
                self.start += drop;
            }
        }
        Ok(text)
    }

    /// Encode one window, decode all of it, and add to `text` what it says
    /// past what is typed; the last is decoded even when it brings no new
    /// frame.
    fn step(&mut self, plan: &Plan, last: bool, text: &mut String) -> Result<()> {
        let from = plan
            .start
            .checked_sub(self.start)
            .context("a streaming window starts before the audio kept")?;
        let valid = plan.end - plan.start;
        self.window.fill(0.0);
        self.window[..valid].copy_from_slice(&self.samples[from..from + valid]);
        let encoded = self.backend.encode(&self.window, valid)?;
        // The encoder counts a frame more than the audio fills when it ends
        // on a frame's edge, the mel spectrogram's last, centred window;
        // FluidAudio stops at the audio's own frames, and so does this.
        let heard = encoded.valid.min(valid.div_ceil(FRAME_SAMPLES));
        let boundary = match self.windower.decode_range(heard, plan) {
            Some(frames) => plan.start_frame + frames.end,
            None if last => plan.start_frame + heard,
            None => return Ok(()),
        };
        let tokens: Vec<(i32, usize)> = decode(&mut self.backend, &encoded, 0..heard, last)?
            .into_iter()
            .map(|(token, frame)| (token, plan.start_frame + frame))
            .collect();
        let (new, typed) = seam(&tokens, &self.pieces, self.typed.as_ref(), boundary, last);
        self.typed = typed;
        for &(token, _) in &tokens[new] {
            if let Some(piece) = self.pieces.get(token as usize) {
                text.push_str(piece);
            }
        }
        Ok(())
    }
}

impl<B: Backend> Recognizer for Tdt<B> {
    fn name(&self) -> &'static str {
        self.backend.name()
    }

    fn reset(&mut self) {
        self.samples.clear();
        self.start = 0;
        self.windower.reset();
        self.typed = None;
    }

    fn push(&mut self, samples: &[f32]) -> Result<String> {
        self.samples.extend_from_slice(samples);
        self.hear(false)
    }

    fn finish(&mut self) -> Result<String> {
        let text = self.hear(true);
        self.reset();
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::transcribe;
    use std::collections::VecDeque;

    /// A backend that replays scripted decisions and records the frame,
    /// last token and state of each it is asked for. Once the script runs
    /// out it says each frame's own index as a word, once: a blank of one
    /// frame for a frame no later than the last word said. With
    /// `overcount` its encoder reports a frame more than the audio fills,
    /// as v3's does when the audio ends on a frame's edge.
    #[derive(Default)]
    struct Fake {
        script: VecDeque<(i32, usize)>,
        asked: Vec<(usize, i32, f32)>,
        overcount: bool,
    }

    impl Fake {
        fn new(script: &[(i32, usize)]) -> Fake {
            Fake {
                script: script.iter().copied().collect(),
                ..Fake::default()
            }
        }

        fn frames(&self) -> Vec<usize> {
            self.asked.iter().map(|&(frame, ..)| frame).collect()
        }
    }

    impl Backend for Fake {
        fn name(&self) -> &'static str {
            "fake"
        }

        /// One value a frame, the window's first sample in it.
        fn encode(&mut self, window: &[f32], valid: usize) -> Result<Encoded> {
            let frames = window.len() / FRAME_SAMPLES;
            let valid = valid.div_ceil(FRAME_SAMPLES) + usize::from(self.overcount);
            Ok(Encoded {
                data: (0..frames).map(|f| window[f * FRAME_SAMPLES]).collect(),
                dim: 1,
                frames,
                valid: valid.min(frames),
            })
        }

        /// The state counts the tokens fed to the network.
        fn joint(&mut self, frame: &[f32], last: i32, state: &State) -> Result<Decision> {
            self.asked.push((frame[0] as usize, last, state.h[0]));
            let said = frame[0] as i32;
            let (token, duration) =
                self.script
                    .pop_front()
                    .unwrap_or(if last == BLANK || said > last {
                        (said, 1)
                    } else {
                        (BLANK, 1)
                    });
            Ok(Decision {
                token,
                duration,
                state: State {
                    h: vec![state.h[0] + 1.0],
                    c: vec![0.0],
                },
            })
        }
    }

    /// `n` frames, each holding its own index.
    fn frames(n: usize) -> Encoded {
        Encoded {
            data: (0..n).map(|t| t as f32).collect(),
            dim: 1,
            frames: n,
            valid: n,
        }
    }

    #[test]
    fn a_token_advances_by_its_duration_and_a_blank_by_at_least_one() {
        let mut fake = Fake::new(&[(7, 2), (BLANK, 0), (BLANK, 3), (9, 1)]);
        let tokens = decode(&mut fake, &frames(6), 0..6, false).unwrap();
        assert_eq!(tokens, [(7, 0)]);
        assert_eq!(fake.frames(), [0, 2, 3]);
    }

    #[test]
    fn ten_tokens_on_one_frame_force_a_step() {
        let mut fake = Fake::new(&[(5, 0); 11]);
        let tokens = decode(&mut fake, &frames(2), 0..2, false).unwrap();
        assert_eq!(tokens.len(), 11);
        assert_eq!(fake.frames()[..11], [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn the_state_advances_only_on_a_token() {
        let mut fake = Fake::new(&[(BLANK, 1), (BLANK, 1), (4, 1), (BLANK, 1)]);
        decode(&mut fake, &frames(4), 0..4, false).unwrap();
        assert_eq!(fake.asked[1], (1, BLANK, 0.0));
        assert_eq!(fake.asked[3], (3, 4, 1.0), "after the 4, its state");
    }

    #[test]
    fn each_window_starts_from_a_fresh_network() {
        let mut fake = Fake::new(&[(4, 1), (5, 1)]);
        decode(&mut fake, &frames(2), 0..2, false).unwrap();
        decode(&mut fake, &frames(2), 0..2, false).unwrap();
        assert_eq!(fake.asked[2], (0, BLANK, 0.0));
    }

    #[test]
    fn the_last_window_is_flushed_until_five_blanks() {
        // Two blanks take the loop to the end; the flush then asks the last
        // two frames, finds a 6, and stops at the fifth blank in a row.
        let mut script = vec![(BLANK, 1), (BLANK, 1), (BLANK, 1), (6, 1)];
        script.extend([(BLANK, 1); 5]);
        script.push((8, 1));
        let mut fake = Fake::new(&script);
        let tokens = decode(&mut fake, &frames(2), 0..2, true).unwrap();
        assert_eq!(tokens, [(6, 1)]);
        assert_eq!(fake.frames()[2..], [1, 1, 0, 1, 1, 0, 1]);
    }

    #[test]
    fn the_flush_stops_after_ten_decisions() {
        let mut fake = Fake::new(&[(BLANK, 1), (3, 1), (4, 1), (3, 1), (4, 1), (3, 1)].repeat(3));
        decode(&mut fake, &frames(1), 0..1, true).unwrap();
        assert_eq!(fake.asked.len(), 1 + 10);
    }

    /// A vocabulary of words `w0`, `w1`, ... and two pieces that continue
    /// a word: `ing` and `.`.
    fn vocabulary() -> Vec<String> {
        let mut pieces: Vec<String> = (0..1000).map(|i| format!(" w{i}")).collect();
        pieces.extend(["ing".to_string(), ".".to_string()]);
        pieces
    }
    const ING: i32 = 1000;
    const DOT: i32 = 1001;

    /// The tokens `seam` chose, as text.
    fn typed(tokens: &[(i32, usize)], chosen: Range<usize>) -> String {
        let pieces = vocabulary();
        tokens[chosen]
            .iter()
            .map(|&(t, _)| pieces[t as usize].as_str())
            .collect()
    }

    #[test]
    fn a_word_is_typed_once_the_next_has_begun() {
        let pieces = vocabulary();
        // Nothing follows w2ing yet: it may go on, so it waits.
        let tokens = [(1, 10), (2, 14), (ING, 15)];
        let (chosen, last) = seam(&tokens, &pieces, None, 16, false);
        assert_eq!(typed(&tokens, chosen), " w1");
        assert_eq!(last.unwrap().core, "w1");
        // The last window types everything.
        let (chosen, _) = seam(&tokens, &pieces, None, 16, true);
        assert_eq!(typed(&tokens, chosen), " w1 w2ing");
        // A word begun past the boundary ends the one before it, but is
        // not typed itself.
        let tokens = [(1, 10), (2, 14), (ING, 15), (3, 20)];
        let (chosen, _) = seam(&tokens, &pieces, None, 16, false);
        assert_eq!(typed(&tokens, chosen), " w1 w2ing");
    }

    #[test]
    fn a_window_read_again_types_only_what_follows_the_last_word_typed() {
        let pieces = vocabulary();
        let first = [(1, 10), (2, 14), (DOT, 15), (3, 20)];
        let (_, last) = seam(&first, &pieces, None, 21, false);
        assert_eq!(last.as_ref().unwrap().core, "w2");
        // Read again two frames later, without the full stop, and with a
        // word the first reading missed.
        let again = [(1, 11), (2, 16), (5, 18), (3, 21), (4, 25), (6, 30)];
        let (chosen, last) = seam(&again, &pieces, last.as_ref(), 28, false);
        assert_eq!(typed(&again, chosen), " w5 w3 w4");
        assert_eq!(last.unwrap().start, 25);
    }

    #[test]
    fn a_word_said_again_later_is_typed_again() {
        let pieces = vocabulary();
        let typed_so_far = Typed {
            core: "w2".into(),
            start: 14,
            end: 14,
        };
        let tokens = [(1, 10), (2, 14), (2, 40), (3, 45)];
        let (chosen, _) = seam(&tokens, &pieces, Some(&typed_so_far), 50, false);
        assert_eq!(typed(&tokens, chosen), " w2");
    }

    #[test]
    fn a_reading_that_disagrees_types_what_comes_after_the_last_word() {
        let pieces = vocabulary();
        let typed_so_far = Typed {
            core: "w2".into(),
            start: 14,
            end: 15,
        };
        // w2 is read as w7 now: nothing to align on, so the words after its
        // last frame are typed and w7 is not.
        let tokens = [(1, 10), (7, 14), (3, 20), (4, 24)];
        let (chosen, _) = seam(&tokens, &pieces, Some(&typed_so_far), 30, false);
        assert_eq!(typed(&tokens, chosen), " w3");
    }

    /// A dictation of `frames` frames whose every sample holds its frame's
    /// index, so the fake's encoder hears where each frame falls, and says
    /// each frame's index as a word.
    fn numbered(frames: usize) -> Vec<f32> {
        (0..frames * FRAME_SAMPLES)
            .map(|i| (i / FRAME_SAMPLES) as f32)
            .collect()
    }

    fn spoken(frames: usize) -> String {
        (0..frames).map(|i| format!(" w{i}")).collect()
    }

    #[test]
    fn every_word_of_a_dictation_is_typed_once_and_in_order() {
        for layout in [Layout::v3(12, 12), Layout::v3(12, 0), Layout::v3(6, 6)] {
            let mut tdt = Tdt::new(Fake::default(), vocabulary(), layout);
            for n in [1, 5, 18, 19, 30, 187, 400] {
                for piece in [1280, 1000, 16_000] {
                    let text = transcribe(&mut tdt, &numbered(n), piece).unwrap();
                    assert_eq!(text, spoken(n), "{layout:?}, {n} frames, pieces of {piece}");
                }
            }
        }
    }

    #[test]
    fn a_frame_the_encoder_counts_past_the_audio_is_not_decoded() {
        let fake = Fake {
            overcount: true,
            ..Fake::default()
        };
        let mut tdt = Tdt::new(fake, vocabulary(), Layout::v3(12, 0));
        let text = transcribe(&mut tdt, &numbered(40), 1280).unwrap();
        assert_eq!(text, spoken(40));
    }

    #[test]
    fn the_audio_kept_stays_within_a_window() {
        let layout = Layout::v3(12, 6);
        let mut tdt = Tdt::new(Fake::default(), vocabulary(), layout);
        for piece in numbered(1000).chunks(1000) {
            tdt.push(piece).unwrap();
            assert!(tdt.kept() < layout.window_samples() + layout.chunk * FRAME_SAMPLES);
        }
    }
}
