//! Live mode: the microphone stays open, and each turn you say is typed
//! into the window in front as it starts, callbox's own passed over, and
//! sent with Return there, brought back if another window has come to the
//! front by then (see `session`).
//! A double tap of the key, the menu bar's switch or `callbox live` turn
//! it on; a double tap, Esc, the switch, `callbox live off`, 5 minutes
//! without a turn or the screen locking turn it off, each with its own
//! cue.
//!
//! Holding the key pauses it, for a word with someone in the room: a turn
//! being said is sent, as a tap sends it, and nothing heard from the key
//! going down until it comes up starts a turn, joins one or moves the
//! room's floor. Live mode stays on, the microphone open, and the 5
//! minutes start again as the key comes up.
//!
//! Between turns only the level is heard (`Onset`): a turn starts once
//! speech has run over the room's floor for `ONSET`, and the recogniser
//! hears it from `PREROLL` before then, so its first syllable is kept.
//! It ends as a tapped dictation does (`turn`), a second later, as
//! nothing takes back a turn sent too soon, and a short one that answers
//! no agent as words with no mark do (`SHORT`); one that gives no word
//! within `CONFIRM` was a noise, and is dropped, and while that noise
//! goes on, only speech louder than it by `OVER` starts a turn, until
//! one gives a word.
//!
//! On speakers the microphone is deaf while say speaks and `ECHO` after
//! (`Duplex`), so an agent is never heard as you, but for the
//! microphone's voice detection (`audio::vad`), which cancels say's echo:
//! talking over say starts a turn and stops it. In headphones, speech
//! starting stops it. say is held only while a turn is said, so agents
//! speak between turns.

use crate::audio::speech::{FRAME, Floor, level_db};
use crate::audio::{Recorded, cue};
use crate::engine::SAMPLE_RATE;
use crate::turn::{self, Ending, Verdict};
use anyhow::Result;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The audio kept before a turn's start.
pub const PREROLL: Duration = Duration::from_secs(1);
/// Speech over the floor this long starts a turn.
pub const ONSET: Duration = Duration::from_millis(200);
/// Frames a run of speech may skip, as between syllables.
const GAP: usize = 2;
/// How long after say stops the microphone stays deaf on speakers.
pub const ECHO: Duration = Duration::from_millis(300);
/// Live mode ends itself after this long without a turn.
pub const IDLE: Duration = Duration::from_secs(5 * 60);
/// What each pause a turn waits for is longer by than a tap's.
pub const GRACE: Duration = Duration::from_secs(1);
/// A turn of this many words or fewer that answers no agent, as a lone
/// "Okay." or "So.", may open a thought still being gathered, so it
/// waits as words with no mark do.
pub const SHORT: usize = 3;
/// A turn with no word this long after it started was no speech.
pub const CONFIRM: Duration = Duration::from_secs(3);
/// How often the screen is checked for a lock, and the output for
/// headphones.
pub const CHECK: Duration = Duration::from_secs(1);
/// How much louder than a noise that started a turn with no word speech
/// must be.
const OVER: f32 = 6.0;
/// How fast that noise, gone quieter, is let go of, a frame: 3 dB a
/// second, as the floor rises.
const FALL: f32 = 0.06;

/// How long a pause ends a turn judged so, `answers` if an agent spoke
/// before it: nothing takes back one sent too soon, so it waits `GRACE`
/// longer than a tapped dictation unless its words and voice both say it
/// ended at the first look, and a short one that answers no agent as
/// words with no mark do. A voice doubted then, but sure once heard again,
/// is doubted no more: of people's finished turns it doubted, that ends 2
/// in 3 after 2 s, not 6, for 1 in 10 of the unfinished
/// (`tests/turn_eval.rs`).
pub fn wait(v: &Verdict, answers: bool) -> Duration {
    let sure = |p: Option<f32>| p.is_some_and(|p| p >= turn::CERTAIN);
    let wait = if sure(v.again) {
        turn::FINISHED
    } else {
        v.wait
    };
    if v.words <= SHORT && !answers {
        wait.max(turn::UNMARKED) + GRACE
    } else if v.ending == Ending::Finished && sure(v.finished) {
        wait
    } else {
        wait + GRACE
    }
}

/// Speech starting, told from the room by its level, 20 ms at a time.
#[derive(Debug, Default)]
pub struct Onset {
    floor: Floor,
    part: Vec<f32>,
    /// Frames of speech in the run so far, and frames since the last.
    run: usize,
    gap: usize,
    /// A noise that started a turn with no word, in dBFS: music, a fan
    /// that rises and falls, the room's chatter.
    noise: Option<f32>,
    /// The level it was ignored at: it follows no frame above this, or
    /// your own voice would raise it.
    cap: f32,
}

impl Onset {
    /// A turn started by a noise at `db` dBFS gave no word: speech is
    /// what is louder than it by `OVER`, while it goes on.
    pub fn ignore(&mut self, db: f32) {
        let noise = self.noise.map_or(db, |noise| noise.max(db));
        self.noise = Some(noise);
        self.cap = noise;
    }

    /// Forget the noise ignored: you are heard over it.
    pub fn clear_noise(&mut self) {
        self.noise = None;
    }

    /// Hear `samples`: whether speech has now run for `ONSET`.
    pub fn push(&mut self, mut samples: &[f32]) -> bool {
        let onset = frames(ONSET);
        let mut started = false;
        while !samples.is_empty() {
            let take = samples.len().min(FRAME - self.part.len());
            self.part.extend_from_slice(&samples[..take]);
            samples = &samples[take..];
            if self.part.len() < FRAME {
                break;
            }
            let level = self.floor.level(&self.part);
            // Its own chime, as it begins, is no speech.
            let speech =
                !cue::sounding(&self.part) && self.over_noise(level_db(&self.part)) && level.speech;
            if speech {
                self.run += 1;
                self.gap = 0;
            } else {
                self.gap += 1;
                if self.gap > GAP {
                    self.run = 0;
                }
            }
            self.part.clear();
            started |= self.run >= onset;
        }
        started
    }

    /// Start counting again, the room's floor kept.
    pub fn reset(&mut self) {
        self.part.clear();
        self.run = 0;
        self.gap = 0;
    }

    /// Whether a frame at `db` is louder by `OVER` than the noise ignored,
    /// if any. The noise follows the frames that are not, held at the
    /// loudest up to the level ignored and falling `FALL` a frame, and is
    /// forgotten once under the floor: it stopped.
    fn over_noise(&mut self, db: f32) -> bool {
        let Some(noise) = self.noise else {
            return true;
        };
        if db > noise + OVER {
            return true;
        }
        let noise = db.min(self.cap).max(noise - FALL);
        self.noise = self
            .floor
            .db()
            .is_some_and(|floor| noise > floor)
            .then_some(noise);
        false
    }
}

fn frames(span: Duration) -> usize {
    samples(span) / FRAME
}

fn samples(span: Duration) -> usize {
    (span.as_secs_f64() * f64::from(SAMPLE_RATE)) as usize
}

/// Split off the last `after` of `samples`.
pub fn split(samples: &mut Vec<f32>, after: Duration) -> Vec<f32> {
    let at = samples.len().saturating_sub(self::samples(after));
    samples.split_off(at)
}

/// The last `PREROLL` heard.
#[derive(Debug)]
pub struct Ring {
    samples: VecDeque<f32>,
}

impl Default for Ring {
    fn default() -> Self {
        Ring {
            samples: VecDeque::with_capacity(samples(PREROLL)),
        }
    }
}

impl Ring {
    pub fn push(&mut self, samples: &[f32]) {
        self.samples.extend(samples);
        let over = self.samples.len().saturating_sub(self::samples(PREROLL));
        self.samples.drain(..over);
    }

    /// What it holds, oldest first, and empty after.
    pub fn take(&mut self) -> Vec<f32> {
        self.samples.drain(..).collect()
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }
}

/// Half duplex: whether the microphone is deaf, as say speaks out loud.
#[derive(Debug, Default)]
pub struct Duplex {
    /// Deaf until then, `ECHO` after say last spoke.
    until: Option<Instant>,
}

impl Duplex {
    /// Deaf at `now`, with say `speaking` or not, through headphones or
    /// not: in headphones never, on speakers while it speaks and `ECHO`
    /// after.
    pub fn deaf(&mut self, now: Instant, speaking: bool, headphones: bool) -> bool {
        if headphones {
            self.until = None;
            return false;
        }
        if speaking {
            self.until = Some(now + ECHO);
            return true;
        }
        self.until.is_some_and(|until| now < until)
    }
}

/// The audio of the turn being said, handed on from live mode's open
/// microphone as each tick takes it: a turn's recording.
#[derive(Clone, Default)]
pub struct Relay(Arc<Mutex<Vec<f32>>>);

impl Relay {
    pub fn push(&self, samples: &[f32]) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(samples);
    }

    fn drain(&self) -> Vec<f32> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Recorded for Relay {
    fn take_new(&mut self) -> Result<Vec<f32>> {
        Ok(self.drain())
    }

    /// What was handed on and not taken: the microphone itself stays open.
    fn stop(self: Box<Self>) -> Result<Vec<f32>> {
        Ok(self.drain())
    }

    fn cancel(self: Box<Self>) {}
}

/// Whether the screen is locked, as the window server says: an
/// undocumented key of a documented dictionary, so a missing one is no
/// lock.
#[cfg(target_os = "macos")]
pub fn locked() -> bool {
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
    use core_foundation::string::CFString;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGSessionCopyCurrentDictionary() -> CFDictionaryRef;
    }
    // SAFETY: a copy we own, or null outside a login session.
    let session = unsafe { CGSessionCopyCurrentDictionary() };
    if session.is_null() {
        return false;
    }
    // SAFETY: non-null, and ours to release.
    let session: CFDictionary<CFString, CFType> =
        unsafe { CFDictionary::wrap_under_create_rule(session) };
    session
        .find(CFString::from_static_string("CGSSessionScreenIsLocked"))
        .and_then(|value| value.downcast::<CFBoolean>())
        .is_some_and(bool::from)
}

/// Elsewhere a lock is not seen.
#[cfg(not(target_os = "macos"))]
pub fn locked() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::cue::Cue;
    use crate::audio::speech::tests::noise;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// Fed 80 ms at a time, as a tick takes it: whether it started.
    fn started(onset: &mut Onset, audio: &[f32]) -> bool {
        let mut started = false;
        for piece in audio.chunks(1280) {
            started |= onset.push(piece);
        }
        started
    }

    #[test]
    fn a_turn_is_sent_sooner_the_surer_its_words_and_voice() {
        let said = |ending, words, finished, again| Verdict {
            ending,
            words,
            finished,
            again,
            wait: turn::wait(ending, finished),
        };
        use Ending::*;
        for (verdict, answers, want) in [
            (said(Finished, 9, Some(0.9), None), true, 1),
            (said(Finished, 9, Some(0.6), None), true, 2),
            (said(Finished, 9, None, None), true, 2),
            (said(Finished, 9, Some(0.1), None), true, 6),
            (said(Finished, 9, Some(0.1), Some(0.7)), true, 6),
            (said(Finished, 9, Some(0.1), Some(0.8)), true, 2),
            (said(Finished, 1, Some(0.1), Some(0.8)), false, 4),
            (said(Finished, 1, Some(0.9), None), false, 4),
            (said(Finished, 1, Some(0.9), None), true, 1),
            (said(Unmarked, 9, Some(0.9), None), true, 4),
            (said(Open, 9, Some(0.9), None), true, 9),
        ] {
            assert_eq!(wait(&verdict, answers), ms(want * 1000), "{verdict}");
        }
    }

    #[test]
    fn speech_over_the_room_for_200_ms_starts_a_turn() {
        let mut seed = 1;
        let mut onset = Onset::default();
        assert!(
            !started(&mut onset, &noise(2000, -60.0, &mut seed)),
            "the room"
        );
        assert!(
            !started(&mut onset, &noise(100, -20.0, &mut seed)),
            "100 ms"
        );
        assert!(!started(&mut onset, &noise(500, -60.0, &mut seed)));
        assert!(started(&mut onset, &noise(240, -20.0, &mut seed)), "240 ms");
    }

    /// A click or a cough of a frame or two is no speech, however many.
    #[test]
    fn clicks_start_no_turn() {
        let mut seed = 2;
        let mut onset = Onset::default();
        started(&mut onset, &noise(1000, -60.0, &mut seed));
        for _ in 0..10 {
            let mut click = noise(40, -20.0, &mut seed);
            click.extend(noise(200, -60.0, &mut seed));
            assert!(!started(&mut onset, &click));
        }
    }

    /// Syllables with short gaps between them run on.
    #[test]
    fn syllables_run_on() {
        let mut seed = 3;
        let mut onset = Onset::default();
        started(&mut onset, &noise(1000, -60.0, &mut seed));
        let mut speech = Vec::new();
        for _ in 0..3 {
            speech.extend(noise(80, -20.0, &mut seed));
            speech.extend(noise(40, -60.0, &mut seed));
        }
        assert!(started(&mut onset, &speech));
    }

    /// Live mode's own chime, which the microphone hears as it begins,
    /// and the others, start no turn.
    #[test]
    fn a_cue_starts_no_turn() {
        let mut seed = 5;
        let mut onset = Onset::default();
        started(&mut onset, &noise(1000, -60.0, &mut seed));
        for cue in Cue::ALL {
            let mut audio = noise(500, -60.0, &mut seed);
            for (s, c) in audio.iter_mut().zip(cue.heard()) {
                *s += c;
            }
            assert!(!started(&mut onset, &audio), "{cue:?}");
        }
    }

    /// Music or a room's chatter: loud for 160 ms, quiet for 40, which
    /// rises over the room's floor as speech does.
    fn babble(ms: usize, db: f32, seed: &mut u32) -> Vec<f32> {
        let mut audio = Vec::new();
        while audio.len() < samples(Duration::from_millis(ms as u64)) {
            audio.extend(noise(160, db, seed));
            audio.extend(noise(40, -60.0, seed));
        }
        audio
    }

    /// A noise that started a turn with no word starts no more, while it
    /// goes on, but speech louder than it does.
    #[test]
    fn a_noise_that_gave_no_word_starts_no_more_turns() {
        let mut seed = 6;
        let mut onset = Onset::default();
        started(&mut onset, &noise(1000, -60.0, &mut seed));
        assert!(started(&mut onset, &babble(400, -30.0, &mut seed)));
        onset.reset();
        onset.ignore(-30.0);
        assert!(
            !started(&mut onset, &babble(10_000, -30.0, &mut seed)),
            "the noise again"
        );
        assert!(
            !started(&mut onset, &babble(2000, -27.0, &mut seed)),
            "the noise a little louder"
        );
        assert!(
            started(&mut onset, &noise(300, -18.0, &mut seed)),
            "speech over it"
        );
    }

    /// Once the noise stops, it fades from what speech must be louder
    /// than: speech as loud as it was starts a turn again.
    #[test]
    fn a_noise_that_stops_is_forgotten() {
        let mut seed = 7;
        let mut onset = Onset::default();
        started(&mut onset, &noise(1000, -60.0, &mut seed));
        onset.ignore(-30.0);
        assert!(!started(&mut onset, &noise(300, -30.0, &mut seed)));
        started(&mut onset, &noise(1000, -60.0, &mut seed));
        assert!(
            !started(&mut onset, &noise(300, -29.0, &mut seed)),
            "a second after"
        );
        started(&mut onset, &noise(5000, -60.0, &mut seed));
        assert!(
            started(&mut onset, &noise(300, -30.0, &mut seed)),
            "6 s after"
        );
        started(&mut onset, &noise(10_000, -60.0, &mut seed));
        assert_eq!(onset.noise, None);
    }

    /// Speech rising through the margin over a noise ignored never raises
    /// what it must be louder than.
    #[test]
    fn speech_never_raises_the_noise_ignored() {
        let mut seed = 8;
        let mut onset = Onset::default();
        started(&mut onset, &noise(1000, -60.0, &mut seed));
        onset.ignore(-50.0);
        assert!(!started(&mut onset, &noise(200, -45.0, &mut seed)));
        assert!(
            started(&mut onset, &noise(300, -43.0, &mut seed)),
            "speech over it"
        );
    }

    /// Speech growing louder from within the margin starts a turn.
    #[test]
    fn speech_growing_louder_than_the_noise_starts_a_turn() {
        let mut seed = 9;
        let mut onset = Onset::default();
        started(&mut onset, &noise(1000, -60.0, &mut seed));
        onset.ignore(-50.0);
        let mut speech = Vec::new();
        for db in [-45.0, -40.0, -35.0] {
            speech.extend(noise(200, db, &mut seed));
        }
        assert!(started(&mut onset, &speech));
    }

    /// A steady noise stays ignored while it goes on.
    #[test]
    fn a_steady_noise_stays_ignored() {
        let mut seed = 10;
        let mut onset = Onset::default();
        started(&mut onset, &noise(1000, -60.0, &mut seed));
        onset.ignore(-50.0);
        assert!(!started(&mut onset, &noise(10_000, -50.0, &mut seed)));
    }

    #[test]
    fn a_noise_cleared_holds_nothing_back() {
        let mut seed = 11;
        let mut onset = Onset::default();
        started(&mut onset, &noise(1000, -60.0, &mut seed));
        onset.ignore(-30.0);
        onset.clear_noise();
        assert!(started(&mut onset, &noise(300, -30.0, &mut seed)));
    }

    #[test]
    fn a_reset_starts_counting_again() {
        let mut seed = 4;
        let mut onset = Onset::default();
        started(&mut onset, &noise(1000, -60.0, &mut seed));
        started(&mut onset, &noise(160, -20.0, &mut seed));
        onset.reset();
        assert!(!started(&mut onset, &noise(100, -20.0, &mut seed)));
    }

    #[test]
    fn the_ring_keeps_the_last_second() {
        let mut ring = Ring::default();
        let second = samples(PREROLL);
        ring.push(&vec![1.0; second]);
        ring.push(&[2.0, 3.0]);
        let kept = ring.take();
        assert_eq!(kept.len(), second);
        assert_eq!(kept[second - 3..], [1.0, 2.0, 3.0]);
        assert!(ring.take().is_empty());
    }

    /// On speakers the microphone is deaf while say speaks and 300 ms
    /// after; in headphones never.
    #[test]
    fn on_speakers_say_is_never_heard_as_you() {
        let t0 = Instant::now();
        let mut duplex = Duplex::default();
        assert!(!duplex.deaf(t0, false, false));
        assert!(duplex.deaf(t0 + ms(100), true, false));
        assert!(duplex.deaf(t0 + ms(300), false, false));
        assert!(duplex.deaf(t0 + ms(399), false, false));
        assert!(!duplex.deaf(t0 + ms(400), false, false));
        assert!(!duplex.deaf(t0 + ms(500), true, true), "in headphones");
        assert!(!duplex.deaf(t0 + ms(510), false, false));
    }

    #[test]
    fn a_relay_hands_on_what_it_was_given_once() {
        let relay = Relay::default();
        let mut taken: Box<dyn Recorded> = Box::new(relay.clone());
        relay.push(&[1.0, 2.0]);
        assert_eq!(taken.take_new().unwrap(), [1.0, 2.0]);
        assert!(taken.take_new().unwrap().is_empty());
        relay.push(&[3.0]);
        assert_eq!(taken.stop().unwrap(), [3.0]);
    }
}
