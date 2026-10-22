//! `vocabulary.txt`, which say reads too, in `common::vocabulary`'s
//! format: words the recogniser has never heard, each with the ways it
//! mishears them.
//!
//! ```text
//! # comments start with a hash
//! Herdr: herder, hurder
//! VoiceInk: voice ink, voice sync
//! Ghostty, Kokoro
//! ```
//!
//! Each alias, and the term itself, is replaced by the term as written
//! wherever it is heard as a whole word, whatever its case. Agents read a
//! misheard word in context, so only names with no English look-alike are
//! worth listing.

use common::vocabulary::{Entry, entries};
use std::path::Path;

/// One replacement: the lowercased words heard, and what to type instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub heard: Vec<String>,
    pub term: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Vocabulary {
    rules: Vec<Rule>,
}

impl Vocabulary {
    pub fn parse(text: &str) -> Vocabulary {
        let mut rules: Vec<Rule> = Vec::new();
        for Entry { term, said } in entries(text).entries {
            let sources = std::iter::once(&term).chain(&said);
            for source in sources {
                // A form with punctuation around its letters, as C++ or .NET
                // has, is never heard as written; stripped, it would take
                // over the plain word ("plan C" typed "plan C++"). A
                // pronunciation for say, /ˌɛnʤɪnˈɛks/, is one such.
                if source
                    .split_whitespace()
                    .any(|w| normalise(w) != w.to_lowercase())
                {
                    continue;
                }
                let heard: Vec<String> = source.split_whitespace().map(normalise).collect();
                if heard.iter().any(String::is_empty) {
                    continue;
                }
                // The first listing of a heard form wins.
                if !rules.iter().any(|r| r.heard == heard) {
                    rules.push(Rule {
                        heard,
                        term: term.clone(),
                    });
                }
            }
        }
        // Longest first, so "clawed code" is tried before "clawed".
        rules.sort_by_key(|r| std::cmp::Reverse(r.heard.len()));
        Vocabulary { rules }
    }

    /// Read `path`; a missing file is an empty vocabulary.
    pub fn load(path: &Path) -> Vocabulary {
        std::fs::read_to_string(path)
            .map(|t| Vocabulary::parse(&t))
            .unwrap_or_default()
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// The most words any rule spans.
    pub fn longest(&self) -> usize {
        self.rules.first().map_or(1, |r| r.heard.len())
    }
}

/// A word as matched: lowercased, without the punctuation around it.
pub fn normalise(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_and_aliases() {
        let v = Vocabulary::parse("# names\nHerdr: herder, hurder\nGhostty\n\n");
        let mut got: Vec<(String, String)> = v
            .rules()
            .iter()
            .map(|r| (r.heard.join(" "), r.term.clone()))
            .collect();
        got.sort();
        assert_eq!(
            got,
            [
                ("ghostty".into(), "Ghostty".into()),
                ("herder".into(), "Herdr".into()),
                ("herdr".into(), "Herdr".into()),
                ("hurder".into(), "Herdr".into()),
            ]
        );
    }

    #[test]
    fn longest_rules_come_first() {
        let v = Vocabulary::parse("Claude: clawed\nClaude Code: cloud code, clawed code\n");
        assert_eq!(v.longest(), 2);
        assert_eq!(v.rules()[0].heard.len(), 2);
    }

    #[test]
    fn empty_and_missing() {
        assert_eq!(Vocabulary::parse("").longest(), 1);
        assert!(
            Vocabulary::load(Path::new("/nonexistent/vocabulary.txt"))
                .rules()
                .is_empty()
        );
    }

    #[test]
    fn a_heard_form_listed_twice_keeps_the_first() {
        let v = Vocabulary::parse("Herdr: herder\nHerder\n");
        let herder: Vec<_> = v.rules().iter().filter(|r| r.heard == ["herder"]).collect();
        assert_eq!(herder.len(), 1);
        assert_eq!(herder[0].term, "Herdr");
    }

    #[test]
    fn a_term_with_symbols_is_matched_only_by_its_aliases() {
        let v = Vocabulary::parse("C++: see plus plus\n.NET: dot net\n");
        let heard: Vec<String> = v.rules().iter().map(|r| r.heard.join(" ")).collect();
        assert!(heard.contains(&"see plus plus".to_string()), "{heard:?}");
        assert!(heard.contains(&"dot net".to_string()), "{heard:?}");
        assert!(!heard.iter().any(|h| h == "c" || h == "net"), "{heard:?}");
    }

    #[test]
    fn normalise_strips_punctuation_and_case() {
        assert_eq!(normalise("Herder,"), "herder");
        assert_eq!(normalise("\"Anti-Gravity!\""), "anti-gravity");
    }

    #[test]
    fn a_line_of_terms_is_each_of_them() {
        let v = Vocabulary::parse("Ghostty, Kokoro\nnginx: /ˌɛnʤɪnˈɛks/\n");
        let terms: Vec<&str> = v.rules().iter().map(|r| r.term.as_str()).collect();
        assert_eq!(terms, ["Ghostty", "Kokoro", "nginx"]);
    }
}
