//! Where an utterance breaks into pieces that are synthesised one at a
//! time, so the first can play while the next is made: after each sentence,
//! and inside a sentence too long to wait for, after its clauses.

use crate::language::Language;

/// A piece of an utterance, its punctuation kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece<'a> {
    pub text: &'a str,
    /// Whether a sentence ends here, rather than a clause.
    pub ends_sentence: bool,
}

/// A sentence longer than this, in characters, is broken at its clauses.
const LONG: usize = 150;
/// As `LONG`, for Japanese, whose characters each carry more sound.
const LONG_JAPANESE: usize = 60;

/// Words that a full stop follows without ending the sentence, lowercased.
const ABBREVIATIONS: [&str; 22] = [
    "approx", "dept", "dott", "dr", "dra", "fig", "ing", "jr", "mlle", "mme", "mr", "mrs", "ms",
    "prof", "sig", "sr", "sra", "srta", "st", "ud", "uds", "vs",
];

/// `text` in the pieces it is spoken in, in order.
pub fn pieces(text: &str, language: Language) -> Vec<Piece<'_>> {
    let long = if language == Language::Japanese {
        LONG_JAPANESE
    } else {
        LONG
    };
    let mut out = Vec::new();
    for sentence in sentences(text) {
        let parts = clauses(sentence, long);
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

/// Marks that end a sentence wherever they fall: Japanese and Hindi.
fn is_full_stop(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '．' | '।' | '॥')
}

/// Closing quotes and brackets, which stay with the sentence they close.
fn is_closing(c: char) -> bool {
    matches!(
        c,
        '"' | '\'' | '”' | '’' | '»' | '›' | ')' | ']' | '}' | '」' | '』' | '）' | '】'
    )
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
        if !is_stop(c) && !is_full_stop(c) {
            i += 1;
            continue;
        }
        let mut end = i;
        while end < chars.len() && (is_stop(chars[end].1) || is_full_stop(chars[end].1)) {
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
    if run.iter().any(|&c| is_full_stop(c)) {
        let numeric = |i: usize| chars.get(i).is_some_and(|&(_, c)| c.is_numeric());
        // ２．１ is a number.
        let decimal = run == ['．'] && mark > 0 && numeric(mark - 1) && numeric(end);
        // 「できた。」と言いました。 ends the quote, not the sentence.
        let quoted = after > end && chars.get(after).is_some_and(|&(_, c)| !c.is_whitespace());
        return !decimal && !quoted;
    }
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
            let spaced = matches!(c, ',' | ';' | ':' | '—' | '–');
            let unspaced = matches!(c, '、' | '，' | '；' | '：');
            unspaced || spaced && chars.get(i + 1).is_some_and(|&(_, n)| n.is_whitespace())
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
    use Language::*;

    fn split(text: &str, language: Language) -> Vec<&str> {
        pieces(text, language).iter().map(|p| p.text).collect()
    }

    #[test]
    fn english_splits_after_each_sentence() {
        assert_eq!(
            split("All three pass. Shall I commit? Right!  Done.", English),
            ["All three pass.", "Shall I commit?", "Right!", "Done."]
        );
        assert_eq!(split("One sentence", English), ["One sentence"]);
        assert_eq!(split("  Trailing space.  ", English), ["Trailing space."]);
    }

    #[test]
    fn closing_quotes_and_brackets_stay_with_their_sentence() {
        assert_eq!(
            split(
                "It said \"done.\" Then it stopped. (Mostly.) Fine.",
                English
            ),
            [
                "It said \"done.\"",
                "Then it stopped.",
                "(Mostly.)",
                "Fine."
            ]
        );
        assert_eq!(
            split("Il a dit « c'est fini. » Puis rien.", French),
            ["Il a dit « c'est fini. »", "Puis rien."]
        );
    }

    #[test]
    fn repeated_marks_end_one_sentence() {
        assert_eq!(
            split("Really?! Yes!! Fine.", English),
            ["Really?!", "Yes!!", "Fine."]
        );
    }

    #[test]
    fn marks_with_nothing_to_say_join_a_sentence() {
        assert_eq!(
            split("!!! Right. ?! Done.", English),
            ["!!! Right. ?!", "Done."]
        );
        assert_eq!(split("...", English), ["..."]);
    }

    #[test]
    fn decimals_versions_and_names_with_dots_do_not_split() {
        assert_eq!(
            split(
                "It rose 3.5 percent in v2.1 of main.rs today. Good.",
                English
            ),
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
            let language = if text.starts_with('E') || text.starts_with("La") {
                Spanish
            } else {
                English
            };
            assert_eq!(split(text, language), [text], "{text}");
        }
    }

    #[test]
    fn a_lowercase_word_after_a_full_stop_carries_the_sentence_on() {
        assert_eq!(
            split("It takes approx. five minutes.", English),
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
            assert_eq!(split(text, English), [text], "{text}");
        }
    }

    #[test]
    fn spanish_french_italian_and_portuguese_split_the_same_way() {
        assert_eq!(
            split("¿Lo arreglo ahora? ¡Claro! Hecho.", Spanish),
            ["¿Lo arreglo ahora?", "¡Claro!", "Hecho."]
        );
        assert_eq!(
            split("Vraiment ? Oui ! C'est fait.", French),
            ["Vraiment ?", "Oui !", "C'est fait."]
        );
        assert_eq!(
            split("Fatto. Tutto a posto?", Italian),
            ["Fatto.", "Tutto a posto?"]
        );
        assert_eq!(
            split("Pronto. Posso continuar?", Portuguese),
            ["Pronto.", "Posso continuar?"]
        );
    }

    #[test]
    fn japanese_ends_sentences_without_a_space() {
        assert_eq!(
            split("テストを実行しました。全部通りました！次は？", Japanese),
            ["テストを実行しました。", "全部通りました！", "次は？"]
        );
        assert_eq!(
            split("「できた。」と言いました。OK.", Japanese),
            ["「できた。」と言いました。", "OK."],
            "a quote's stop ends only the quote"
        );
        assert_eq!(
            split("「できた。」 「次は？」", Japanese),
            ["「できた。」", "「次は？」"]
        );
        assert_eq!(split("『終わり。』", Japanese), ["『終わり。』"]);
    }

    #[test]
    fn a_fullwidth_decimal_is_a_number_not_a_stop() {
        assert_eq!(
            split("バージョン２．１を入れました。次へ。", Japanese),
            ["バージョン２．１を入れました。", "次へ。"]
        );
        assert_eq!(split("終わり．次へ．", Japanese), ["終わり．", "次へ．"]);
    }

    #[test]
    fn hindi_ends_sentences_with_a_danda_as_well() {
        assert_eq!(
            split("टेस्ट ठीक हो गया। अब क्या करूँ? बताइए!", Hindi),
            ["टेस्ट ठीक हो गया।", "अब क्या करूँ?", "बताइए!"]
        );
        assert_eq!(
            split("हो गया।अब आगे॥ ठीक है।", Hindi),
            ["हो गया।", "अब आगे॥", "ठीक है।"]
        );
    }

    #[test]
    fn only_the_last_piece_of_a_sentence_ends_it() {
        let long = "I have gone through every one of the failing tests in the payments \
                    module, and most of them come down to the same stale fixture, which \
                    I can regenerate; the other two need a closer look. Done.";
        let got = pieces(long, English);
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
        let got = split(&sentence, English);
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
        assert_eq!(
            split(&sentence, English),
            [sentence.trim()],
            "no clause mark to use"
        );
    }

    #[test]
    fn a_short_sentence_is_never_broken_at_its_clauses() {
        assert_eq!(
            split("Right, I'll look into it; back soon.", English),
            ["Right, I'll look into it; back soon."]
        );
    }

    #[test]
    fn japanese_breaks_a_long_sentence_at_its_commas() {
        let clause = "テストを一つずつ確認して原因を調べました";
        let sentence = format!("{clause}、{clause}、{clause}、{clause}。");
        let got = split(&sentence, Japanese);
        assert_eq!(
            got,
            [
                format!("{clause}、{clause}、"),
                format!("{clause}、{clause}。"),
            ]
        );
    }

    #[test]
    fn empty_text_has_no_pieces() {
        assert!(pieces("", English).is_empty());
        assert!(pieces("   ", English).is_empty());
    }
}
