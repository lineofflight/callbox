//! The vocabulary file's format, which say and listen both read. A line
//! holds terms split by commas, or terms, a colon, and the ways the last
//! of them is said, split by commas:
//!
//! ```text
//! Herdr: herder, hurder
//! nginx: /ˌɛnʤɪnˈɛks/
//! Ghostty, Kokoro
//! Zed, Codex: co decks
//! Gülsu: goolsu, ~girls
//! ```
//!
//! What a way of saying it means is each part's to decide. One marked
//! `~` is a word of its own the term is misheard as: only listen reads
//! it, and takes it for the term only where the audio says so.

use std::collections::HashSet;

/// Terms past this many are ignored.
pub const MAX_TERMS: usize = 200;

/// Marks a way of saying a term as what it is misheard as.
pub const SOUND: char = '~';

/// A term and the ways it is said, if the file gives any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub term: String,
    pub said: Vec<String>,
    /// The ways marked `~`, without the mark: what it is misheard as,
    /// each a word, or words, of its own.
    pub sounds: Vec<String>,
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
/// commented out takes the ways it is said with it. A way that starts
/// with `SOUND` is one of the term's `sounds`, not of the ways it is said.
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
            let ways = if i + 1 == terms.len() { said } else { "" };
            let (sounds, said): (Vec<&str>, Vec<&str>) =
                pieces(ways).partition(|way| way.starts_with(SOUND));
            found.entries.push(Entry {
                term: term.to_string(),
                said: said.into_iter().map(String::from).collect(),
                sounds: sounds
                    .into_iter()
                    .map(|way| way.trim_start_matches(SOUND).trim().to_string())
                    .filter(|way| !way.is_empty())
                    .collect(),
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
pub fn is_newline(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{0B}' | '\u{0C}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each term with the ways it is said.
    fn said(e: &Entries) -> Vec<(&str, Vec<&str>)> {
        e.entries
            .iter()
            .map(|e| (e.term.as_str(), e.said.iter().map(String::as_str).collect()))
            .collect()
    }

    #[test]
    fn a_way_marked_with_a_tilde_is_what_the_term_is_misheard_as() {
        let e =
            entries("Gülsu: goolsu, ~girls, gilisuo,~ gulsa\nVoiceInk: ~voice ink\nZed: ~, ~ \n");
        assert_eq!(
            said(&e),
            vec![
                ("Gülsu", vec!["goolsu", "gilisuo"]),
                ("VoiceInk", vec![]),
                ("Zed", vec![]),
            ]
        );
        let sounds: Vec<&[String]> = e.entries.iter().map(|e| &e.sounds[..]).collect();
        assert_eq!(sounds[0], ["girls", "gulsa"]);
        assert_eq!(sounds[1], ["voice ink"]);
        assert!(sounds[2].is_empty(), "a mark alone marks nothing");
    }

    #[test]
    fn a_line_is_terms_or_a_term_and_how_it_is_said() {
        let e = entries(
            "# names\nHerdr: herder, hurder\nmise: meez\nGhostty, Kokoro\nnginx: /ˌɛnʤɪnˈɛks/\na, b: c\n\n",
        );
        let got = said(&e);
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
                said: vec![],
                sounds: vec![],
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
