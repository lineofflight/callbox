//! How long a stopped dictation records on past the key: its tail. People
//! let go while still saying the last word, so every dictation records on
//! for `BASE`, and while speech still runs into its end, on until speech
//! stops, up to `LONGEST`. After Hex's release tail (MIT,
//! <https://github.com/anomalyco/hex>).
//!
//! A frame is speech by its level (`audio::speech`), unless most of it is
//! at either sound's pitch: the stop sound plays as the key comes up, and
//! a laptop's microphone hears it, but it never grows the tail, however
//! late the speakers and the microphone hand it on; nor does the start
//! sound, which a microphone quick to open hears. A key's click is too
//! short to.
//!
//! The same frames say whether the dictation heard speech at all
//! (`spoken`): a run of it as long as a word's, over the quietest frame
//! heard, so a word the microphone opens on counts too. On the room alone,
//! under a second of it, Parakeet Unified often hears a word, "Okay." or
//! "Yeah.".
//!
//! The release is placed in the audio by count: the samples taken when the
//! key came up, and as many more as the time since that take holds. The
//! microphone hands audio over late, so some of the audio after that place
//! was said before the key came up: the tail is measured from no later
//! than the release, and a word said up to it is heard.

use crate::audio::cue;
use crate::audio::speech::{self, FRAME, Floor, level_db};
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
    /// Each whole frame's level in dBFS, or none for either sound's.
    levels: Vec<Option<f32>>,
    /// The quietest of them, the room's.
    room: Option<f32>,
    /// A run of speech has been heard.
    spoken: bool,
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
                let note = cue::sounding(&self.part);
                let speech = self.floor.level(&self.part).speech && !note;
                self.speech.push(speech);
                let db = (!note).then(|| level_db(&self.part));
                if let Some(db) = db {
                    self.room = Some(self.room.map_or(db, |room| room.min(db)));
                }
                self.levels.push(db);
                self.part.clear();
            }
        }
        self.spoken = self.spoken || self.heard_speech();
    }

    /// Speech has been heard: a run of it as long as a word's, which the
    /// room, a click or either sound never is.
    pub fn spoken(&self) -> bool {
        self.spoken
    }

    /// A run of `TALKING` frames or more, skipping `GAP` at most at a
    /// time, that are speech over the quietest frame heard, not the floor
    /// as it went: that starts at the first frame, so a word the
    /// microphone opened on would be no speech.
    fn heard_speech(&self) -> bool {
        let Some(room) = self.room else {
            return false;
        };
        let (mut run, mut gap) = (0, 0);
        for db in &self.levels {
            if db.is_some_and(|db| speech::speech(db, room)) {
                run += 1;
                gap = 0;
                if run >= TALKING {
                    return true;
                }
            } else {
                gap += 1;
                if gap > GAP {
                    run = 0;
                }
            }
        }
        false
    }

    /// How long it has been quiet since speech, a run as long as a
    /// word's, and the frame that speech ended on: none before any. A
    /// click or a breath is no speech, and leaves the pause be.
    pub fn quiet(&self) -> Option<(usize, Duration)> {
        let end = (0..self.speech.len())
            .rev()
            .find(|&frame| self.speech[frame] && self.run(frame))?;
        let after = (self.speech.len() - end - 1) * FRAME;
        Some((
            end,
            Duration::from_secs_f64(after as f64 / f64::from(SAMPLE_RATE)),
        ))
    }

    /// Whole frames heard.
    pub fn frames(&self) -> usize {
        self.speech.len()
    }

    /// How long the frames heard after the first `at` last.
    pub fn since(&self, at: usize) -> Duration {
        let after = self.speech.len().saturating_sub(at) * FRAME;
        Duration::from_secs_f64(after as f64 / f64::from(SAMPLE_RATE))
    }

    /// How loud the audio heard mostly was, in dBFS: its middle frame's
    /// level, so a noise that went on through it, not a cough or a chair
    /// scraping, either sound left out; none before a frame.
    pub fn level(&self) -> Option<f32> {
        let mut levels: Vec<f32> = self.levels.iter().flatten().copied().collect();
        levels.sort_by(f32::total_cmp);
        levels.get(levels.len().saturating_sub(1) / 2).copied()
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
    use crate::audio::cue::Cue;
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

    /// Within a frame or two: speech fades into the room over one.
    fn near(took: Duration, ms: u64) -> bool {
        took.abs_diff(Duration::from_millis(ms)) <= Duration::from_millis(40)
    }

    /// The pause since speech is measured on the audio, from the end of
    /// a word's worth of it: a click is no speech.
    #[test]
    fn the_quiet_since_speech_is_heard_in_the_audio() {
        let mut seed = 5;
        let mut tail = Tail::default();
        tail.push(&room(1000, &mut seed));
        assert_eq!(tail.quiet(), None, "the room alone");
        tail.push(&speech(1400, &mut seed));
        let (end, quiet) = tail.quiet().unwrap();
        assert!(near(quiet, 0), "{quiet:?}");
        tail.push(&room(1500, &mut seed));
        let (pause, quiet) = tail.quiet().unwrap();
        assert_eq!(pause, end);
        assert!(near(quiet, 1500), "{quiet:?}");
        tail.push(&noise(40, -30.0, &mut seed));
        tail.push(&room(500, &mut seed));
        let (pause, quiet) = tail.quiet().unwrap();
        assert_eq!(pause, end, "a click");
        assert!(near(quiet, 2040), "{quiet:?}");
        tail.push(&speech(400, &mut seed));
        tail.push(&room(200, &mut seed));
        let (pause, quiet) = tail.quiet().unwrap();
        assert!(pause > end, "speech again");
        assert!(near(quiet, 200), "{quiet:?}");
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

    /// `audio` heard 80 ms at a time: whether it held speech.
    fn spoken(audio: &[f32]) -> bool {
        let mut tail = Tail::default();
        for piece in audio.chunks(PIECE) {
            tail.push(piece);
        }
        tail.spoken()
    }

    /// `sound` added into `audio` from `ms` in, times `gain`.
    fn mix(audio: &mut [f32], sound: &[f32], ms: usize, gain: f32) {
        for (s, x) in audio[samples(ms)..].iter_mut().zip(sound) {
            *s += gain * x;
        }
    }

    /// The recording `name`, from where its speech begins, its loudest 20
    /// ms at `db` dBFS.
    fn word(name: &str, db: f32) -> Vec<f32> {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let word = crate::engine::read_wav(&fixtures.join(format!("{name}.wav"))).unwrap();
        let rms: Vec<f32> = word
            .chunks(FRAME)
            .map(|f| (f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32).sqrt())
            .collect();
        let loudest = rms.iter().copied().fold(0.0, f32::max);
        let onset = rms.iter().position(|&r| r > 0.02 * loudest).unwrap() * FRAME;
        let gain = 10f32.powf(db / 20.0) / loudest;
        word[onset..].iter().map(|s| s * gain).collect()
    }

    /// A word said quietly, its loudest 20 ms at -40 dBFS, over a room at
    /// -65: speech, after the room, or from the first frame, as when the
    /// microphone opens on it.
    #[test]
    fn a_word_said_quietly_is_speech() {
        for name in ["yes", "no", "okay", "short"] {
            let word = word(name, -40.0);
            let ms = word.len() * 1000 / SAMPLE_RATE as usize;
            for at in [100, 0] {
                let mut seed = 11;
                let mut audio = noise(at + ms + 300, -65.0, &mut seed);
                mix(&mut audio, &word, at, 1.0);
                assert!(spoken(&audio), "{name}, {at} ms in");
            }
        }
    }

    /// What a press held 0.75 s with nothing said records once the
    /// microphone is open: the room, the start sound's end, a key's click,
    /// the stop sound, or the microphone settling as it opens. No speech.
    #[test]
    fn the_room_and_what_sounds_in_it_is_no_speech() {
        let mut seed = 12;
        for db in [-75.0, -65.0, -45.0] {
            assert!(!spoken(&noise(600, db, &mut seed)), "the room at {db} dBFS");
        }
        let room = noise(600, -65.0, &mut seed);
        for ms in [0, 50] {
            let mut start = room.clone();
            mix(&mut start, &Cue::Start.heard(), ms, 1.0);
            assert!(!spoken(&start), "the start sound {ms} ms in");
        }
        for gain in [1.0, 0.1] {
            let mut stop = room.clone();
            mix(&mut stop, &Cue::Stop.heard(), 250, gain);
            assert!(!spoken(&stop), "the stop sound at {gain}x");
        }
        let mut click = room.clone();
        let burst = noise(15, -15.0, &mut seed);
        let decay = |(i, s): (usize, &f32)| s * (-(i as f32) / samples(3) as f32).exp();
        let burst: Vec<f32> = burst.iter().enumerate().map(decay).collect();
        mix(&mut click, &burst, 250, 1.0);
        mix(&mut click, &burst, 290, 0.5);
        mix(&mut click, &Cue::Stop.heard(), 350, 0.3);
        assert!(!spoken(&click), "a key's click and the stop sound");
        let mut settling = room.clone();
        for (i, s) in settling.iter_mut().enumerate() {
            *s += 0.05 * (-(i as f32) / samples(30) as f32).exp();
        }
        assert!(!spoken(&settling), "the microphone settling");
    }

    /// How loud the audio mostly was: the room's level through a cough,
    /// a noise's that went on through it, and either sound left out.
    #[test]
    fn how_loud_the_audio_mostly_was() {
        let mut seed = 14;
        let mut tail = Tail::default();
        assert_eq!(tail.level(), None);
        tail.push(&room(1000, &mut seed));
        tail.push(&noise(400, -20.0, &mut seed));
        tail.push(&room(1600, &mut seed));
        let cough = tail.level().unwrap();
        assert!((cough - -60.0).abs() < 2.0, "a cough: {cough}");
        tail.push(&noise(3000, -30.0, &mut seed));
        let mut chimed = noise(500, -30.0, &mut seed);
        mix(&mut chimed, &Cue::LiveOn.heard(), 0, 1.0);
        tail.push(&chimed);
        let noisy = tail.level().unwrap();
        assert!((noisy - -30.0).abs() < 2.0, "a noise: {noisy}");
        assert_eq!(tail.frames(), 325);
        assert_eq!(tail.since(275), Duration::from_secs(1));
    }

    /// Speech after the room, as when a dictation starts before the first
    /// word, and so on to the end.
    #[test]
    fn speech_once_heard_stays_heard() {
        let mut seed = 13;
        let mut tail = Tail::default();
        tail.push(&room(1000, &mut seed));
        assert!(!tail.spoken());
        tail.push(&speech(300, &mut seed));
        assert!(tail.spoken());
        tail.push(&room(3000, &mut seed));
        assert!(tail.spoken());
    }
}
