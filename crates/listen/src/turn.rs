//! Hands-free: a tapped dictation ends itself once you have said what you
//! meant to. How long it waits out a pause depends on two verdicts, taken
//! once a pause, a moment into it (`LOOK`):
//!
//! - How what was said so far ends, as Parakeet heard it: a full stop, a
//!   question or an exclamation mark, a comma or a word no sentence ends
//!   on, such as "and", "the" or "should", or no mark at all.
//! - Whether the voice sounds finished, as Smart Turn hears the last 8 s
//!   of it (`smart_turn`), where it runs.
//!
//! Parakeet puts a full stop after almost any word a pause follows, so
//! its mark alone ends most thoughts a pause interrupts; a stop the voice
//! agrees with ends the dictation a second into the pause, and one it
//! doesn't is waited on longer. The pause is measured on the audio
//! (`Tail::quiet`), not on the words, which come up to two of the
//! recogniser's steps late; but where music or a room's chatter keeps the
//! audio from going quiet, on the words, once none has come for those
//! steps (`pause`).
//!
//! The recogniser holds a pause's last words back for audio after them
//! until it has heard the pause out, two steps. They are looked at early
//! instead (`Recognizer::peek`), as Kyutai's Unmute flushes its
//! recogniser.

use std::collections::VecDeque;
use std::time::Duration;

/// How far into a pause it is judged: Smart Turn hears the speech and a
/// little of the pause, as Pipecat gives it 0.2 s of quiet.
pub const LOOK: Duration = Duration::from_millis(300);
/// How long a pause ends a dictation whose words end a thought, and whose
/// voice sounds finished or was not heard.
pub const FINISHED: Duration = Duration::from_millis(1000);
/// Whose words end with no mark.
pub const UNMARKED: Duration = Duration::from_secs(3);
/// Whose words end a thought, but whose voice sounds unfinished.
pub const DOUBTED: Duration = Duration::from_secs(5);
/// Whose words stop mid-thought.
pub const OPEN: Duration = Duration::from_secs(8);
/// The voice sounds finished from this likelihood up, as Smart Turn has it.
pub const SURE: f32 = 0.5;
/// From this likelihood up, the voice is sure enough that a live turn
/// whose words end a thought is sent with no grace.
pub const CERTAIN: f32 = 0.8;
/// The audio the voice is judged on: Smart Turn's 8 s.
const HEARD: usize = 8 * crate::engine::SAMPLE_RATE as usize;

/// How what was said so far ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// A full stop, a question or an exclamation mark.
    Finished,
    /// No mark at all.
    Unmarked,
    /// A comma or the like, an ellipsis, or a word no sentence ends on.
    Open,
}

/// How long a pause ends a dictation whose words end so, and whose voice
/// was heard as `finished` this likely, if it was heard.
pub fn wait(ending: Ending, finished: Option<f32>) -> Duration {
    let voice = finished.map(|p| p >= SURE);
    match (ending, voice) {
        (Ending::Open, _) | (Ending::Unmarked, Some(false)) => OPEN,
        (Ending::Finished, None | Some(true)) => FINISHED,
        (Ending::Finished, Some(false)) => DOUBTED,
        (Ending::Unmarked, None | Some(true)) => UNMARKED,
    }
}

/// English words a sentence hardly ends on: said last before a pause,
/// more is coming. "Should" is one: "I think we should..." waits.
const OPEN_WORDS: &[&str] = &[
    "a", "an", "the", "my", "your", "our", "their", "its", "every", "and", "but", "or", "nor",
    "because", "cause", "if", "although", "whereas", "unless", "until", "than", "which", "whose",
    "of", "to", "for", "with", "from", "at", "into", "onto", "about", "by", "like", "as", "via",
    "between", "without", "towards", "toward", "against", "can", "could", "should", "would",
    "will", "shall", "must", "might", "i", "we", "they", "he", "she", "very", "um", "uh", "er",
    "erm", "ah", "hmm", "mm",
];

/// How `text`, what was said so far, ends.
pub fn ending(text: &str) -> Ending {
    let text = text
        .trim_end()
        .trim_end_matches(['"', '\'', ')', ']', '”', '’', '»']);
    let Some(last) = text.chars().last() else {
        return Ending::Unmarked;
    };
    if text.ends_with("..") || matches!(last, '…' | ',' | ';' | ':' | '-' | '–' | '—') {
        return Ending::Open;
    }
    if matches!(last, '?' | '!' | '？' | '！') {
        return Ending::Finished;
    }
    let word = text
        .rsplit(char::is_whitespace)
        .next()
        .unwrap_or_default()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    if OPEN_WORDS.contains(&word.as_str()) {
        Ending::Open
    } else if matches!(last, '.' | '。') {
        Ending::Finished
    } else {
        Ending::Unmarked
    }
}

/// How `text` ends, and how many words it has.
fn said(text: &str) -> (Ending, usize) {
    (ending(text), text.split_whitespace().count())
}

/// How long into a pause the recogniser has given every word before it,
/// stepping each `step`: a step to reach the pause past its right
/// context, a step's wait at most for that step, and an encoder frame.
pub fn heard_out(step: Duration) -> Duration {
    step * 2 + Duration::from_millis(80)
}

/// A pause in a dictation: the frame the speech before it ended on, and
/// how long it has lasted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pause {
    pub at: usize,
    pub quiet: Duration,
    /// Heard in the words alone: the audio did not go quiet.
    pub by_words: bool,
}

/// The pause a dictation is in, from where the audio went quiet and for
/// how long (`Tail::quiet`), and where the last word came and how long
/// ago, from a recogniser that steps each `step`: the audio's, or, once
/// no word has come for as long as the recogniser takes to give a
/// pause's last (`heard_out`), the words', whichever is longer. Music or
/// a room's chatter may keep the audio from ever going quiet; words come
/// late, so a pause heard in them is never longer than the one said.
pub fn pause(
    audio: Option<(usize, Duration)>,
    words: Option<(usize, Duration)>,
    step: Duration,
) -> Option<Pause> {
    let audio = audio.map(|(at, quiet)| Pause {
        at,
        quiet,
        by_words: false,
    });
    let words = words
        .filter(|&(_, quiet)| quiet >= heard_out(step))
        .map(|(at, quiet)| Pause {
            at,
            quiet,
            by_words: true,
        });
    match (audio, words) {
        (Some(audio), Some(words)) if words.quiet > audio.quiet => Some(words),
        (audio, words) => audio.or(words),
    }
}

/// What a pause was judged: how the words end, once that is known, how
/// likely the voice had finished, if it was heard, and so how long the
/// pause that ends the dictation is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Verdict {
    pub ending: Ending,
    /// The words said so far, those held back with them.
    pub words: usize,
    pub finished: Option<f32>,
    pub wait: Duration,
}

/// What a pause was looked at for, once.
#[derive(Clone, Copy, Debug)]
struct Look {
    /// The frame the speech before it ended on.
    pause: usize,
    /// How the words ended with those held back, and how many there
    /// were, if the recogniser could show them.
    said: Option<(Ending, usize)>,
    finished: Option<f32>,
}

/// A tapped dictation's words and its last 8 s so far, and the pause it
/// last looked into.
#[derive(Debug, Default)]
pub struct Turn {
    heard: String,
    audio: VecDeque<f32>,
    looked: Option<Look>,
}

impl Turn {
    /// The recogniser gave `text`.
    pub fn push(&mut self, text: &str) {
        self.heard.push_str(text);
    }

    /// The microphone gave `samples`.
    pub fn hear(&mut self, samples: &[f32]) {
        self.audio.extend(samples);
        let over = self.audio.len().saturating_sub(HEARD);
        self.audio.drain(..over);
    }

    /// The verdict `quiet` into the pause after speech that ended on frame
    /// `pause`, from a recogniser that steps each `step` and shows what it
    /// holds back through `peek`, and a voice judged by `judge`, given the
    /// last 8 s: `None` before `LOOK`, and until the words' ending is
    /// known. Each pause is looked at once.
    pub fn verdict(
        &mut self,
        pause: usize,
        quiet: Duration,
        step: Duration,
        peek: impl FnOnce() -> Option<String>,
        judge: impl FnOnce(&[f32]) -> Option<f32>,
    ) -> Option<Verdict> {
        if quiet < LOOK {
            return None;
        }
        let look = match self.looked {
            Some(look) if look.pause == pause => look,
            _ => {
                let look = Look {
                    pause,
                    said: peek().map(|held| said(&format!("{}{held}", self.heard))),
                    finished: judge(self.audio.make_contiguous()),
                };
                self.looked = Some(look);
                look
            }
        };
        let (ending, words) = look
            .said
            .or_else(|| (quiet >= heard_out(step)).then(|| said(&self.heard)))?;
        Some(Verdict {
            ending,
            words,
            finished: look.finished,
            wait: wait(ending, look.finished),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_thought_said_as_finished_ends_at_its_mark() {
        for text in [
            "Change the port to 2255.",
            "Change the port to 2255. ",
            "Why does it fail?",
            "What is this for?",
            "Ship it!",
            "He said \"stop.\"",
            "Run the tests again. Then commit.",
        ] {
            assert_eq!(ending(text), Ending::Finished, "{text:?}");
        }
    }

    #[test]
    fn a_thought_still_going_is_open() {
        for text in [
            "I think we should",
            "I think we should.",
            "Change the port,",
            "Look at the failing build first, ",
            "and then the",
            "I was thinking...",
            "I was thinking…",
            "Two things:",
            "Send it to",
            "Run the tests and",
        ] {
            assert_eq!(ending(text), Ending::Open, "{text:?}");
        }
    }

    #[test]
    fn a_thought_with_no_mark_is_unmarked() {
        for text in ["", "  ", "Change the port", "Run the tests again"] {
            assert_eq!(ending(text), Ending::Unmarked, "{text:?}");
        }
    }

    /// Words that end a thought end a dictation soonest, unless the voice
    /// sounds unfinished; with no mark, or a voice and words that
    /// disagree, it waits longer, and longest for words mid-thought.
    #[test]
    fn the_pause_that_ends_a_dictation_weighs_the_words_and_the_voice() {
        use Ending::*;
        assert_eq!(wait(Finished, None), FINISHED);
        assert_eq!(wait(Finished, Some(0.9)), FINISHED);
        assert_eq!(wait(Finished, Some(0.2)), DOUBTED);
        assert_eq!(wait(Unmarked, None), UNMARKED);
        assert_eq!(wait(Unmarked, Some(0.9)), UNMARKED);
        assert_eq!(wait(Unmarked, Some(0.2)), OPEN);
        assert_eq!(wait(Open, Some(0.99)), OPEN);
        assert!(FINISHED < UNMARKED && UNMARKED < DOUBTED && DOUBTED < OPEN);
    }

    const STEP: Duration = Duration::from_millis(960);

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn nothing_is_judged_before_the_look() {
        let mut turn = Turn::default();
        turn.push("Change the port to 2255.");
        let verdict = turn.verdict(10, LOOK - ms(20), STEP, || panic!("peeked"), |_| panic!());
        assert_eq!(verdict, None);
    }

    /// The words held back count, and the voice is heard, once a pause.
    #[test]
    fn a_pause_is_looked_at_once() {
        let mut turn = Turn::default();
        turn.push("Change the port");
        let looks = Cell::new(0);
        let peek = |held: &'static str| {
            let looks = &looks;
            move || {
                looks.set(looks.get() + 1);
                Some(held.to_string())
            }
        };
        let verdict = turn.verdict(10, LOOK, STEP, peek(" to 2255."), |_| Some(0.8));
        let want = Verdict {
            ending: Ending::Finished,
            words: 5,
            finished: Some(0.8),
            wait: FINISHED,
        };
        assert_eq!(verdict, Some(want));
        let again = turn.verdict(10, LOOK + ms(80), STEP, peek(" to"), |_| Some(0.1));
        assert_eq!(again, Some(want));
        assert_eq!(looks.get(), 1, "looked again in the same pause");
        // Speech again, and another pause.
        turn.push(" to");
        let verdict = turn.verdict(40, LOOK, STEP, peek(""), |_| Some(0.9));
        assert_eq!(verdict.map(|v| v.ending), Some(Ending::Open));
        assert_eq!(looks.get(), 2);
    }

    /// A recogniser that cannot show what it holds back is waited on until
    /// it has heard the pause out, then its words alone count.
    #[test]
    fn without_a_look_the_pause_is_heard_out_first() {
        let mut turn = Turn::default();
        turn.push("Change the port to 2255.");
        assert_eq!(turn.verdict(10, LOOK, STEP, || None, |_| None), None);
        let early = heard_out(STEP) - ms(20);
        assert_eq!(turn.verdict(10, early, STEP, || None, |_| None), None);
        let verdict = turn.verdict(10, heard_out(STEP), STEP, || panic!(), |_| panic!());
        assert_eq!(verdict.map(|v| v.wait), Some(FINISHED));
    }

    #[test]
    fn a_pause_is_heard_out_two_steps_and_a_frame_in() {
        assert_eq!(heard_out(STEP), ms(2000));
        assert_eq!(heard_out(ms(560)), ms(1200));
    }

    /// The pause is the audio's, but where a room's noise keeps the audio
    /// from going quiet, the words' once none has come for as long as the
    /// recogniser takes to give a pause's last.
    #[test]
    fn a_pause_is_heard_in_the_words_where_the_audio_never_goes_quiet() {
        let out = heard_out(STEP);
        let audio = |at, quiet| Pause {
            at,
            quiet,
            by_words: false,
        };
        assert_eq!(pause(None, None, STEP), None);
        assert_eq!(
            pause(Some((10, ms(400))), None, STEP),
            Some(audio(10, ms(400)))
        );
        // Words come late: the audio's pause, longer, is the one said.
        assert_eq!(
            pause(Some((10, out + ms(500))), Some((30, out)), STEP),
            Some(audio(10, out + ms(500)))
        );
        // Noise: the audio is never quiet long, nor are the words before
        // they have been given out.
        assert_eq!(
            pause(Some((90, ms(40))), Some((30, out - ms(20))), STEP),
            Some(audio(90, ms(40)))
        );
        assert_eq!(pause(None, Some((30, out - ms(20))), STEP), None);
        let words = Pause {
            at: 30,
            quiet: out,
            by_words: true,
        };
        assert_eq!(
            pause(Some((90, ms(40))), Some((30, out)), STEP),
            Some(words)
        );
        assert_eq!(pause(None, Some((30, out)), STEP), Some(words));
    }

    /// The voice is judged on the last 8 s heard.
    #[test]
    fn the_voice_is_judged_on_the_last_8_s() {
        let mut turn = Turn::default();
        turn.push("Done.");
        turn.hear(&vec![1.0; HEARD]);
        turn.hear(&[2.0, 3.0]);
        let mut judged = Vec::new();
        turn.verdict(
            10,
            LOOK,
            STEP,
            || Some(String::new()),
            |audio| {
                judged = audio.to_vec();
                None
            },
        );
        assert_eq!(judged.len(), HEARD);
        assert_eq!(judged[HEARD - 3..], [1.0, 2.0, 3.0]);
    }
}
