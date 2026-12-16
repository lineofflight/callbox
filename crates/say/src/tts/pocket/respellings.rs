//! Words English's pack says wrong, each respelled as Pocket should read
//! it: the ones a run of Hacker News' most posted words through Pocket,
//! heard back by Parakeet and then by ear, found it missed. The user's
//! vocabulary wins over any of them.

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
    // Said as massaging where it starts a sentence: the pack spells
    // "Messaging" out, Me-s-s-ag-ing.
    ("messaging", "message-ing"),
    ("mRNA", "M R N A"),
    ("OAuth", "oh-auth"),
    ("Ollama", "oh-lah-ma"),
    ("pnpm", "P N P M"),
    ("PoC", "P O C"),
    ("read-only", "reed-only"),
    // Not "read me", which the pack says as "red me" inside a sentence,
    // and "mes" it says as mess.
    ("README", "reed me"),
    ("READMEs", "reed meez"),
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
    fn readme_is_said_as_two_words_in_any_case() {
        let respellings = with_built_in(Vec::new(), English);
        for (text, said) in [
            (
                "Those README bullets are trimmed.",
                "Those reed me bullets are trimmed.",
            ),
            ("The Readme and the readme.", "The reed me and the reed me."),
            ("Both READMEs agree.", "Both reed meez agree."),
        ] {
            assert_eq!(prepare(text, English, &respellings), said);
        }
    }

    #[test]
    fn a_word_said_two_ways_is_left_as_written() {
        let respellings = with_built_in(Vec::new(), English);
        for text in ["The fix is live.", "Separate the parsing."] {
            assert_eq!(prepare(text, English, &respellings), text);
        }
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
    fn messaging_is_not_said_as_massaging() {
        let respellings = with_built_in(Vec::new(), English);
        assert_eq!(
            prepare("Messaging the orchestrator.", English, &respellings),
            "Message-ing the orchestrator."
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
