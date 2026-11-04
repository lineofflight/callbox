//! Words English's pack says wrong, each respelled as Pocket should read
//! it: the ones a run of Hacker News' most posted words through Pocket,
//! heard back by Parakeet and then by ear, found it missed; and words
//! said two ways, such as live, that it reads in the wrong sense in some
//! places, found by ear. The user's vocabulary wins over any of them.

use crate::language::Language;

/// Each word, then what Pocket reads in its place.
pub const ENGLISH: &[(&str, &str)] = &[
    ("arXiv", "archive"),
    ("Bitwarden", "bit warden"),
    ("Godot", "go-doh"),
    ("Herdr", "herder"),
    ("Homelab", "home lab"),
    ("htmx", "H T M X"),
    // As in "not valid": agents never mean the other.
    ("invalid", "in-valid"),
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
    // Heard by ear, as agents say it of themselves.
    ("subagent", "sub agent"),
    ("subagents", "sub agents"),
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

/// Words said two ways that English's pack, heard by ear, reads in the
/// wrong sense in some places, tried in order: each word; what it reads
/// in that sense; the words right before it that mean that sense, where
/// `""` is a sentence's start and a word starting with an apostrophe ends
/// one, as `'s` ends "it's"; and the words, one of which must follow it,
/// none if any may.
const SENSES: &[(&str, &str, &[&str], &[&str])] = &[
    ("live", "lyive", BEFORE_LIVE, &[]),
    // As in tiny, not "a minute".
    ("minute", "my-newt", BE, &[]),
    // The noun, read as the verb after these.
    ("attribute", "at-tribute", &["that", "this"], &[]),
    // The verbs, read as nouns after these, and starting a sentence before
    // what they act on, as in "Record a clip".
    ("estimate", "esti-mate", &["i'd", "we'd"], &[]),
    ("estimate", "esti-mate", &[""], OBJECT),
    ("delegate", "dele-gate", &[""], OBJECT),
    ("present", "prih-zent", &[""], OBJECT),
    ("record", "re-cord", &[""], OBJECT),
    ("separate", "separ-ate", &[""], OBJECT),
    ("tear", "tare", &[""], OBJECT),
    ("wind", "wined", &[""], OBJECT),
];

/// The forms of be.
const BE: &[&str] = &[
    "is", "isn't", "are", "aren't", "was", "wasn't", "were", "weren't", "be", "been", "being",
    "'s", "'re",
];

/// Where live is said as in "go live": starting a sentence, after a form
/// of be or go, and after "and", as in "done and live", where the verb
/// seldom follows in what agents say.
const BEFORE_LIVE: &[&str] = &[
    "", "is", "isn't", "are", "aren't", "was", "wasn't", "were", "weren't", "be", "been", "being",
    "'s", "'re", "go", "goes", "going", "gone", "went", "and",
];

/// What follows a verb that starts a sentence, as "a" in "Record a clip",
/// and not the noun, as "count" in "Record count".
const OBJECT: &[&str] = &[
    "the", "a", "an", "it", "them", "this", "that", "these", "those", "each", "every", "both",
    "all", "your", "my", "our", "their", "its", "down", "up", "out",
];

/// A word that may stand between a word of `SENSES` and the one before it
/// that means its sense.
const BETWEEN: &[&str] = &[
    "now",
    "already",
    "still",
    "not",
    "also",
    "finally",
    "officially",
];

/// `text`, in English, with each word of `SENSES` respelled where it is
/// meant in a sense the pack reads wrong there. A word is left as it is
/// if `respellings`, the user's among them, respell it themselves.
pub fn senses(text: &str, language: Language, respellings: &[(String, String)]) -> String {
    if language != Language::English {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (start, c.is_alphanumeric()) {
            (None, true) => start = Some(i),
            (Some(s), false) => {
                start = None;
                let word = &text[s..i];
                let Some((_, said, ..)) = SENSES.iter().find(|(term, _, before, after)| {
                    term.eq_ignore_ascii_case(word)
                        && !respellings
                            .iter()
                            .any(|(mine, _)| mine.eq_ignore_ascii_case(term))
                        && follows(&text[..s], before)
                        && precedes(&text[i..], after)
                }) else {
                    continue;
                };
                out.push_str(&text[last..s]);
                let mut said = said.chars();
                if word.starts_with(char::is_uppercase) {
                    out.extend(said.next().map(|c| c.to_ascii_uppercase()));
                }
                out.extend(said);
                last = i;
            }
            _ => {}
        }
    }
    out.push_str(&text[last..]);
    out
}

/// Whether `before`, the text before a word, ends in one of `words`.
fn follows(before: &str, words: &[&str]) -> bool {
    let (last, rest) = word_before(before);
    let mut last = last.to_ascii_lowercase();
    if BETWEEN.contains(&last.as_str()) {
        last = word_before(rest).0.to_ascii_lowercase();
    }
    words.iter().any(|word| {
        *word == last
            // "Let's live with it" is the verb.
            || word.starts_with('\'') && last.ends_with(word) && last != "let's"
    })
}

/// Whether `after`, the text after a word, starts with one of `words`, or
/// `words` is empty.
fn precedes(after: &str, words: &[&str]) -> bool {
    words.is_empty()
        || after
            .strip_prefix(' ')
            .and_then(|after| after.split(' ').next())
            .map(|next| next.trim_end_matches(|c: char| !c.is_alphanumeric()))
            .is_some_and(|next| words.iter().any(|word| word.eq_ignore_ascii_case(next)))
}

/// The last word of `before`, `""` if a sentence starts after it, and
/// what comes before that word.
fn word_before(before: &str) -> (&str, &str) {
    let before = before.trim_end();
    if before.is_empty() || before.ends_with(['.', '!', '?']) {
        return ("", "");
    }
    let start = before.rfind(' ').map_or(0, |i| i + 1);
    (&before[start..], &before[..start])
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
    fn invalid_is_said_as_agents_mean_it() {
        let respellings = with_built_in(Vec::new(), English);
        assert_eq!(
            prepare("That's an invalid path.", English, &respellings),
            "That's an in-valid path."
        );
    }

    #[test]
    fn subagents_are_said_as_two_words() {
        let respellings = with_built_in(Vec::new(), English);
        assert_eq!(
            prepare(
                "Two subagents finished and one subagent failed.",
                English,
                &respellings
            ),
            "Two sub agents finished and one sub agent failed."
        );
    }

    #[test]
    fn a_verb_starting_a_sentence_before_its_object_is_said_as_the_verb() {
        let respellings = with_built_in(Vec::new(), English);
        for (text, said) in [
            (
                "Wind down the old workers first.",
                "Wined down the old workers first.",
            ),
            (
                "Tear it out and start again.",
                "Tare it out and start again.",
            ),
            (
                "Separate the parsing from the rest.",
                "Separ-ate the parsing from the rest.",
            ),
            ("Estimate the size first.", "Esti-mate the size first."),
            ("Delegate the tests.", "Dele-gate the tests."),
            ("Done. Record a short clip.", "Done. Re-cord a short clip."),
            ("Present both choices.", "Prih-zent both choices."),
        ] {
            assert_eq!(prepare(text, English, &respellings), said);
        }
    }

    #[test]
    fn a_word_in_a_sense_pocket_reads_wrong_after_some_words_is_respelled_there() {
        let respellings = with_built_in(Vec::new(), English);
        for (text, said) in [
            ("I'd estimate an hour.", "I'd esti-mate an hour."),
            (
                "That attribute is deprecated.",
                "That at-tribute is deprecated.",
            ),
            ("This attribute is new.", "This at-tribute is new."),
            ("The difference is minute.", "The difference is my-newt."),
            (
                "There are minute differences.",
                "There are my-newt differences.",
            ),
            ("It's minute.", "It's my-newt."),
        ] {
            assert_eq!(prepare(text, English, &respellings), said);
        }
    }

    #[test]
    fn those_words_are_left_alone_in_the_sense_pocket_reads_right() {
        let respellings = with_built_in(Vec::new(), English);
        for text in [
            "Separate files would help.",
            "Separate, then merge.",
            "Record count is wrong.",
            "Present in every build.",
            "We should separate the two.",
            "I'll record the timings.",
            "My estimate is an hour.",
            "The class attribute is missing.",
            "I'd attribute it to the cache.",
            "Give it a minute.",
            "It is a minute past.",
            "Let the jobs wind down.",
        ] {
            assert_eq!(prepare(text, English, &respellings), text);
        }
    }

    #[test]
    fn the_user_s_word_wins_over_its_sense() {
        let respellings = with_built_in(vec![pair("separate", "sep-rit")], English);
        assert_eq!(
            prepare("Separate the parsing.", English, &respellings),
            "Sep-rit the parsing."
        );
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
