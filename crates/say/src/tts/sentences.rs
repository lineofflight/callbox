//! Where an utterance breaks into pieces that are synthesised one at a
//! time, so the first can play while the next is made: after each sentence,
//! and inside a sentence too long to wait for, after its clauses.

/// A piece of an utterance, its punctuation kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece<'a> {
    pub text: &'a str,
    /// Whether a sentence ends here, rather than a clause.
    pub ends_sentence: bool,
}

/// A sentence longer than this, in characters, is broken at its clauses.
const LONG: usize = 150;

/// Words that a full stop follows without ending the sentence, lowercased.
const ABBREVIATIONS: [&str; 22] = [
    "approx", "dept", "dott", "dr", "dra", "fig", "ing", "jr", "mlle", "mme", "mr", "mrs", "ms",
    "prof", "sig", "sr", "sra", "srta", "st", "ud", "uds", "vs",
];

/// `text` in the pieces it is spoken in, in order.
pub fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    for sentence in sentences(text) {
        let parts = clauses(sentence, LONG);
        let n = parts.len();
        out.extend(parts.into_iter().enumerate().map(|(i, text)| Piece {
            text,
            ends_sentence: i + 1 == n,
        }));
    }
    out
}

/// Marks that end a sentence before a space or the end of the text.
fn is_stop(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…')
}

/// Closing quotes and brackets, which stay with the sentence they close.
fn is_closing(c: char) -> bool {
    matches!(c, '"' | '\'' | '”' | '’' | '»' | '›' | ')' | ']' | '}')
}

/// `text` split after each sentence end, trimmed. A piece with nothing to
/// say joins the sentence before it, or the one after if it comes first.
fn sentences(text: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let byte = |i: usize| chars.get(i).map_or(text.len(), |&(b, _)| b);
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i].1;
        if !is_stop(c) {
            i += 1;
            continue;
        }
        let mut end = i;
        while end < chars.len() && is_stop(chars[end].1) {
            end += 1;
        }
        let after = closed(&chars, end);
        let says = |to: usize| {
            text[byte(start)..byte(to)]
                .chars()
                .any(char::is_alphanumeric)
        };
        if ends_here(&chars, start, i, end, after) && (says(after) || !ranges.is_empty()) {
            push(&mut ranges, text, byte(start), byte(after));
            start = after;
        }
        i = after;
    }
    push(&mut ranges, text, byte(start), text.len());
    ranges.into_iter().map(|(a, b)| text[a..b].trim()).collect()
}

/// Adds `text[from..to]` as a sentence, or to the one before when it has
/// nothing to say.
fn push(ranges: &mut Vec<(usize, usize)>, text: &str, from: usize, to: usize) {
    let piece = &text[from..to];
    if piece.trim().is_empty() {
        return;
    }
    match ranges.last_mut() {
        Some(last) if !piece.chars().any(char::is_alphanumeric) => last.1 = to,
        _ => ranges.push((from, to)),
    }
}

/// Past the closing quotes and brackets from `k`, and a French space
/// before a closing guillemet.
fn closed(chars: &[(usize, char)], mut k: usize) -> usize {
    loop {
        match chars.get(k) {
            Some(&(_, c)) if is_closing(c) => k += 1,
            Some(&(_, c)) if c.is_whitespace() => {
                let mut j = k;
                while chars.get(j).is_some_and(|&(_, c)| c.is_whitespace()) {
                    j += 1;
                }
                match chars.get(j) {
                    Some(&(_, '»' | '›')) => k = j + 1,
                    _ => return k,
                }
            }
            _ => return k,
        }
    }
}

/// Whether the marks `chars[mark..end]`, closed at `after`, end the
/// sentence that began at `start`.
fn ends_here(chars: &[(usize, char)], start: usize, mark: usize, end: usize, after: usize) -> bool {
    let run: Vec<char> = chars[mark..end].iter().map(|&(_, c)| c).collect();
    match chars.get(after) {
        None => return true,
        Some(&(_, c)) if !c.is_whitespace() => return false,
        _ => {}
    }
    let ellipsis = run.iter().all(|&c| c == '.' || c == '…') && run != ['.'];
    if ellipsis {
        return false;
    }
    let next = chars[after..]
        .iter()
        .map(|&(_, c)| c)
        .find(|c| !c.is_whitespace());
    if next.is_some_and(char::is_lowercase) {
        return false;
    }
    if run == ['.'] {
        let before: String = chars[start..mark].iter().map(|&(_, c)| c).collect();
        let word = before
            .rsplit(char::is_whitespace)
            .next()
            .unwrap_or_default()
            .trim_start_matches(|c: char| !c.is_alphanumeric());
        let initial = word.chars().count() == 1 && word.chars().all(char::is_alphabetic);
        let dotted = word.contains('.');
        if initial || dotted || ABBREVIATIONS.contains(&word.to_lowercase().as_str()) {
            return false;
        }
    }
    true
}

/// `sentence` as it is, if no longer than `long` characters, or else
/// broken after its clauses into runs no longer than that where it can be.
fn clauses(sentence: &str, long: usize) -> Vec<&str> {
    let length = |s: &str| s.trim().chars().count();
    if length(sentence) <= long {
        return vec![sentence];
    }
    let chars: Vec<(usize, char)> = sentence.char_indices().collect();
    let mut cuts: Vec<usize> = chars
        .iter()
        .enumerate()
        .filter(|&(i, &(_, c))| {
            matches!(c, ',' | ';' | ':' | '—' | '–')
                && chars.get(i + 1).is_some_and(|&(_, n)| n.is_whitespace())
        })
        .map(|(_, &(b, c))| b + c.len_utf8())
        .collect();
    cuts.push(sentence.len());
    let mut out = Vec::new();
    let (mut from, mut to) = (0, 0);
    for cut in cuts {
        if to > from && length(&sentence[from..cut]) > long {
            out.push(sentence[from..to].trim());
            from = to;
        }
        to = cut;
    }
    out.push(sentence[from..].trim());
    out.retain(|piece| !piece.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(text: &str) -> Vec<&str> {
        pieces(text).iter().map(|p| p.text).collect()
    }

    #[test]
    fn english_splits_after_each_sentence() {
        assert_eq!(
            split("All three pass. Shall I commit? Right!  Done."),
            ["All three pass.", "Shall I commit?", "Right!", "Done."]
        );
        assert_eq!(split("One sentence"), ["One sentence"]);
        assert_eq!(split("  Trailing space.  "), ["Trailing space."]);
    }

    #[test]
    fn closing_quotes_and_brackets_stay_with_their_sentence() {
        assert_eq!(
            split("It said \"done.\" Then it stopped. (Mostly.) Fine."),
            [
                "It said \"done.\"",
                "Then it stopped.",
                "(Mostly.)",
                "Fine."
            ]
        );
        assert_eq!(
            split("Il a dit « c'est fini. » Puis rien."),
            ["Il a dit « c'est fini. »", "Puis rien."]
        );
    }

    #[test]
    fn repeated_marks_end_one_sentence() {
        assert_eq!(
            split("Really?! Yes!! Fine."),
            ["Really?!", "Yes!!", "Fine."]
        );
    }

    #[test]
    fn marks_with_nothing_to_say_join_a_sentence() {
        assert_eq!(split("!!! Right. ?! Done."), ["!!! Right. ?!", "Done."]);
        assert_eq!(split("..."), ["..."]);
    }

    #[test]
    fn decimals_versions_and_names_with_dots_do_not_split() {
        assert_eq!(
            split("It rose 3.5 percent in v2.1 of main.rs today. Good."),
            ["It rose 3.5 percent in v2.1 of main.rs today.", "Good."]
        );
    }

    #[test]
    fn abbreviations_and_initials_do_not_split() {
        for text in [
            "Ask Dr. Smith about it.",
            "Mr. and Mrs. Jones agree.",
            "Use a flag, e.g. Verbose mode.",
            "That is, i.e. The fast path.",
            "Written by J. R. Tolkien.",
            "It works in the U.S. Too.",
            "Red vs. Blue.",
            "El Sr. García lo sabe.",
            "La Sra. Pérez también.",
        ] {
            assert_eq!(split(text), [text], "{text}");
        }
    }

    #[test]
    fn a_lowercase_word_after_a_full_stop_carries_the_sentence_on() {
        assert_eq!(
            split("It takes approx. five minutes."),
            ["It takes approx. five minutes."]
        );
    }

    #[test]
    fn ellipses_do_not_split() {
        for text in [
            "Well... I suppose so.",
            "Well… I suppose so.",
            "Hmm... Right.",
        ] {
            assert_eq!(split(text), [text], "{text}");
        }
    }

    #[test]
    fn spanish_french_italian_and_portuguese_split_the_same_way() {
        assert_eq!(
            split("¿Lo arreglo ahora? ¡Claro! Hecho."),
            ["¿Lo arreglo ahora?", "¡Claro!", "Hecho."]
        );
        assert_eq!(
            split("Vraiment ? Oui ! C'est fait."),
            ["Vraiment ?", "Oui !", "C'est fait."]
        );
        assert_eq!(split("Fatto. Tutto a posto?"), ["Fatto.", "Tutto a posto?"]);
        assert_eq!(
            split("Pronto. Posso continuar?"),
            ["Pronto.", "Posso continuar?"]
        );
    }

    #[test]
    fn only_the_last_piece_of_a_sentence_ends_it() {
        let long = "I have gone through every one of the failing tests in the payments \
                    module, and most of them come down to the same stale fixture, which \
                    I can regenerate; the other two need a closer look. Done.";
        let got = pieces(long);
        assert!(got.len() >= 3, "{got:?}");
        for piece in &got {
            let limit = 150;
            assert!(piece.text.chars().count() <= limit, "{piece:?}");
        }
        let ends: Vec<bool> = got.iter().map(|p| p.ends_sentence).collect();
        let n = ends.len();
        assert!(ends[..n - 2].iter().all(|e| !e), "{got:?}");
        assert_eq!(ends[n - 2..], [true, true], "{got:?}");
        assert_eq!(got[n - 1].text, "Done.");
        let rejoined: Vec<&str> = got.iter().map(|p| p.text).collect();
        assert_eq!(
            rejoined.join(" ").replace("  ", " "),
            long.replace("  ", " ")
        );
    }

    #[test]
    fn a_long_sentence_breaks_at_clauses_into_runs_that_fit() {
        let clause = "the quick brown fox jumps over the lazy dog again";
        let sentence = format!("{clause}, {clause}, {clause}, {clause}.");
        let got = split(&sentence);
        assert_eq!(
            got,
            [
                format!("{clause}, {clause},"),
                format!("{clause}, {clause}."),
            ]
        );
    }

    #[test]
    fn a_long_sentence_keeps_numbers_and_unspaced_marks_whole() {
        let words = "word ".repeat(40);
        let sentence = format!("{words}1,000 of them at 10:30 and{words}done.");
        assert_eq!(split(&sentence), [sentence.trim()], "no clause mark to use");
    }

    #[test]
    fn a_short_sentence_is_never_broken_at_its_clauses() {
        assert_eq!(
            split("Right, I'll look into it; back soon."),
            ["Right, I'll look into it; back soon."]
        );
    }

    #[test]
    fn empty_text_has_no_pieces() {
        assert!(pieces("").is_empty());
        assert!(pieces("   ").is_empty());
    }
}
