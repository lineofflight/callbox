//! Parakeet TDT v3, streamed: NeMo's greedy token-and-duration decoder over
//! a backend that encodes a window and decides one step, fed by the
//! windower, as FluidAudio's `TdtDecoderV3` runs it (Apache-2.0,
//! <https://github.com/FluidInference/FluidAudio>).
//!
//! v3 has no streaming export: each step encodes the 15 s window ending at
//! the audio heard and decodes only its new frames, holding back a right
//! context that the next step hears again with more audio after it. The
//! prediction network's state, the last token and the frames a duration
//! overshot the range by carry from one step to the next.
//!
//! What FluidAudio adds on top is not ported: vocabulary boosting, the
//! language filter, the English blocklist and the top-k it needs, the
//! recovery ladder for a window decoded to nothing (#909), the per-chunk
//! token cap, and a second token on one frame forced a frame on.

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

/// Where the prediction network stands: the last token emitted, `BLANK`
/// before the first, and its state before `last` was fed to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub last: i32,
    pub state: State,
}

impl Network {
    pub fn new() -> Network {
        Network {
            last: BLANK,
            state: State::zero(),
        }
    }
}

impl Default for Network {
    fn default() -> Self {
        Network::new()
    }
}

/// Decode `frames` of `encoded`, starting `carry` frames in, and return the
/// tokens emitted, the frames the last duration went past the range, and
/// where the network then stands. A blank advances at least a frame and
/// leaves the network be; a token advances by its duration, and a frame
/// that has taken `MAX_SYMBOLS_PER_FRAME` tokens is left. `last_chunk`
/// ends the dictation with the flush.
pub fn decode<B: Backend>(
    backend: &mut B,
    encoded: &Encoded,
    frames: Range<usize>,
    carry: usize,
    network: Network,
    last_chunk: bool,
) -> Result<(Vec<i32>, usize, Network)> {
    let Network {
        mut last,
        mut state,
    } = network;
    let mut tokens = Vec::new();
    let mut column = vec![0.0; encoded.dim];
    let mut t = frames.start + carry;
    let mut symbols = 0;
    while t < frames.end {
        encoded.frame(t, &mut column);
        let decision = backend.joint(&column, last, &state)?;
        if decision.token == BLANK {
            t += decision.duration.max(1);
            symbols = 0;
            continue;
        }
        tokens.push(decision.token);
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
    let carry = t - frames.end;

    if last_chunk && frames.end > 0 {
        let end = frames.end;
        let mut blanks = 0;
        for step in 0..FLUSH_STEPS {
            if blanks >= FLUSH_BLANKS {
                break;
            }
            let frame = if step % 3 == 2 {
                end.saturating_sub(2)
            } else {
                end - 1
            };
            encoded.frame(frame, &mut column);
            let decision = backend.joint(&column, last, &state)?;
            if decision.token == BLANK {
                blanks += 1;
            } else {
                blanks = 0;
                tokens.push(decision.token);
                (last, state) = (decision.token, decision.state);
            }
        }
    }
    Ok((tokens, carry, Network { last, state }))
}

/// A streaming recogniser over `B`: the windower, the audio still in reach
/// of a window, and the decoder's place.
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
    network: Network,
    /// Frames the last duration jumped past the frames decoded.
    carry: usize,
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
            network: Network::new(),
            carry: 0,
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

    /// Encode one window and decode its new frames into `text`; the last
    /// is flushed even when it brings no new frame.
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
        let frames = match self.windower.decode_range(heard, plan) {
            Some(frames) => frames,
            None if last => heard..heard,
            None => return Ok(()),
        };
        let network = std::mem::take(&mut self.network);
        let (tokens, carry, network) = decode(
            &mut self.backend,
            &encoded,
            frames,
            self.carry,
            network,
            last,
        )?;
        (self.carry, self.network) = (carry, network);
        for token in tokens {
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
        self.network = Network::new();
        self.carry = 0;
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

    /// A backend that replays scripted decisions, a blank of one frame once
    /// the script runs out, and records the frame and last token of each.
    /// With `overcount` its encoder reports a frame more than the audio
    /// fills, as v3's does when the audio ends on a frame's edge.
    #[derive(Default)]
    struct Fake {
        script: VecDeque<(i32, usize)>,
        asked: Vec<(usize, i32)>,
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
            self.asked.iter().map(|&(frame, _)| frame).collect()
        }
    }

    impl Backend for Fake {
        fn name(&self) -> &'static str {
            "fake"
        }

        /// One value a frame, the window's first sample in it.
        fn encode(&mut self, window: &[f32], valid: usize) -> Result<Encoded> {
            let frames = window.len() / FRAME_SAMPLES;
            Ok(Encoded {
                data: (0..frames).map(|f| window[f * FRAME_SAMPLES]).collect(),
                dim: 1,
                frames,
                valid: (valid.div_ceil(FRAME_SAMPLES) + usize::from(self.overcount)).min(frames),
            })
        }

        /// Each frame holds its own index, so the frame asked is its value;
        /// the state counts the tokens fed to the network.
        fn joint(&mut self, frame: &[f32], last: i32, state: &State) -> Result<Decision> {
            self.asked.push((frame[0] as usize, last));
            let (token, duration) = self.script.pop_front().unwrap_or((BLANK, 1));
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
        let (tokens, carry, _) =
            decode(&mut fake, &frames(6), 0..6, 0, Network::new(), false).unwrap();
        assert_eq!(tokens, [7]);
        assert_eq!(fake.frames(), [0, 2, 3]);
        assert_eq!(carry, 0);
    }

    #[test]
    fn the_overshoot_carries_into_the_next_window() {
        let mut fake = Fake::new(&[(BLANK, 1), (BLANK, 1), (BLANK, 1), (5, 3)]);
        let (_, carry, network) =
            decode(&mut fake, &frames(8), 0..4, 0, Network::new(), false).unwrap();
        assert_eq!(carry, 2);
        fake.asked.clear();
        decode(&mut fake, &frames(8), 4..8, carry, network, false).unwrap();
        assert_eq!(fake.asked[0], (6, 5), "frame 6, after the 5");
    }

    #[test]
    fn ten_tokens_on_one_frame_force_a_step() {
        let mut fake = Fake::new(&[(5, 0); 11]);
        let (tokens, ..) = decode(&mut fake, &frames(2), 0..2, 0, Network::new(), false).unwrap();
        assert_eq!(tokens.len(), 11);
        assert_eq!(fake.frames()[..11], [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn the_state_advances_only_on_a_token() {
        let mut fake = Fake::new(&[(BLANK, 1), (BLANK, 1), (4, 1)]);
        let (_, _, network) =
            decode(&mut fake, &frames(3), 0..3, 0, Network::new(), false).unwrap();
        assert_eq!(network.state.h[0], 1.0);
        assert_eq!(network.last, 4);
    }

    #[test]
    fn the_last_window_is_flushed_until_five_blanks() {
        // Two blanks take the loop to the end; the flush then asks the last
        // two frames, finds a 6, and stops at the fifth blank in a row.
        let mut script = vec![(BLANK, 1), (BLANK, 1), (BLANK, 1), (6, 1)];
        script.extend([(BLANK, 1); 5]);
        script.push((8, 1));
        let mut fake = Fake::new(&script);
        let (tokens, ..) = decode(&mut fake, &frames(2), 0..2, 0, Network::new(), true).unwrap();
        assert_eq!(tokens, [6]);
        assert_eq!(fake.frames()[2..], [1, 1, 0, 1, 1, 0, 1]);
    }

    #[test]
    fn the_flush_stops_after_ten_decisions() {
        let mut fake = Fake::new(&[(BLANK, 1), (3, 1), (4, 1), (3, 1), (4, 1), (3, 1)].repeat(3));
        decode(&mut fake, &frames(1), 0..1, 0, Network::new(), true).unwrap();
        assert_eq!(fake.asked.len(), 1 + 10);
    }

    /// A dictation of `frames` frames whose every sample holds its frame's
    /// index, so the fake's encoder hears where each frame falls.
    fn numbered(frames: usize) -> Vec<f32> {
        (0..frames * FRAME_SAMPLES)
            .map(|i| (i / FRAME_SAMPLES) as f32)
            .collect()
    }

    #[test]
    fn every_frame_of_a_dictation_is_asked_once_then_the_end_flushed() {
        let layout = Layout::v3(12, 6);
        let mut tdt = Tdt::new(Fake::default(), Vec::new(), layout);
        for n in [1, 5, 18, 19, 30, 187, 400] {
            for piece in [1280, 1000, 16_000] {
                tdt.backend.asked.clear();
                transcribe(&mut tdt, &numbered(n), piece).unwrap();
                let mut expected: Vec<usize> = (0..n).collect();
                expected.extend([n - 1, n - 1, n.saturating_sub(2), n - 1, n - 1]);
                assert_eq!(
                    tdt.backend.frames(),
                    expected,
                    "{n} frames, pieces of {piece}"
                );
                assert_eq!(
                    tdt.backend.asked[0].1, BLANK,
                    "each dictation starts afresh"
                );
            }
        }
    }

    #[test]
    fn a_frame_the_encoder_counts_past_the_audio_is_not_decoded() {
        let layout = Layout::v3(12, 0);
        let fake = Fake {
            overcount: true,
            ..Fake::default()
        };
        let mut tdt = Tdt::new(fake, Vec::new(), layout);
        transcribe(&mut tdt, &numbered(40), 1280).unwrap();
        let frames = tdt.backend.frames();
        assert_eq!(frames[..40], (0..40).collect::<Vec<_>>());
    }

    #[test]
    fn the_audio_kept_stays_within_a_window() {
        let layout = Layout::v3(12, 6);
        let mut tdt = Tdt::new(Fake::default(), Vec::new(), layout);
        for piece in numbered(1000).chunks(1000) {
            tdt.push(piece).unwrap();
            assert!(tdt.kept() < layout.window_samples() + layout.chunk * FRAME_SAMPLES);
        }
    }
}
