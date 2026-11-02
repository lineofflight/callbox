//! Words English's pack says wrong, each respelled as Pocket should read
//! it: the ones a run of Hacker News' most posted words through Pocket,
//! heard back by Parakeet and then by ear, found it missed; and live,
//! which it reads as in "where they live" where it is said as in "go
//! live". The user's vocabulary wins over any of them.

use crate::language::Language;

/// Each word, then what Pocket reads in its place.
pub const ENGLISH: &[(&str, &str)] = &[
    ("arXiv", "archive"),
    ("Bitwarden", "bit warden"),
    ("Godot", "go-doh"),
    ("Herdr", "herder"),
    ("Homelab", "home lab"),
    ("htmx", "H T M X"),
    ("kubectl", "kube control"),
    ("LiveView", "lyive view"),
    ("LoRA", "lora"),
    ("mRNA", "M R N A"),
    ("OAuth", "oh-auth"),
    ("Ollama", "oh-lah-ma"),
    ("pnpm", "P N P M"),
    ("PoC", "P O C"),
    ("read-only", "reed-only"),
    ("rustc", "rust C"),
    ("stdin", "standard in"),
    ("stdout", "standard out"),
    ("Thiel", "teal"),
    ("tmux", "tee mux"),
    ("Twilio", "twill-ee-oh"),
    ("WASM", "wazum"),
    ("xkcd", "X K C D"),
    ("zsh", "Z shell"),
];

/// `user`'s respellings, then, in English, each of `ENGLISH` whose word
/// the user does not respell, in any case.
pub fn with_built_in(mut user: Vec<(String, String)>, language: Language) -> Vec<(String, String)> {
    if language != Language::English {
        return user;
    }
    let mine: Vec<String> = user.iter().map(|(term, _)| term.to_lowercase()).collect();
    user.extend(
        ENGLISH
            .iter()
            .filter(|(term, _)| !mine.contains(&term.to_lowercase()))
            .map(|(term, said)| (term.to_string(), said.to_string())),
    );
    user
}

/// The words after which live is said as in "go live", which English's
/// pack, heard by ear, reads as in "where they live": a form of be or go,
/// and "and", as in "done and live", where the verb seldom follows in what
/// agents say. A word ending in 's or 're is one of be's too.
const BEFORE_LIVE: &[&str] = &[
    "is", "isn't", "are", "aren't", "was", "wasn't", "were", "weren't", "be", "been", "being",
    "go", "goes", "going", "gone", "went", "and",
];
/// A word that may stand between one of `BEFORE_LIVE` and live.
const BETWEEN: &[&str] = &[
    "now",
    "already",
    "still",
    "not",
    "also",
    "finally",
    "officially",
];

/// `text`, in English, with live respelled where it is said as in "go
/// live": after one of `BEFORE_LIVE`, or starting a sentence. Left as it
/// is if `respellings`, the user's among them, respell live themselves.
pub fn live(text: &str, language: Language, respellings: &[(String, String)]) -> String {
    if language != Language::English
        || respellings
            .iter()
            .any(|(term, _)| term.eq_ignore_ascii_case("live"))
    {
        return text.to_string();
    }
    // ASCII lowercase keeps every byte where it was.
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (i, _) in lower.match_indices("live") {
        let whole = !text[..i].ends_with(char::is_alphanumeric)
            && !text[i + 4..].starts_with(char::is_alphanumeric);
        if whole && said_as_in_five(&lower[..i]) {
            out.push_str(&text[last..i]);
            out.push_str(if text[i..].starts_with('L') {
                "Lyive"
            } else {
                "lyive"
            });
            last = i + 4;
        }
    }
    out.push_str(&text[last..]);
    out
}

/// Whether live after `before`, lowercased, is said as in "go live".
fn said_as_in_five(before: &str) -> bool {
    let before = before.trim_end();
    if before.is_empty() || before.ends_with(['.', '!', '?']) {
        return true;
    }
    let mut words = before.rsplit(' ');
    let mut word = words.next().unwrap_or_default();
    if BETWEEN.contains(&word) {
        word = words.next().unwrap_or_default();
    }
    // "Let's live with it" is the verb.
    BEFORE_LIVE.contains(&word)
        || (word.ends_with("'s") || word.ends_with("'re")) && word != "let's"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::pocket::text::prepare;
    use Language::{English, French};

    fn pair(term: &str, said: &str) -> (String, String) {
        (term.to_string(), said.to_string())
    }

    #[test]
    fn english_reads_the_words_it_says_wrong_respelled() {
        let respellings = with_built_in(Vec::new(), English);
        assert_eq!(
            prepare(
                "Pipe stdin through tmux, then check OAuth.",
                English,
                &respellings
            ),
            "Pipe standard in through tee mux, then check oh-auth."
        );
        assert_eq!(
            prepare("Phoenix LiveView runs on Godot.", English, &respellings),
            "Phoenix lyive view runs on go-doh."
        );
        assert_eq!(
            prepare("The volume is mounted read-only.", English, &respellings),
            "The volume is mounted reed-only."
        );
    }

    #[test]
    fn live_after_be_go_or_and_or_starting_a_sentence_is_said_as_in_go_live() {
        let respellings = with_built_in(Vec::new(), English);
        for (text, said) in [
            (
                "The fix is live in production.",
                "The fix is lyive in production.",
            ),
            (
                "The site went live an hour ago.",
                "The site went lyive an hour ago.",
            ),
            ("The new build is now live.", "The new build is now lyive."),
            (
                "Once it\u{2019}s live, it goes away.",
                "Once it's lyive, it goes away.",
            ),
            ("It isn't live yet.", "It isn't lyive yet."),
            ("Live reload picks it up.", "Lyive reload picks it up."),
            ("Done. Live reload is on.", "Done. Lyive reload is on."),
            ("Done and live.", "Done and lyive."),
            ("Merged, built and live.", "Merged, built and lyive."),
            ("Everything's live now.", "Everything's lyive now."),
            ("The site\u{2019}s live.", "The site's lyive."),
            ("We're live.", "We're lyive."),
        ] {
            assert_eq!(prepare(text, English, &respellings), said);
        }
    }

    #[test]
    fn live_as_in_where_they_live_is_left_alone() {
        let respellings = with_built_in(Vec::new(), English);
        for text in [
            "Where do the config files live now?",
            "I can live with that.",
            "Let's live with it.",
            "It is, live or not.",
            "Watch the live demo first.",
            "It's alive, and it lives on.",
        ] {
            assert_eq!(prepare(text, English, &respellings), text);
        }
        assert_eq!(prepare("C'est live.", French, &[]), "C'est live.");
    }

    #[test]
    fn the_user_s_live_wins() {
        let respellings = with_built_in(vec![pair("Live", "liv")], English);
        assert_eq!(
            prepare("The fix is live.", English, &respellings),
            "The fix is liv."
        );
    }

    #[test]
    fn the_user_s_respelling_wins_in_any_case() {
        let respellings = with_built_in(vec![pair("TMUX", "tea mux")], English);
        assert!(respellings.contains(&pair("TMUX", "tea mux")));
        assert!(!respellings.iter().any(|(term, _)| term == "tmux"));
        assert!(respellings.contains(&pair("stdin", "standard in")));
    }

    #[test]
    fn other_languages_read_only_the_user_s() {
        let user = vec![pair("mise", "meez")];
        assert_eq!(with_built_in(user.clone(), French), user);
    }

    /// As the vocabulary takes them: one word, in letters with single
    /// hyphens inside, each once.
    #[test]
    fn each_word_is_one_word_in_letters_once() {
        let mut seen = std::collections::HashSet::new();
        for (term, said) in ENGLISH {
            assert!(
                term.split('-')
                    .all(|part| !part.is_empty() && part.chars().all(char::is_alphabetic)),
                "{term}"
            );
            assert!(!said.is_empty(), "{term}");
            assert!(seen.insert(term.to_lowercase()), "{term} twice");
        }
    }
}
