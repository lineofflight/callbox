//! A dictation put right as it ends. It is typed as it streams, each word
//! heard with a second or so of what follows it; once it ends, English is
//! heard again whole, every word with all the others in view, by Parakeet
//! Unified's offline encoder, which mishears about a fifth fewer words,
//! a third fewer over 4 to 15 s. The words heard otherwise are then put
//! right where they stand: the cursor steps back past the words after
//! them, which stay as typed, so the text around them never moves; a
//! difference of punctuation or capitals alone changes nothing.
//!
//! A sentence said over two dictations is the exception: heard on its
//! own, the first ends with a full stop and the second starts with a
//! capital. Heard again as one stretch, the two say whether the
//! sentence runs on, and then those two go (`join`), and nothing else.
//!
//! Only where the text is surely still where it was typed: nothing is
//! fixed once another key or a click may have moved it, nor in another
//! window, nor more than `MOST` characters back from the end.

use crate::vocabulary::normalise;
use common::Os;

/// The furthest back from the end a fix reaches, in characters; past
/// it, the text stands.
pub const MOST: usize = 200;

/// Whether dictations are fixed on `os`: on a Mac, whose key tap sees
/// every key and click that could move the text, and whose Unified runs
/// on Core ML, which has the offline encoder. Windows could follow, as
/// its keyboard hook sees keys too; Linux sees no key but its own.
pub fn offered(os: Os) -> bool {
    os == Os::Mac
}

/// What to do to the text typed: step the cursor `back` characters, take
/// back the `erase` before it, type `text` there, and step on to the end
/// again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correction {
    pub back: usize,
    pub erase: usize,
    pub text: String,
}

/// How `typed` becomes `fixed`: from the start of the first word whose
/// letters differ to the last, `typed` taken back and `fixed` typed in
/// its place, so the words after it stay put.
/// Punctuation and capitals alone are no mistake: the two hear sentences
/// apart differently, and the stream's stand. `None` when no word
/// differs, or nothing was heard the second time, which would take
/// everything back.
pub fn correction(typed: &str, fixed: &str) -> Option<Correction> {
    if fixed.trim().is_empty() {
        return None;
    }
    let (said, heard) = (words(typed), words(fixed));
    let same = said
        .iter()
        .zip(&heard)
        .take_while(|((_, a), (_, b))| normalise(a) == normalise(b))
        .count();
    if same == said.len() && same == heard.len() {
        return None;
    }
    // A last word typed with no space after it is taken back whole.
    let mut first = same;
    if first == said.len() && first > 0 && !typed.ends_with(char::is_whitespace) {
        first -= 1;
    }
    let at =
        |words: &[(usize, &str)], text: &str, i: usize| words.get(i).map_or(text.len(), |w| w.0);
    // The words after the change stay, as typed, if their letters match;
    // the first of them only if typed exactly as heard again, as its
    // capital or stop goes with the word before it.
    let mut kept = said[first..]
        .iter()
        .rev()
        .zip(heard[first..].iter().rev())
        .take_while(|((_, a), (_, b))| normalise(a) == normalise(b))
        .count();
    while kept > 0 && said[said.len() - kept].1 != heard[heard.len() - kept].1 {
        kept -= 1;
    }
    // The cursor steps a character a press only over ASCII for sure:
    // past anything else, what is kept is typed again.
    let kept = if typed[at(&said, typed, said.len() - kept)..].is_ascii() {
        kept
    } else {
        0
    };
    let (from, end) = (at(&said, typed, first), at(&said, typed, said.len() - kept));
    let (to, stop) = (
        at(&heard, fixed, first),
        at(&heard, fixed, heard.len() - kept),
    );
    Some(Correction {
        back: typed[end..].chars().count(),
        erase: typed[from..end].chars().count(),
        text: fixed[to..stop].to_string(),
    })
}

impl Correction {
    /// `typed` once this is done to it.
    pub fn apply(&self, typed: &str) -> String {
        let chars: Vec<char> = typed.chars().collect();
        let end = chars.len().saturating_sub(self.back);
        let start = end.saturating_sub(self.erase);
        let (kept, after) = (&chars[..start], &chars[end..]);
        kept.iter()
            .copied()
            .chain(self.text.chars())
            .chain(after.iter().copied())
            .collect()
    }
}

/// How two dictations typed one after the other, `before` and `after` as
/// they stand, become the one sentence they are, if they are: heard on
/// its own, each ends with a full stop and starts with a capital. Heard
/// again as one stretch (`Recognizer::rejoin`), `heard` of the one and
/// `then` of the other, a sentence runs on where `heard` ends without a
/// full stop, question or exclamation mark: then the first's last word
/// loses its own, ending as heard again, and the second's first word
/// takes the capital or small letter heard again, so a name keeps its
/// capital. Nothing else changes, and nothing at all unless the words
/// either side are heard again as they stand: then where the one ends
/// and the other starts is sure.
pub fn join(before: &str, after: &str, heard: &str, then: &str) -> Option<Correction> {
    const ENDS: [char; 3] = ['.', '?', '!'];
    let (at, last) = *words(before).last()?;
    let first = after.split_whitespace().next()?;
    let ended = heard.split_whitespace().next_back()?;
    let began = then.split_whitespace().next()?;
    let sure = normalise(last) == normalise(ended) && normalise(first) == normalise(began);
    if !sure || normalise(last).is_empty() || ended.ends_with(ENDS) {
        return None;
    }
    let mut fixed = before[..at].to_string();
    fixed.push_str(if last.ends_with(ENDS) { ended } else { last });
    fixed.push_str(&before[at + last.len()..]);
    let begins = after.len() - after.trim_start().len();
    fixed.push_str(&after[..begins]);
    // Its first letter as heard again, where it starts with one.
    let (typed, now) = (first.chars().next()?, began.chars().next()?);
    let same = typed.to_lowercase().eq(now.to_lowercase());
    fixed.push(if same { now } else { typed });
    fixed.push_str(&after[begins + typed.len_utf8()..]);

    let stands = format!("{before}{after}");
    let (old, new): (Vec<char>, Vec<char>) = (stands.chars().collect(), fixed.chars().collect());
    let same = |a: &[char], b: &[char]| a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let start = same(&old, &new);
    if start == old.len() && start == new.len() {
        return None;
    }
    let back = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    // The cursor steps a character a press only over ASCII for sure.
    let back = if old[old.len() - back..].iter().all(char::is_ascii) {
        back
    } else {
        0
    };
    Some(Correction {
        back,
        erase: old.len() - back - start,
        text: new[start..new.len() - back].iter().collect(),
    })
}

/// The words of `text`, between whitespace, each with where it starts.
fn words(text: &str) -> Vec<(usize, &str)> {
    let mut words = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (c.is_whitespace(), start) {
            (true, Some(at)) => {
                words.push((at, &text[at..i]));
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    if let Some(at) = start {
        words.push((at, &text[at..]));
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix(back: usize, erase: usize, text: &str) -> Option<Correction> {
        Some(Correction {
            back,
            erase,
            text: text.into(),
        })
    }

    #[test]
    fn the_same_text_needs_nothing() {
        assert_eq!(correction("Hello world ", "Hello world "), None);
    }

    /// The cursor steps back past the words after it, which stay as
    /// typed, so nothing after it moves.
    #[test]
    fn a_word_is_put_right_in_place() {
        assert_eq!(
            correction(
                "The demon crashes when the socket is closed. ",
                "The daemon crashes when the socket is closed. "
            ),
            fix(35, 6, "daemon ")
        );
    }

    #[test]
    fn a_word_dropped_or_added_inside_is_put_right_in_place() {
        assert_eq!(
            correction("Close the the door ", "Close the door "),
            fix(5, 4, "")
        );
        assert_eq!(
            correction("Close door ", "Close the door "),
            fix(5, 0, "the ")
        );
    }

    /// The two often end a sentence apart: a stop or a capital heard
    /// otherwise after the change still keeps the words, as typed, but
    /// for the first kept, whose capital or stop goes with the word
    /// before it.
    #[test]
    fn words_kept_after_the_change_keep_their_punctuation_as_typed() {
        assert_eq!(
            correction(
                "The demon crashes when it closes. ",
                "The daemon crashes when it closes "
            ),
            fix(24, 6, "daemon ")
        );
        assert_eq!(
            correction(
                "The demon crashes. When it closes, ",
                "The daemon crashes when it closes. "
            ),
            fix(11, 20, "daemon crashes when ")
        );
    }

    /// From the first word that differs to the last, all of it as heard
    /// the second time.
    #[test]
    fn words_apart_are_put_right_with_those_between() {
        assert_eq!(
            correction(
                "The demon reads the conflict file ",
                "The daemon reads the config file "
            ),
            fix(5, 25, "daemon reads the config ")
        );
    }

    /// A word kept after the change keeps it only as typed exactly: here
    /// its capital goes with the word before it.
    #[test]
    fn the_first_word_can_differ() {
        assert_eq!(
            correction("Weather turned cold. ", "The weather turned cold. "),
            fix(13, 8, "The weather ")
        );
    }

    /// The offline encoder now and then joins sentences with commas
    /// that the stream ended with full stops: the same words, not a
    /// mistake.
    #[test]
    fn punctuation_or_capitals_alone_are_left_as_typed() {
        assert_eq!(correction("Is it ready. Yes ", "Is it ready? Yes "), None);
        assert_eq!(
            correction(
                "two halves. One half speaks ",
                "two halves, one half speaks "
            ),
            None
        );
        assert_eq!(correction("Hello world ", "Hello world. "), None);
    }

    #[test]
    fn what_is_typed_before_the_first_word_that_differs_stays_as_typed() {
        assert_eq!(
            correction("Hello, world. The demon ", "Hello world, the daemon "),
            fix(0, 6, "daemon ")
        );
    }

    #[test]
    fn a_word_heard_the_second_time_alone_is_typed_on() {
        assert_eq!(correction("Hello ", "Hello world "), fix(0, 0, "world "));
    }

    #[test]
    fn a_word_dropped_the_second_time_is_taken_back() {
        assert_eq!(correction("Hello world ", "Hello "), fix(0, 6, ""));
    }

    #[test]
    fn a_word_cut_short_is_taken_back_from_its_start() {
        assert_eq!(correction("Hello wor", "Hello world "), fix(0, 3, "world "));
    }

    #[test]
    fn past_letters_beyond_ascii_what_follows_is_typed_again() {
        assert_eq!(
            correction("The demon in the café ", "The daemon in the café "),
            fix(0, 18, "daemon in the café ")
        );
    }

    #[test]
    fn letters_beyond_ascii_count_once_each() {
        assert_eq!(
            correction("a café open ", "a café opens "),
            fix(0, 5, "opens ")
        );
        assert_eq!(correction("café ", "cafés "), fix(0, 5, "cafés "));
    }

    #[test]
    fn nothing_heard_again_takes_nothing_back() {
        assert_eq!(correction("Hello world ", ""), None);
        assert_eq!(correction("Hello world ", " "), None);
    }

    /// `before` and `after` as they stand once joined as heard again.
    fn joined(before: &str, after: &str, heard: &str, then: &str) -> Option<String> {
        let typed = format!("{before}{after}");
        join(before, after, heard, then).map(|change| change.apply(&typed))
    }

    #[test]
    fn a_correction_applies_to_what_was_typed() {
        let typed = "The demon crashes when the socket is closed. ";
        let change = correction(typed, "The daemon crashes when the socket is closed. ").unwrap();
        assert_eq!(
            change.apply(typed),
            "The daemon crashes when the socket is closed. "
        );
        assert_eq!(fix(0, 5, "cafés ").unwrap().apply("a café "), "a cafés ");
    }

    /// A sentence over two dictations: the full stop that ended the
    /// first goes, and the capital that began the second, and no more is
    /// taken back than those.
    #[test]
    fn a_sentence_over_two_dictations_loses_its_stop_and_capital() {
        let (before, after) = (
            "I was going to pay the installment. ",
            "But actually it can wait. ",
        );
        let change = join(
            before,
            after,
            " I was going to pay the installment",
            " but actually it can wait.",
        );
        assert_eq!(change, fix("ut actually it can wait. ".len(), 3, " b"));
        assert_eq!(
            change.unwrap().apply(&format!("{before}{after}")),
            "I was going to pay the installment but actually it can wait. "
        );
    }

    #[test]
    fn a_question_mark_goes_as_a_full_stop_does() {
        assert_eq!(
            joined(
                "Can you check the daemon? ",
                "Still crashes ",
                "check the daemon",
                " still crashes"
            )
            .as_deref(),
            Some("Can you check the daemon still crashes ")
        );
    }

    /// The first ends as heard again: a comma for its full stop.
    #[test]
    fn the_first_ends_as_heard_again() {
        assert_eq!(
            joined(
                "When it expired. ",
                "The server fails ",
                "When it expired,",
                " the server fails"
            )
            .as_deref(),
            Some("When it expired, the server fails ")
        );
    }

    /// A name keeps its capital, as heard again within the sentence.
    #[test]
    fn a_name_keeps_its_capital() {
        assert_eq!(
            joined(
                "Let's ship it on. ",
                "Monday if it passes. ",
                "Let's ship it on",
                " Monday if it passes."
            )
            .as_deref(),
            Some("Let's ship it on Monday if it passes. ")
        );
        assert_eq!(
            join("Let's ship it on ", "Monday ", "ship it on", " Monday"),
            None
        );
    }

    /// With no stop typed, only the capital goes.
    #[test]
    fn a_capital_alone_goes() {
        assert_eq!(
            join(
                "the installment ",
                "But actually ",
                "the installment",
                " but actually"
            ),
            fix("ut actually ".len(), 1, "b")
        );
    }

    #[test]
    fn two_sentences_stand_as_typed() {
        assert_eq!(
            join(
                "Run the tests again. ",
                "Then tell me. ",
                "Run the tests again.",
                " Then tell me."
            ),
            None
        );
        assert_eq!(
            join("Is it ready? ", "Yes. ", "Is it ready?", " Yes."),
            None
        );
        // Heard as two, the second is no sentence's first word made small.
        assert_eq!(
            join(
                "Run the tests again ",
                "Then tell me ",
                "Run the tests again.",
                " then tell me"
            ),
            None
        );
    }

    /// Only the stop and the capital: the rest of the second's
    /// punctuation stands as typed, and the first's before its end.
    #[test]
    fn nothing_but_the_join_changes() {
        assert_eq!(
            joined(
                "Well. The installment. ",
                "But, actually it waits. ",
                "well, the installment",
                " but actually, it waits"
            )
            .as_deref(),
            Some("Well. The installment but, actually it waits. ")
        );
    }

    /// The words either side of the join must be heard again as typed, or
    /// where the one ends and the other starts is not sure.
    #[test]
    fn a_join_heard_otherwise_stands_as_typed() {
        assert_eq!(
            join(
                "the installment. ",
                "But actually ",
                "the instalments",
                " but actually"
            ),
            None
        );
        assert_eq!(
            join(
                "the installment. ",
                "But actually ",
                "the installment",
                " what actually"
            ),
            None
        );
        assert_eq!(
            join(
                "the installment. ",
                "But actually ",
                "the installment but",
                " actually"
            ),
            None
        );
        assert_eq!(
            join("the installment. ", "But actually ", "", " but actually"),
            None
        );
        assert_eq!(
            join("the installment. ", "But actually ", "the installment", ""),
            None
        );
        assert_eq!(
            join("", "But actually ", "the installment", " but actually"),
            None
        );
    }

    /// Past letters beyond ASCII the cursor's steps are not sure: the
    /// second is typed again from its first word.
    #[test]
    fn past_letters_beyond_ascii_the_second_is_typed_again() {
        assert_eq!(
            join(
                "in the installment. ",
                "But the café waits ",
                "in the installment",
                " but the café waits"
            ),
            fix(
                0,
                ". But the café waits ".chars().count(),
                " but the café waits "
            )
        );
    }

    #[test]
    fn only_a_mac_fixes_dictations() {
        assert!(offered(Os::Mac));
        assert!(!offered(Os::Linux));
        assert!(!offered(Os::Windows));
    }
}
