//! A dictation put right as it ends. It is typed as it streams, each word
//! heard with a second or so of what follows it; once it ends, English is
//! heard again whole, every word with all the others in view, by Parakeet
//! Unified's offline encoder, which mishears about a fifth fewer words,
//! a third fewer over 4 to 15 s. What it typed is then taken back to the
//! first word heard otherwise, and the rest typed as heard the second
//! time; a difference of punctuation or capitals alone changes nothing.
//!
//! Only where the text is surely still where it was typed: nothing is
//! fixed once another key or a click may have moved it, nor in another
//! window, nor more than `MOST` characters back.

use crate::vocabulary::normalise;
use common::Os;

/// The most characters a fix takes back; past them, the text stands.
pub const MOST: usize = 200;

/// Whether dictations are fixed on `os`: on a Mac, whose key tap sees
/// every key and click that could move the text, and whose Unified runs
/// on Core ML, which has the offline encoder. Windows could follow, as
/// its keyboard hook sees keys too; Linux sees no key but its own.
pub fn offered(os: Os) -> bool {
    os == Os::Mac
}

/// What to do to the text typed: take back `erase` characters, then type
/// `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correction {
    pub erase: usize,
    pub text: String,
}

/// How `typed` becomes `fixed`: from the start of the first word whose
/// letters differ, the rest of `typed` taken back and the rest of `fixed`
/// typed. Punctuation and capitals alone are no mistake: the two hear
/// sentences apart differently, and the stream's stand. `None` when no
/// word differs, or nothing was heard the second time, which would take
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
    let at = |words: &[(usize, &str)], text: &str| words.get(first).map_or(text.len(), |w| w.0);
    let (from, to) = (at(&said, typed), at(&heard, fixed));
    Some(Correction {
        erase: typed[from..].chars().count(),
        text: fixed[to..].to_string(),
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

    fn fix(erase: usize, text: &str) -> Option<Correction> {
        Some(Correction {
            erase,
            text: text.into(),
        })
    }

    #[test]
    fn the_same_text_needs_nothing() {
        assert_eq!(correction("Hello world ", "Hello world "), None);
    }

    #[test]
    fn a_word_is_taken_back_whole_with_all_after_it() {
        assert_eq!(
            correction(
                "The demon crashes when the socket is closed. ",
                "The daemon crashes when the socket is closed. "
            ),
            fix(41, "daemon crashes when the socket is closed. ")
        );
    }

    #[test]
    fn the_first_word_can_differ() {
        assert_eq!(
            correction("Weather turned cold. ", "The weather turned cold. "),
            fix(21, "The weather turned cold. ")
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
            fix(6, "daemon ")
        );
    }

    #[test]
    fn a_word_heard_the_second_time_alone_is_typed_on() {
        assert_eq!(correction("Hello ", "Hello world "), fix(0, "world "));
    }

    #[test]
    fn a_word_dropped_the_second_time_is_taken_back() {
        assert_eq!(correction("Hello world ", "Hello "), fix(6, ""));
    }

    #[test]
    fn a_word_cut_short_is_taken_back_from_its_start() {
        assert_eq!(correction("Hello wor", "Hello world "), fix(3, "world "));
    }

    #[test]
    fn letters_beyond_ascii_count_once_each() {
        assert_eq!(
            correction("a café open ", "a café opens "),
            fix(5, "opens ")
        );
        assert_eq!(correction("café ", "cafés "), fix(5, "cafés "));
    }

    #[test]
    fn nothing_heard_again_takes_nothing_back() {
        assert_eq!(correction("Hello world ", ""), None);
        assert_eq!(correction("Hello world ", " "), None);
    }

    #[test]
    fn only_a_mac_fixes_dictations() {
        assert!(offered(Os::Mac));
        assert!(!offered(Os::Linux));
        assert!(!offered(Os::Windows));
    }
}
