//! The unusual words agents said aloud lately: names, acronyms and the
//! like, picked out of what each `say` was sent, so a dictation that
//! answers one is heard with them. Kept in memory alone, most recent
//! first, each for `KEPT` after it was last said, and never written
//! anywhere or logged: a restart forgets them.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a term is kept after an agent last said it.
pub const KEPT: Duration = Duration::from_secs(10 * 60);
/// The most terms kept.
pub const MOST: usize = 30;

/// The terms agents said, shared by say, which notes them, and listen,
/// which hears dictations with them. Cheap to clone; every clone shares
/// them.
#[derive(Clone, Default)]
pub struct Spoken(Arc<Mutex<Vec<(String, Instant)>>>);

impl Spoken {
    /// Notes the terms of `text`, as an agent sent it to be said.
    pub fn said(&self, text: &str) {
        self.said_at(text, Instant::now());
    }

    /// The terms kept, most recently said first.
    pub fn terms(&self) -> Vec<String> {
        self.terms_at(Instant::now())
    }

    fn said_at(&self, text: &str, now: Instant) {
        let said = terms(text);
        if said.is_empty() {
            return;
        }
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|(term, _)| !said.iter().any(|s| s.to_lowercase() == term.to_lowercase()));
        kept.splice(0..0, said.into_iter().map(|term| (term, now)));
        kept.truncate(MOST);
    }

    fn terms_at(&self, now: Instant) -> Vec<String> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|(_, said)| now.saturating_duration_since(*said) <= KEPT);
        kept.iter().map(|(term, _)| term.clone()).collect()
    }
}

/// The unusual words of `text`, in order, each once: a word capitalised
/// within a sentence, an acronym, or one in mixed case. Not "I", a
/// contraction, anything with a digit, or a word capitalised only because
/// it starts a sentence.
pub fn terms(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut starts = true;
    for word in text.split_whitespace() {
        let starting = starts;
        starts = word.ends_with(['.', '!', '?', ':']);
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        let word = word
            .strip_suffix("'s")
            .or_else(|| word.strip_suffix("\u{2019}s"))
            .unwrap_or(word);
        if word.contains(['\'', '\u{2019}']) || word.contains(|c: char| c.is_numeric()) {
            continue;
        }
        let mut chars = word.chars();
        let Some(first) = chars.next() else { continue };
        // Capitals past the first: an acronym or a name in mixed case.
        let inner = chars.any(char::is_uppercase);
        let named = first.is_uppercase() && !starting && word != "I";
        if (inner || named)
            && !found
                .iter()
                .any(|f| f.to_lowercase() == word.to_lowercase())
        {
            found.push(word.to_string());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_acronyms_and_mixed_case_are_picked_out() {
        assert_eq!(
            terms("Sure, I moved it to Hetzner and the API is up."),
            ["Hetzner", "API"]
        );
        assert_eq!(
            terms("Done. The VoiceInk build runs on macOS and the iPhone."),
            ["VoiceInk", "macOS", "iPhone"]
        );
        assert_eq!(
            terms("NVIDIA's Parakeet heard you."),
            ["NVIDIA", "Parakeet"]
        );
        assert_eq!(
            terms("ask (Gülsu) about \"Kokoro\", then Herdr!"),
            ["Gülsu", "Kokoro", "Herdr"]
        );
    }

    #[test]
    fn ordinary_words_are_not() {
        assert!(terms("Done. It works now, I think.").is_empty());
        assert!(terms("That's fixed! Where's the rest? Here: all of it.").is_empty());
        assert!(terms("I'm on it, I'll say when it's done.").is_empty());
        assert!(terms("Took 3 tries and 250 ms on the M4, 2X faster.").is_empty());
        assert!(terms("all lower case, nothing here").is_empty());
        assert!(terms("").is_empty());
    }

    #[test]
    fn a_term_said_twice_is_one() {
        assert_eq!(terms("the API and the api and the API"), ["API"]);
    }

    #[test]
    fn the_latest_said_come_first() {
        let spoken = Spoken::default();
        let now = Instant::now();
        spoken.said_at("ask Herdr about Kokoro", now);
        spoken.said_at("the Hetzner box", now + Duration::from_secs(1));
        assert_eq!(
            spoken.terms_at(now + Duration::from_secs(2)),
            ["Hetzner", "Herdr", "Kokoro"]
        );
        // Said again, in another case, it moves up as said last.
        spoken.said_at("then herdr, no, HERDR", now + Duration::from_secs(3));
        assert_eq!(
            spoken.terms_at(now + Duration::from_secs(4)),
            ["HERDR", "Hetzner", "Kokoro"]
        );
    }

    #[test]
    fn a_term_goes_once_kept_long_enough_since_last_said() {
        let spoken = Spoken::default();
        let now = Instant::now();
        spoken.said_at("ask Herdr about Kokoro", now);
        spoken.said_at("and Herdr again", now + Duration::from_secs(60));
        assert_eq!(spoken.terms_at(now + KEPT), ["Herdr", "Kokoro"]);
        assert_eq!(
            spoken.terms_at(now + KEPT + Duration::from_secs(1)),
            ["Herdr"]
        );
        assert!(
            spoken
                .terms_at(now + KEPT + Duration::from_secs(61))
                .is_empty()
        );
    }

    #[test]
    fn only_the_latest_are_kept() {
        let spoken = Spoken::default();
        let now = Instant::now();
        for i in 0..MOST + 5 {
            let name = format!("the Name{} one", "x".repeat(i + 1));
            spoken.said_at(&name, now + Duration::from_millis(i as u64));
        }
        let kept = spoken.terms_at(now + Duration::from_secs(1));
        assert_eq!(kept.len(), MOST);
        assert_eq!(kept[0], format!("Name{}", "x".repeat(MOST + 5)));
        assert_eq!(kept[MOST - 1], format!("Name{}", "x".repeat(6)));
    }
}
