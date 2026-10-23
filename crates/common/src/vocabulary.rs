//! The vocabulary file's format, which say and listen both read. A line
//! holds terms split by commas, or terms, a colon, and the ways the last
//! of them is said, split by commas:
//!
//! ```text
//! Herdr: herder, hurder
//! nginx: /ˌɛnʤɪnˈɛks/
//! Ghostty, Kokoro
//! Zed, Codex: co decks
//! ```
//!
//! What a way of saying it means is each part's to decide.

use std::collections::HashSet;

/// Terms past this many are ignored.
pub const MAX_TERMS: usize = 200;

/// A term and the ways it is said, if the file gives any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub term: String,
    pub said: Vec<String>,
}

/// What a vocabulary file holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entries {
    pub entries: Vec<Entry>,
    /// Whether terms past `MAX_TERMS` were dropped.
    pub capped: bool,
}

/// The entries in `text`. A line splits at its first colon: the terms
/// before it, and the ways the last of them is said after it. Pieces are
/// trimmed; blank ones, `#` comments and lines, and a term repeated in any
/// casing are skipped, and only the first `MAX_TERMS` terms count. A term
/// commented out takes the ways it is said with it.
pub fn entries(text: &str) -> Entries {
    let mut seen = HashSet::new();
    let mut found = Entries::default();
    for line in text.split(is_newline) {
        if line.trim_start().starts_with('#') {
            continue;
        }
        let (terms, said) = line.split_once(':').unwrap_or((line, ""));
        // Comments count here, so that one takes what is said after it.
        let terms: Vec<&str> = terms
            .split(',')
            .map(str::trim)
            .filter(|term| !term.is_empty())
            .collect();
        for (i, term) in terms.iter().enumerate() {
            if term.starts_with('#') || !seen.insert(term.to_lowercase()) {
                continue;
            }
            if found.entries.len() == MAX_TERMS {
                found.capped = true;
                return found;
            }
            let said = if i + 1 == terms.len() {
                pieces(said).map(String::from).collect()
            } else {
                Vec::new()
            };
            found.entries.push(Entry {
                term: term.to_string(),
                said,
            });
        }
    }
    found
}

/// The pieces of `text` between commas, trimmed, without blank ones or
/// comments.
fn pieces(text: &str) -> impl Iterator<Item = &str> {
    text.split(',')
        .map(str::trim)
        .filter(|piece| !piece.is_empty() && !piece.starts_with('#'))
}

/// Line breaks as Swift's `Character.isNewline` counts them, so a file
/// reads the same as in OpenWhisperer.
fn is_newline(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{0B}' | '\u{0C}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_terms_or_a_term_and_how_it_is_said() {
        let e = entries(
            "# names\nHerdr: herder, hurder\nmise: meez\nGhostty, Kokoro\nnginx: /ˌɛnʤɪnˈɛks/\na, b: c\n\n",
        );
        let got: Vec<(&str, Vec<&str>)> = e
            .entries
            .iter()
            .map(|e| (e.term.as_str(), e.said.iter().map(String::as_str).collect()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("Herdr", vec!["herder", "hurder"]),
                ("mise", vec!["meez"]),
                ("Ghostty", vec![]),
                ("Kokoro", vec![]),
                ("nginx", vec!["/ˌɛnʤɪnˈɛks/"]),
                ("a", vec![]),
                ("b", vec!["c"]),
            ]
        );
        assert!(!e.capped);
    }

    #[test]
    fn a_term_listed_twice_keeps_its_first_listing_in_any_case() {
        let e = entries("Herdr: herder\nherdr: hurder\n");
        assert_eq!(e.entries.len(), 1);
        assert_eq!(e.entries[0].said, vec!["herder"]);
    }

    #[test]
    fn a_term_commented_out_takes_the_ways_it_is_said_with_it() {
        let e = entries("Kokoro, #Adweek: ad week\n");
        assert_eq!(
            e.entries,
            vec![Entry {
                term: "Kokoro".into(),
                said: vec![]
            }]
        );
    }

    #[test]
    fn only_the_first_200_terms_count() {
        let text: String = (0..201).map(|i| format!("term{i}\n")).collect();
        let e = entries(&text);
        assert_eq!(e.entries.len(), MAX_TERMS);
        assert!(e.capped);
    }
}
