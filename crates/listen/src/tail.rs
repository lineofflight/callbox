//! How long a stopped dictation records on past the key: its tail. People
//! let go while still saying the last word, so every dictation records on
//! for `BASE`, and while speech still runs into its end, on until speech
//! stops, up to `LONGEST`. After Hex's release tail (MIT,
//! <https://github.com/anomalyco/hex>).
//!
//! A frame is speech by its level (`audio::speech`), unless most of it is
//! at the stop sound's pitch: the stop sound plays as the key comes up, and
//! a laptop's microphone hears it, but it never grows the tail, however
//! late the speakers and the microphone hand it on. A key's click is too
//! short to.
//!
//! The release is placed in the audio by count: the samples taken when the
//! key came up, and as many more as the time since that take holds. The
//! microphone hands audio over late, so some of the audio after that place
//! was said before the key came up: the tail is measured from no later
//! than the release, and a word said up to it is heard.

use crate::audio::cue::Cue;
use crate::audio::speech::{FRAME, Floor, share};
use crate::engine::SAMPLE_RATE;
use std::time::Duration;

/// Every stopped dictation records on this long.
pub const BASE: Duration = Duration::from_millis(300);
/// And while speech runs on past `BASE`, until it stops, at most this long:
/// on synthetic clips with the key up 800 ms before speech ends, it lost
/// next to no word, where 600 ms lost about a fifth of what `BASE` alone
/// did.
pub const LONGEST: Duration = Duration::from_millis(800);
/// Frames of speech, 100 ms, that count as still talking.
const TALKING: usize = 5;
/// Frames a run of speech may skip, 40 ms, as between syllables.
const GAP: usize = 2;
/// Frames without speech in a row that end a tail grown, 160 ms.
const QUIET: usize = 8;
/// A frame with more than this share of its energy at the stop sound's
/// pitch is the stop sound.
const NOTE: f32 = 0.5;

/// A dictation's audio, told speech or not a frame at a time as it comes,
/// and where the key came up in it.
#[derive(Debug, Default)]
pub struct Tail {
    floor: Floor,
    /// Samples short of a frame.
    part: Vec<f32>,
    /// Samples heard.
    heard: usize,
    /// Each whole frame heard: speech or not.
    speech: Vec<bool>,
    /// The sample the key came up at.
    release: Option<usize>,
}

impl Tail {
    /// Hear the next samples of the dictation.
    pub fn push(&mut self, mut samples: &[f32]) {
        self.heard += samples.len();
        while !samples.is_empty() {
            let take = samples.len().min(FRAME - self.part.len());
            self.part.extend_from_slice(&samples[..take]);
            samples = &samples[take..];
            if self.part.len() == FRAME {
                let speech = self.floor.level(&self.part).speech
                    && share(&self.part, Cue::Stop.pitch(), SAMPLE_RATE) <= NOTE;
                self.speech.push(speech);
                self.part.clear();
            }
        }
    }

    /// The key came up `late` after the audio last pushed was taken.
    pub fn stop(&mut self, late: Duration) {
        self.release = Some(self.heard + samples(late));
    }

    /// The tail has passed, `waited` after the key came up: the base tail
    /// is heard or due, and no speech ran into its end; or speech that did
    /// has stopped; or the longest tail is heard or due.
    pub fn over(&self, waited: Duration) -> bool {
        let Some(release) = self.release else {
            return false;
        };
        let heard = self.speech.len();
        let through = |tail: Duration| (release + samples(tail)) / FRAME;
        if waited >= LONGEST || heard >= through(LONGEST) {
            return true;
        }
        if waited < BASE && heard < through(BASE) {
            return false;
        }
        // Speech runs into the base tail's end: its last frame is at most
        // `GAP` short of it.
        let end = through(BASE).min(heard);
        let from = end.saturating_sub(GAP + 1);
        if !(from..end).any(|frame| self.speech[frame] && self.run(frame)) {
            return true;
        }
        let mut quiet = 0;
        for &speech in &self.speech[from..heard] {
            quiet = if speech { 0 } else { quiet + 1 };
            if quiet == QUIET {
                return true;
            }
        }
        false
    }

    /// The speech up to `frame` is a run of `TALKING` frames or more,
    /// skipping `GAP` at most at a time.
    fn run(&self, frame: usize) -> bool {
        let (mut speech, mut gap) = (0, 0);
        for &is in self.speech[..=frame].iter().rev() {
            if is {
                speech += 1;
                gap = 0;
                if speech >= TALKING {
                    return true;
                }
            } else {
                gap += 1;
                if gap > GAP {
                    return false;
                }
            }
        }
        false
    }
}

/// `time` in samples.
fn samples(time: Duration) -> usize {
    (time.as_secs_f64() * f64::from(SAMPLE_RATE)) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::speech::tests::noise;

    /// 80 ms, as the session takes it.
    const PIECE: usize = SAMPLE_RATE as usize * 80 / 1000;

    fn samples(ms: usize) -> usize {
        SAMPLE_RATE as usize * ms / 1000
    }

    /// The room, at -60 dBFS.
    fn room(ms: usize, seed: &mut u32) -> Vec<f32> {
        noise(ms, -60.0, seed)
    }

    /// Speech of `ms`: syllables of up to 200 ms at -20 dBFS, 40 ms of
    /// the room between them.
    fn speech(ms: usize, seed: &mut u32) -> Vec<f32> {
        let mut audio = Vec::new();
        let mut left = ms;
        while left > 0 {
            let syllable = left.min(200);
            audio.extend(noise(syllable, -20.0, seed));
            left -= syllable;
            let gap = left.min(40);
            audio.extend(room(gap, seed));
            left -= gap;
        }
        audio
    }

    /// A second of the room and speech, then the key comes up: what came
    /// before the release.
    fn dictation(seed: &mut u32) -> Vec<f32> {
        let mut audio = room(1000, seed);
        audio.extend(speech(1400, seed));
        audio
    }

    /// `before` heard, the key up, then `after` and the room past it, 80
    /// ms at a time as each tick takes it, until the tail is over: how
    /// long it recorded on.
    fn tail(before: &[f32], after: &[f32]) -> Duration {
        let mut seed = 99;
        let mut after = after.to_vec();
        after.extend(room(3000, &mut seed));
        let mut tail = Tail::default();
        for piece in before.chunks(PIECE) {
            tail.push(piece);
        }
        tail.stop(Duration::ZERO);
        let mut fed = 0;
        loop {
            let waited = Duration::from_secs_f64(fed as f64 / f64::from(SAMPLE_RATE));
            if tail.over(waited) {
                return waited;
            }
            assert!(waited < Duration::from_secs(2), "the tail never ended");
            tail.push(&after[fed..fed + PIECE]);
            fed += PIECE;
        }
    }

    /// The tick that ends a tail at `at` comes within a piece of it.
    fn about(took: Duration, at: Duration) -> bool {
        took >= at && took < at + Duration::from_millis(80)
    }

    #[test]
    fn a_release_in_silence_records_the_base_tail() {
        let mut seed = 1;
        let mut before = dictation(&mut seed);
        before.extend(room(500, &mut seed));
        let took = tail(&before, &[]);
        assert!(about(took, BASE), "{took:?}");
    }

    #[test]
    fn a_word_that_ends_inside_the_base_tail_records_no_more() {
        let mut seed = 2;
        let before = dictation(&mut seed);
        for ms in [0, 100, 200] {
            let took = tail(&before, &speech(ms, &mut seed));
            assert!(about(took, BASE), "{ms} ms: {took:?}");
        }
    }

    #[test]
    fn speech_past_the_base_tail_grows_it_until_quiet() {
        let mut seed = 3;
        let before = dictation(&mut seed);
        for ms in [400, 500] {
            let took = tail(&before, &speech(ms, &mut seed));
            let quiet = Duration::from_millis(ms as u64 + 160);
            assert!(about(took, quiet), "{ms} ms: {took:?}");
        }
    }

    #[test]
    fn a_tail_grows_to_the_longest_at_most() {
        let mut seed = 4;
        let before = dictation(&mut seed);
        let took = tail(&before, &speech(3000, &mut seed));
        assert!(about(took, LONGEST), "{took:?}");
    }

    /// A key's click as the base tail ends, as when the next key is hit.
    #[test]
    fn a_click_does_not_grow_the_tail() {
        let mut seed = 5;
        let mut before = dictation(&mut seed);
        before.extend(room(500, &mut seed));
        let mut after = room(240, &mut seed);
        after.extend(noise(40, -15.0, &mut seed));
        let took = tail(&before, &after);
        assert!(about(took, BASE), "{took:?}");
    }

    /// The stop sound, loud, as the key comes up, after the speakers come
    /// back up, or later still.
    #[test]
    fn the_stop_sound_does_not_grow_the_tail() {
        let sound = Cue::Stop.heard();
        for (late, db) in [(0, -15.0), (100, -15.0), (200, -15.0), (100, -35.0)] {
            let mut seed = 6;
            let mut before = dictation(&mut seed);
            before.extend(room(500, &mut seed));
            let mut after = room(late + 1000, &mut seed);
            let gain = 10f32.powf(db / 20.0) / 0.13;
            for (s, c) in after[samples(late)..].iter_mut().zip(&sound) {
                *s += gain * c;
            }
            let took = tail(&before, &after);
            assert!(about(took, BASE), "{late} ms late at {db} dB: {took:?}");
        }
    }

    /// Speech under the stop sound, going on past the base tail.
    #[test]
    fn speech_heard_over_the_stop_sound_grows_the_tail() {
        let mut seed = 7;
        let before = dictation(&mut seed);
        let mut after = speech(450, &mut seed);
        for (s, c) in after[samples(100)..].iter_mut().zip(Cue::Stop.heard()) {
            *s += c / 0.13 * 0.03;
        }
        let took = tail(&before, &after);
        assert!(took > BASE + Duration::from_millis(80), "{took:?}");
    }

    /// The microphone hands over nothing more: the tail ends by the clock,
    /// at the base tail if speech had stopped, or the longest.
    #[test]
    fn a_microphone_that_stalls_ends_the_tail_by_the_clock() {
        let mut seed = 8;
        let mut quiet = Tail::default();
        let mut audio = dictation(&mut seed);
        audio.extend(room(500, &mut seed));
        quiet.push(&audio);
        quiet.stop(Duration::ZERO);
        assert!(!quiet.over(BASE - Duration::from_millis(1)));
        assert!(quiet.over(BASE));

        let mut talking = Tail::default();
        talking.push(&dictation(&mut seed));
        talking.stop(Duration::ZERO);
        assert!(!talking.over(BASE));
        assert!(!talking.over(LONGEST - Duration::from_millis(1)));
        assert!(talking.over(LONGEST));
    }

    /// The key came up after the last take: the release is that much
    /// further on, and so is the end of the base tail.
    #[test]
    fn the_release_is_placed_by_the_time_since_the_last_take() {
        let mut seed = 9;
        let mut audio = dictation(&mut seed);
        audio.extend(room(500, &mut seed));
        let mut tail = Tail::default();
        tail.push(&audio);
        tail.stop(Duration::from_millis(60));
        tail.push(&room(300, &mut seed));
        assert!(!tail.over(Duration::from_millis(250)), "short of the tail");
        tail.push(&room(60, &mut seed));
        assert!(tail.over(Duration::from_millis(250)));
    }

    /// Before the key comes up, there is no tail to be over.
    #[test]
    fn nothing_is_over_before_the_release() {
        let mut seed = 10;
        let mut tail = Tail::default();
        tail.push(&dictation(&mut seed));
        assert!(!tail.over(Duration::from_secs(10)));
    }
}
