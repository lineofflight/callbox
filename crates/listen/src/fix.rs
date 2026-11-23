//! A dictation heard twice. As it streams, each word is heard with a
//! second or so of what follows it; once it ends, English is heard again
//! whole, every word with all the others in view, by Parakeet Unified's
//! offline encoder, which mishears about a fifth fewer words, a third
//! fewer over 4 to 15 s. That second hearing is what is typed.
//!
//! A sentence said over two dictations is heard on its own each time: the
//! first ends with a full stop and the second starts with a capital.
//! Heard again as one stretch, before the second is typed, the two say
//! whether the sentence runs on, and then the first's full stop is taken
//! back, at the cursor, and the second typed without its capital
//! (`join`).

use crate::vocabulary::normalise;
use common::Os;

/// Whether dictations are heard again on `os`: on a Mac, whose Unified
/// runs on Core ML, which has the offline encoder, and whose key tap sees
/// every key and click that could move the cursor from where the last
/// dictation ended, for the join.
pub fn offered(os: Os) -> bool {
    os == Os::Mac
}

/// How a dictation is typed after the one before it, which ends at the
/// cursor, where the two are one sentence: the last `erase` characters
/// of the one before taken back, and `text` typed there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Join {
    pub erase: usize,
    pub text: String,
}

impl Join {
    /// What stands once it is typed after `before`.
    pub fn apply(&self, before: &str) -> String {
        let kept = before.chars().count().saturating_sub(self.erase);
        before.chars().take(kept).chain(self.text.chars()).collect()
    }
}

/// How `after` is typed after `before`, the dictation typed last, as the
/// one sentence they are, if they are: heard on its own, each ends with a
/// full stop and starts with a capital. Heard again as one stretch
/// (`Recognizer::rejoin`), `heard` of the one and `then` of the other, a
/// sentence runs on where `heard` ends without a full stop, question or
/// exclamation mark: then the first's last word loses its own, ending as
/// heard again, and the second's first word takes the capital or small
/// letter heard again, so a name keeps its capital. Nothing else changes,
/// and nothing at all unless the words either side are heard again as
/// they stand: then where the one ends and the other starts is sure.
/// `None` where `after` is typed as it is.
pub fn join(before: &str, after: &str, heard: &str, then: &str) -> Option<Join> {
    const ENDS: [char; 3] = ['.', '?', '!'];
    let (at, last) = *words(before).last()?;
    let first = after.split_whitespace().next()?;
    let ended = heard.split_whitespace().next_back()?;
    let began = then.split_whitespace().next()?;
    let sure = normalise(last) == normalise(ended) && normalise(first) == normalise(began);
    if !sure || normalise(last).is_empty() || ended.ends_with(ENDS) {
        return None;
    }
    // The first from its last word on, as it stands and as it should.
    let stands = &before[at..];
    let mut text = String::from(if last.ends_with(ENDS) { ended } else { last });
    text.push_str(&stands[last.len()..]);
    let same: usize = stands
        .chars()
        .zip(text.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let erase = stands[same..].chars().count();
    text.drain(..same);
    let begins = after.len() - after.trim_start().len();
    text.push_str(&after[..begins]);
    // Its first letter as heard again, where it starts with one.
    let (typed, now) = (first.chars().next()?, began.chars().next()?);
    let small = typed.to_lowercase().eq(now.to_lowercase());
    text.push(if small { now } else { typed });
    text.push_str(&after[begins + typed.len_utf8()..]);
    (erase > 0 || text != after).then_some(Join { erase, text })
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

    fn joined(erase: usize, text: &str) -> Option<Join> {
        Some(Join {
            erase,
            text: text.into(),
        })
    }

    /// `before` and `after` as they stand once `after` is typed, joined
    /// as heard again or as it is.
    fn stands(before: &str, after: &str, heard: &str, then: &str) -> String {
        match join(before, after, heard, then) {
            Some(join) => join.apply(before),
            None => format!("{before}{after}"),
        }
    }

    /// A sentence over two dictations: the full stop that ended the
    /// first is taken back, no more of it than that, and the second
    /// typed without its capital.
    #[test]
    fn a_sentence_over_two_dictations_loses_its_stop_and_capital() {
        let (before, after) = (
            "I was going to pay the installment. ",
            "But actually it can wait. ",
        );
        let join = join(
            before,
            after,
            " I was going to pay the installment",
            " but actually it can wait.",
        );
        assert_eq!(join, joined(2, " but actually it can wait. "));
        assert_eq!(
            join.unwrap().apply(before),
            "I was going to pay the installment but actually it can wait. "
        );
    }

    #[test]
    fn a_question_mark_goes_as_a_full_stop_does() {
        assert_eq!(
            stands(
                "Can you check the daemon? ",
                "Still crashes ",
                "check the daemon",
                " still crashes"
            ),
            "Can you check the daemon still crashes "
        );
    }

    /// The first ends as heard again: a comma for its full stop.
    #[test]
    fn the_first_ends_as_heard_again() {
        assert_eq!(
            join(
                "When it expired. ",
                "The server fails ",
                "When it expired,",
                " the server fails"
            ),
            joined(2, ", the server fails ")
        );
    }

    /// A name keeps its capital, as heard again within the sentence.
    #[test]
    fn a_name_keeps_its_capital() {
        assert_eq!(
            stands(
                "Let's ship it on. ",
                "Monday if it passes. ",
                "Let's ship it on",
                " Monday if it passes."
            ),
            "Let's ship it on Monday if it passes. "
        );
        assert_eq!(
            join("Let's ship it on ", "Monday ", "ship it on", " Monday"),
            None
        );
    }

    /// With no stop typed, only the capital goes, and nothing is taken
    /// back.
    #[test]
    fn a_capital_alone_goes() {
        assert_eq!(
            join(
                "the installment ",
                "But actually ",
                "the installment",
                " but actually"
            ),
            joined(0, "but actually ")
        );
    }

    #[test]
    fn two_sentences_are_typed_as_they_are() {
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
    /// punctuation is typed as it is, and the first's before its end
    /// stands.
    #[test]
    fn nothing_but_the_join_changes() {
        assert_eq!(
            stands(
                "Well. The installment. ",
                "But, actually it waits. ",
                "well, the installment",
                " but actually, it waits"
            ),
            "Well. The installment but, actually it waits. "
        );
    }

    /// The words either side of the join must be heard again as they
    /// stand, or where the one ends and the other starts is not sure.
    #[test]
    fn a_join_heard_otherwise_is_not_made() {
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

    /// Letters beyond ASCII count once each, as a press of Delete takes
    /// each.
    #[test]
    fn letters_beyond_ascii_count_once_each() {
        assert_eq!(
            join(
                "in the Café. ",
                "But it waits ",
                "in the café",
                " but it waits"
            ),
            joined("Café. ".chars().count(), "café but it waits ")
        );
        assert_eq!(
            join("in the café. ", "Écoute ", "in the café", " écoute"),
            joined(2, " écoute ")
        );
    }

    #[test]
    fn only_a_mac_hears_dictations_again() {
        assert!(offered(Os::Mac));
        assert!(!offered(Os::Linux));
        assert!(!offered(Os::Windows));
    }
}
