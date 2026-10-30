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
    ("kubectl", "kube control"),
    ("LiveView", "lyive view"),
    ("LoRA", "lora"),
    ("mRNA", "M R N A"),
    ("OAuth", "oh-auth"),
    ("Ollama", "oh-lah-ma"),
    ("pnpm", "P N P M"),
    ("PoC", "P O C"),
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

    /// As the vocabulary takes them: one word, in letters, each once.
    #[test]
    fn each_word_is_one_word_in_letters_once() {
        let mut seen = std::collections::HashSet::new();
        for (term, said) in ENGLISH {
            assert!(term.chars().all(char::is_alphabetic), "{term}");
            assert!(!said.is_empty(), "{term}");
            assert!(seen.insert(term.to_lowercase()), "{term} twice");
        }
    }
}
