//! Long pauses cut short before the recogniser hears them. Parakeet
//! Unified hears 5.6 s back, and after a pause of the room of about 5 s or
//! more it drops the first word or so said next; v3 now and then past 14.
//! So each pause is heard for its first `HEAD`, in which the words before
//! it are heard out, and its last `END`, just before speech starts again;
//! the rest is never heard. Over 36 pairs of synthetic sentences, pauses
//! of 6 to 30 s lost 62 to 68 of 978 words whole in English, and 2 cut
//! short, as a pause of 1.5 s does.
//!
//! Only the strict kind of quiet is cut (`audio::speech`), and 60 ms in a
//! row that are not are heard, with the end before them: speech a little
//! over the room is not cut, and a frame of the room's own noise a little
//! louder than the rest, or a click, is not heard. Only speech, 100 ms of
//! it, starts a pause's head again: a breath or a chair in a pause is
//! heard, and the pause goes on, where before 2 of them in 6 s had it
//! heard whole. After Hex's stream (MIT,
//! <https://github.com/anomalyco/hex>), which ends a pause on one frame.

use crate::audio::speech::{FRAME, Floor};
use crate::engine::{Recognizer, SAMPLE_RATE};
use crate::vocabulary::Vocabulary;
use anyhow::Result;
use std::collections::VecDeque;

/// Of a pause, the start heard: longer than a step of either recogniser and
/// the context it waits for, so the words before it are typed during it.
pub const HEAD: usize = SAMPLE_RATE as usize * 5 / 2;
/// And the end heard, before speech starts again.
pub const END: usize = SAMPLE_RATE as usize * 3 / 10;
/// Frames in a row not quiet, 60 ms, that are heard.
const ENDS: usize = 3;
/// Frames of speech among them, 100 ms, that end the pause.
const SPOKEN: usize = 5;

/// A recogniser that hears long pauses cut to their ends.
pub struct Pauses {
    inner: Box<dyn Recognizer>,
    floor: Floor,
    /// Samples short of a frame.
    part: Vec<f32>,
    /// Samples of the pause so far that were quiet.
    pause: usize,
    /// Frames in a row not quiet.
    loud: usize,
    /// Frames of speech among them.
    spoken: usize,
    /// Samples since speech, and of them those heard, for the log.
    since: usize,
    heard: usize,
    /// The newest quiet past the head, heard if speech starts again.
    end: VecDeque<f32>,
}

impl Pauses {
    pub fn new(inner: Box<dyn Recognizer>) -> Pauses {
        Pauses {
            inner,
            floor: Floor::default(),
            part: Vec::with_capacity(FRAME),
            pause: 0,
            loud: 0,
            spoken: 0,
            since: 0,
            heard: 0,
            end: VecDeque::with_capacity(END),
        }
    }

    /// What of `samples` is to be heard.
    fn cut(&mut self, mut samples: &[f32]) -> Vec<f32> {
        let mut kept = Vec::with_capacity(samples.len() + self.end.len());
        while !samples.is_empty() {
            let take = samples.len().min(FRAME - self.part.len());
            self.part.extend_from_slice(&samples[..take]);
            samples = &samples[take..];
            if self.part.len() < FRAME {
                break;
            }
            let level = self.floor.level(&self.part);
            if level.quiet {
                self.loud = 0;
                self.spoken = 0;
            } else {
                self.loud += 1;
                self.spoken += usize::from(level.speech);
            }
            self.since += FRAME;
            if self.spoken >= SPOKEN {
                self.spoke();
            }
            if self.loud >= ENDS {
                self.heard += self.end.len() + FRAME;
                kept.extend(self.end.drain(..));
                kept.append(&mut self.part);
                continue;
            }
            self.pause += FRAME;
            if self.pause <= HEAD {
                self.heard += FRAME;
                kept.append(&mut self.part);
                continue;
            }
            // The end kept, and the frames that may be speech starting.
            self.end.extend(self.part.drain(..));
            let over = self.end.len().saturating_sub(END + self.loud * FRAME);
            self.end.drain(..over);
        }
        kept
    }

    /// Speech again: a pause of over 2 s is logged, in seconds, and the
    /// room's level, never what was said.
    fn spoke(&mut self) {
        if self.since > SAMPLE_RATE as usize * 2 {
            let s = |n: usize| n as f32 / SAMPLE_RATE as f32;
            tracing::info!(
                "{:.1} s without speech heard as {:.1} s, {:.1} s of it quiet, the room at {:.0} dBFS",
                s(self.since),
                s(self.heard),
                s(self.pause),
                self.floor.db().unwrap_or(f32::NAN)
            );
        }
        self.pause = 0;
        self.since = 0;
        self.heard = 0;
    }

    fn forget(&mut self) {
        self.floor = Floor::default();
        self.part.clear();
        self.pause = 0;
        self.loud = 0;
        self.spoken = 0;
        self.since = 0;
        self.heard = 0;
        self.end.clear();
    }
}

impl Recognizer for Pauses {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn reset(&mut self) {
        self.forget();
        self.inner.reset();
    }

    fn bias(&mut self, vocabulary: &Vocabulary) {
        self.inner.bias(vocabulary);
    }

    fn preview(&mut self, on: bool) {
        self.inner.preview(on);
    }

    fn push(&mut self, samples: &[f32]) -> Result<String> {
        let kept = self.cut(samples);
        self.inner.push(&kept)
    }

    /// A pause at the end is heard for its head alone.
    fn finish(&mut self) -> Result<String> {
        let rest = if self.pause < HEAD {
            std::mem::take(&mut self.part)
        } else {
            Vec::new()
        };
        self.forget();
        let mut text = self.inner.push(&rest)?;
        text.push_str(&self.inner.finish()?);
        Ok(text)
    }

    /// Heard again as the recogniser heard it, long pauses cut short.
    fn reread(&mut self) -> Result<Option<String>> {
        self.inner.reread()
    }

    fn rejoin(&mut self) -> Result<Option<(String, String)>> {
        self.inner.rejoin()
    }

    fn forget(&mut self) {
        self.inner.forget();
    }

    fn replaces(&self) -> bool {
        self.inner.replaces()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::speech::tests::noise;
    use std::sync::{Arc, Mutex};

    /// Hears nothing, keeps all it was given, counts the vocabularies it
    /// was given, and keeps whether its words were last wanted as they
    /// come.
    #[derive(Clone, Default)]
    struct Ear(
        Arc<Mutex<Vec<f32>>>,
        Arc<Mutex<usize>>,
        Arc<Mutex<Option<bool>>>,
    );

    impl Recognizer for Ear {
        fn name(&self) -> &'static str {
            "ear"
        }
        fn reset(&mut self) {
            self.0.lock().unwrap().clear();
        }
        fn push(&mut self, samples: &[f32]) -> Result<String> {
            self.0.lock().unwrap().extend_from_slice(samples);
            Ok(String::new())
        }
        fn finish(&mut self) -> Result<String> {
            Ok(String::new())
        }
        fn bias(&mut self, _: &Vocabulary) {
            *self.1.lock().unwrap() += 1;
        }
        fn preview(&mut self, on: bool) {
            *self.2.lock().unwrap() = Some(on);
        }
    }

    #[test]
    fn the_vocabulary_reaches_the_recogniser() {
        let ear = Ear::default();
        let mut pauses = Pauses::new(Box::new(ear.clone()));
        pauses.bias(&Vocabulary::default());
        assert_eq!(*ear.1.lock().unwrap(), 1);
    }

    #[test]
    fn whether_the_words_are_wanted_as_they_come_reaches_the_recogniser() {
        let ear = Ear::default();
        let mut pauses = Pauses::new(Box::new(ear.clone()));
        for on in [false, true] {
            pauses.preview(on);
            assert_eq!(*ear.2.lock().unwrap(), Some(on));
        }
    }

    /// Hears as `Ear`, and its second hearing replaces the stream.
    struct Whole(Ear);

    impl Recognizer for Whole {
        fn name(&self) -> &'static str {
            "whole"
        }
        fn reset(&mut self) {}
        fn push(&mut self, samples: &[f32]) -> Result<String> {
            self.0.push(samples)
        }
        fn finish(&mut self) -> Result<String> {
            self.0.finish()
        }
        fn replaces(&self) -> bool {
            true
        }
    }

    #[test]
    fn the_second_hearing_replaces_the_stream_as_the_recogniser_s_does() {
        assert!(!Pauses::new(Box::new(Ear::default())).replaces());
        assert!(Pauses::new(Box::new(Whole(Ear::default()))).replaces());
    }

    /// What the recogniser is given of `audio`, pushed `piece` at a time.
    fn heard(audio: &[f32], piece: usize) -> Vec<f32> {
        let ear = Ear::default();
        let mut pauses = Pauses::new(Box::new(ear.clone()));
        for piece in audio.chunks(piece) {
            pauses.push(piece).unwrap();
        }
        pauses.finish().unwrap();
        ear.0.lock().unwrap().clone()
    }

    fn ms(ms: usize) -> usize {
        SAMPLE_RATE as usize * ms / 1000
    }

    /// The room, speech, a pause, and speech again.
    fn paused(pause: usize, seed: &mut u32) -> Vec<f32> {
        let mut audio = noise(500, -60.0, seed);
        audio.extend(noise(1000, -20.0, seed));
        audio.extend(noise(pause, -60.0, seed));
        audio.extend(noise(1000, -20.0, seed));
        audio
    }

    #[test]
    fn a_pause_up_to_the_head_and_end_is_heard_whole() {
        let mut seed = 1;
        for pause in [1000, 2800] {
            let audio = paused(pause, &mut seed);
            assert_eq!(heard(&audio, 1280), audio, "{pause} ms");
        }
    }

    #[test]
    fn a_long_pause_is_heard_for_its_first_2_5_s_and_last_0_3() {
        let mut seed = 2;
        let audio = paused(10_000, &mut seed);
        let mut kept = audio[..ms(1500) + HEAD].to_vec();
        kept.extend(&audio[ms(11_500) - END..]);
        assert_eq!(heard(&audio, 1280), kept);
    }

    #[test]
    fn a_pause_at_the_end_is_heard_for_its_head() {
        let mut seed = 3;
        let mut audio = noise(500, -60.0, &mut seed);
        audio.extend(noise(1000, -20.0, &mut seed));
        audio.extend(noise(6000, -60.0, &mut seed));
        assert_eq!(heard(&audio, 1280), audio[..ms(1500) + HEAD]);
    }

    /// Faint speech, only 6 dB over the room, is no pause.
    #[test]
    fn speech_a_little_over_the_room_is_heard() {
        let mut seed = 4;
        let mut audio = noise(1000, -60.0, &mut seed);
        for _ in 0..30 {
            audio.extend(noise(240, -54.0, &mut seed));
            audio.extend(noise(60, -60.0, &mut seed));
        }
        // Speech that faint never ends the pause, so the room after it, at
        // the release, is past the head and not heard.
        let end = audio.len() - ms(60);
        assert_eq!(heard(&audio, 1280), audio[..end]);
    }

    /// A frame of the room louder than the rest, or a click, is still the
    /// pause.
    #[test]
    fn a_blip_does_not_end_a_pause() {
        let mut seed = 7;
        let mut audio = paused(0, &mut seed);
        audio.truncate(ms(1500));
        for _ in 0..4 {
            audio.extend(noise(2000, -60.0, &mut seed));
            audio.extend(noise(40, -30.0, &mut seed));
        }
        audio.extend(noise(1000, -60.0, &mut seed));
        audio.extend(noise(1000, -20.0, &mut seed));
        let kept = heard(&audio, 1280);
        assert_eq!(kept.len(), ms(1500) + HEAD + END + ms(1000));
    }

    /// A sound in a pause that isn't speech, as a breath or a chair is, 10
    /// dB over the room for 200 ms, is heard, but the pause goes on.
    #[test]
    fn a_sound_that_is_not_speech_does_not_start_a_pause_again() {
        let mut seed = 8;
        let mut audio = paused(0, &mut seed);
        audio.truncate(ms(1500));
        for _ in 0..2 {
            audio.extend(noise(2000, -60.0, &mut seed));
            audio.extend(noise(200, -50.0, &mut seed));
        }
        audio.extend(noise(3600, -60.0, &mut seed));
        audio.extend(noise(1000, -20.0, &mut seed));
        let kept = heard(&audio, 1280);
        // The first sound falls in the head, which runs on past it; the
        // second is heard with the end before it, and so is the speech.
        let head = HEAD + ms(160);
        assert_eq!(
            kept.len(),
            ms(1500) + head + (END + ms(200)) + (END + ms(1000))
        );
    }

    #[test]
    fn the_size_of_the_pieces_changes_nothing() {
        let mut seed = 5;
        let audio = paused(8000, &mut seed);
        let kept = heard(&audio, 1280);
        assert_eq!(heard(&audio, 1000), kept);
        assert_eq!(heard(&audio, 16_000), kept);
    }

    #[test]
    fn reset_forgets_a_pause() {
        let mut seed = 6;
        let ear = Ear::default();
        let mut pauses = Pauses::new(Box::new(ear.clone()));
        let mut first = paused(5000, &mut seed);
        first.truncate(ms(6500));
        pauses.push(&first).unwrap();
        pauses.reset();
        let next = paused(1000, &mut seed);
        for piece in next.chunks(1280) {
            pauses.push(piece).unwrap();
        }
        pauses.finish().unwrap();
        assert_eq!(*ear.0.lock().unwrap(), next);
    }
}
