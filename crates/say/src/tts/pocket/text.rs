//! What Pocket is given to read: text made plain the way its training text
//! was, in chunks short enough for it to end. Ported from FluidAudio's
//! `PocketTtsSynthesizer` (`normalizeText`, `chunkTextWithMetadata`),
//! which follows Kyutai's own `prepare_text_prompt`, as Kyutai's package
//! runs the models of the packs (see `finish`).

use super::tokenizer::Tokenizer;
use crate::language::Language;

/// A text under this many words is given more frames after its end.
const SHORT: usize = 5;
/// Marks that end a sentence, and what may close one after them.
const STOPS: &str = ".!?\u{2026}";
const CLOSERS: &str = "\"')]\u{bb}\u{201d}\u{2019}";
/// Words a full stop follows without ending the sentence, lowercased:
/// FluidAudio's English table, for every language, where FluidAudio keeps
/// a French one too ("M.", "Mme"). It seldom matters: `tts/sentences.rs`
/// cuts an utterance into sentences first, with its own list for every
/// language, and `chunks` splits only a piece over 50 tokens.
const ABBREVIATIONS: [&str; 35] = [
    "dr", "mr", "mrs", "ms", "prof", "sr", "jr", "st", "vs", "etc", "inc", "ltd", "co", "corp",
    "dept", "univ", "govt", "approx", "avg", "est", "gen", "gov", "hon", "sgt", "cpl", "pvt",
    "capt", "lt", "col", "maj", "cmdr", "adm", "rev", "sen", "rep",
];

/// A piece of text Pocket generates in one go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub text: String,
    /// Whether it goes on from the chunk before, in the middle of a
    /// sentence, so it is neither capitalised nor ended with a stop.
    pub mid_sentence: bool,
}

/// `text` as Pocket reads it: quotes made plain (and French guillemets),
/// whitespace collapsed, English's words said two ways respelled where
/// its pack reads them in the wrong sense, live where it rhymes with five
/// among them (see `respellings::senses`), each of `respellings`' terms
/// replaced whole and in any case by its respelling, digits read as words
/// where the language's pack stumbles over them (see `numbers`), then
/// ended as a sentence (see `finish`).
pub fn prepare(text: &str, language: Language, respellings: &[(String, String)]) -> String {
    let mut plain: String = text
        .chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201c}' | '\u{201d}' | '\u{201e}' => '"',
            '\u{ab}' | '\u{bb}' if language == Language::French => '"',
            c => c,
        })
        .collect();
    // No-break spaces, French's before `!?:;` among them, are whitespace.
    plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    plain = super::respellings::senses(&plain, language, respellings);
    finish(&numbers(&respell(&plain, respellings), language))
}

/// `text` with its digits read as words, where the language's pack, of
/// one of Kyutai's newer models, says 12 as other words, as its PyTorch
/// does. The round trips hear English read its own.
fn numbers(text: &str, language: Language) -> String {
    use crate::tts::numbers::{dutch, french, german, italian, portuguese, spanish};
    match language {
        Language::French => french::read_numbers(text),
        Language::German => german::read_numbers(text),
        Language::Spanish => spanish::read_numbers(text),
        Language::Portuguese => portuguese::read_numbers(text),
        Language::Italian => italian::read_numbers(text),
        Language::Dutch => dutch::read_numbers(text),
        Language::English => text.to_string(),
    }
}

/// `text` ended as a sentence: a trailing `,;:` cut, the first letter
/// capitalised, and a full stop added unless one ends it already. Unlike
/// FluidAudio, a short text is not padded with 8 spaces in front: Kyutai's
/// package pads only for its first English model, and the packs' models
/// say a padded text's first word twice.
fn finish(text: &str) -> String {
    let mut out = text
        .trim()
        .trim_end_matches(|c: char| ",;:".contains(c) || c.is_whitespace())
        .to_string();
    let Some(first) = out.chars().next() else {
        return out;
    };
    if first.is_lowercase() {
        out = first.to_uppercase().chain(out.chars().skip(1)).collect();
    }
    let core = out.trim_end_matches(|c: char| CLOSERS.contains(c) || c == ' ');
    if !core.ends_with(|c: char| STOPS.contains(c)) {
        out.push('.');
    }
    out
}

/// `text` with each term of `respellings` that stands as a word of its own,
/// in any case, replaced by its respelling; the longer of two terms first.
pub fn respell(text: &str, respellings: &[(String, String)]) -> String {
    if respellings.is_empty() {
        return text.to_string();
    }
    let mut terms: Vec<&(String, String)> = respellings.iter().collect();
    terms.sort_by_key(|(term, _)| std::cmp::Reverse(term.chars().count()));
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut after_word = false;
    while let Some(c) = rest.chars().next() {
        let matched = (!after_word)
            .then(|| {
                terms.iter().find_map(|(term, said)| {
                    let n = matching(rest, term)?;
                    let next = rest[n..].chars().next();
                    (!next.is_some_and(char::is_alphanumeric)).then_some((n, said))
                })
            })
            .flatten();
        match matched {
            Some((n, said)) => {
                out.push_str(said);
                rest = &rest[n..];
                after_word = true;
            }
            None => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
                after_word = c.is_alphanumeric();
            }
        }
    }
    out
}

/// The bytes of `text`'s start that read as `term` in any case, if it
/// starts so.
fn matching(text: &str, term: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    for t in term.chars() {
        let (_, c) = chars.next()?;
        if !c.to_lowercase().eq(t.to_lowercase()) {
            return None;
        }
    }
    Some(chars.next().map_or(text.len(), |(i, _)| i))
}

/// `text` as English's pack is given it to tokenize: a word whose only
/// capital is its first letter in lowercase, where that splits into fewer
/// pieces. The pack knows plugins as plug-in-s, but spells Plugins out,
/// P-lu-g-in-s, and says it wrong now and then, as in "the Plugins tab".
/// A word in capitals or with one inside, as API and LiveView, stays as
/// written, and so does the word that starts a sentence: without its
/// capital the pack speaks at once, with no silence before it, and
/// drops a first sound now and then.
pub fn lowered(text: &str, language: Language, tokenizer: &Tokenizer) -> String {
    if language != Language::English {
        return text.to_string();
    }
    let mut starts = true;
    let words: Vec<String> = text
        .split(' ')
        .map(|word| {
            let lowered = (!starts).then(|| lower(word, tokenizer)).flatten();
            starts = word
                .trim_end_matches(|c: char| CLOSERS.contains(c))
                .ends_with(|c: char| STOPS.contains(c));
            lowered.unwrap_or_else(|| word.to_string())
        })
        .collect();
    words.join(" ")
}

/// `word` with its first letter in lowercase, if that is its only
/// capital and the word is fewer pieces so.
fn lower(word: &str, tokenizer: &Tokenizer) -> Option<String> {
    let (at, first) = word.char_indices().find(|(_, c)| c.is_alphabetic())?;
    let rest = &word[at + first.len_utf8()..];
    if !first.is_uppercase() || rest.chars().any(char::is_uppercase) {
        return None;
    }
    let lowered = format!("{}{}{rest}", &word[..at], first.to_lowercase());
    (tokenizer.encode(&lowered).len() < tokenizer.encode(word).len()).then_some(lowered)
}

/// How many frames Pocket keeps generating once it says it is done with a
/// chunk of `words` words, before the 2 every chunk gets: more for a
/// short one.
pub fn frames_after_eos(words: usize) -> usize {
    if words < SHORT { 3 } else { 1 }
}

/// `text`, prepared, in chunks of at most `max` tokens once each is
/// finished: whole if it fits; else its sentences, grouped while they fit,
/// a sentence too long cut at its clauses, and a clause too long at its
/// words. A chunk that starts a sentence is finished as one.
pub fn chunks(text: &str, tokenizer: &Tokenizer, max: usize) -> Vec<Chunk> {
    let fits = |candidate: &str, mid: bool| {
        let finished = if mid {
            candidate.to_string()
        } else {
            finish(candidate)
        };
        tokenizer.encode(&finished).len() <= max
    };
    if tokenizer.encode(text).len() <= max {
        return vec![Chunk {
            text: text.to_string(),
            mid_sentence: false,
        }];
    }
    let mut pieces = Vec::new();
    for sentence in sentences(text) {
        if fits(&sentence, false) {
            pieces.push(Chunk {
                text: sentence,
                mid_sentence: false,
            });
            continue;
        }
        for (i, part) in oversized(&sentence, &fits).into_iter().enumerate() {
            pieces.push(Chunk {
                text: part,
                mid_sentence: i > 0,
            });
        }
    }
    // Pieces join only with their own kind, so a sentence's start stays one.
    let mut chunks: Vec<Chunk> = Vec::new();
    for piece in pieces {
        if let Some(last) = chunks.last_mut()
            && last.mid_sentence == piece.mid_sentence
        {
            let joined = format!("{} {}", last.text, piece.text);
            if fits(&joined, last.mid_sentence) {
                last.text = joined;
                continue;
            }
        }
        chunks.push(piece);
    }
    if chunks.is_empty() {
        return vec![Chunk {
            text: text.to_string(),
            mid_sentence: false,
        }];
    }
    for chunk in &mut chunks {
        if !chunk.mid_sentence {
            chunk.text = finish(&chunk.text);
        }
    }
    chunks
}

/// A sentence too long for a chunk, cut at its clauses, grouped while they
/// fit, and a clause still too long cut at its words.
fn oversized(sentence: &str, fits: &impl Fn(&str, bool) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for part in clauses(sentence) {
        let candidate = if current.is_empty() {
            part.clone()
        } else {
            format!("{current} {part}")
        };
        if fits(&candidate, false) {
            current = candidate;
            continue;
        }
        if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
        if fits(&part, false) {
            current = part;
        } else {
            out.extend(by_words(&part, fits));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    if out.is_empty() {
        out.push(sentence.to_string());
    }
    out
}

/// `text` cut after each `,;:`, unless it stands between digits.
fn clauses(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut parts = Vec::new();
    let mut current = String::new();
    for (i, &c) in chars.iter().enumerate() {
        current.push(c);
        if !",;:".contains(c) {
            continue;
        }
        let digit = |j: Option<usize>| {
            j.and_then(|j| chars.get(j))
                .is_some_and(char::is_ascii_digit)
        };
        if c != ';' && digit(i.checked_sub(1)) && digit(Some(i + 1)) {
            continue;
        }
        push_trimmed(&mut parts, &mut current);
    }
    push_trimmed(&mut parts, &mut current);
    parts
}

/// `text`'s words, as many to a chunk as fit; a last chunk of one word
/// takes one more from the chunk before, so no word is left on its own.
fn by_words(text: &str, fits: &impl Fn(&str, bool) -> bool) -> Vec<String> {
    let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
    if words.len() < 2 {
        return vec![text.to_string()];
    }
    let mut chunks: Vec<Vec<&str>> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for word in words {
        current.push(word);
        if current.len() > 1 && !fits(&current.join(" "), false) {
            current.pop();
            chunks.push(std::mem::replace(&mut current, vec![word]));
        }
    }
    chunks.push(current);
    let n = chunks.len();
    if n >= 2 && chunks[n - 1].len() == 1 && chunks[n - 2].len() >= 2 {
        let mut before = chunks[n - 2].clone();
        let mut last = vec![before.pop().expect("two words")];
        last.extend(&chunks[n - 1]);
        if fits(&before.join(" "), false) && fits(&last.join(" "), false) {
            chunks[n - 2] = before;
            chunks[n - 1] = last;
        }
    }
    chunks.into_iter().map(|words| words.join(" ")).collect()
}

/// `text` cut after each sentence's end: a run of stops and closing
/// marks before a space or the end, unless it is the full stop of an
/// abbreviation (English's, see `ABBREVIATIONS`), an initial or a decimal.
fn sentences(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut current = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        current.push(c);
        i += 1;
        if !STOPS.contains(c) {
            continue;
        }
        while i < chars.len() && (STOPS.contains(chars[i]) || CLOSERS.contains(chars[i])) {
            current.push(chars[i]);
            i += 1;
        }
        if i < chars.len() && !chars[i].is_whitespace() {
            continue;
        }
        if c == '.' && !current.ends_with("..") {
            let word = current
                .trim_end_matches(|c: char| STOPS.contains(c) || CLOSERS.contains(c))
                .rsplit(' ')
                .next()
                .unwrap_or_default();
            let initial = word.chars().count() == 1 && word.chars().all(char::is_uppercase);
            if initial || ABBREVIATIONS.contains(&word.to_lowercase().as_str()) {
                continue;
            }
        }
        push_trimmed(&mut out, &mut current);
    }
    push_trimmed(&mut out, &mut current);
    out
}

fn push_trimmed(parts: &mut Vec<String>, current: &mut String) {
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        parts.push(trimmed.to_string());
    }
    current.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::Language::{English, French};
    use crate::tts::pocket::tokenizer::fake;

    /// Capitalised and ended, but not padded with spaces in front as Kyutai's
    /// first English model wanted: the packs' models, as Kyutai's own
    /// package runs them, read a short text whole, and padded they say
    /// its first word twice ("Done. Done. The tests pass.").
    #[test]
    fn a_short_text_is_capitalised_and_ended() {
        assert_eq!(
            prepare("done, the tests pass", English, &[]),
            "Done, the tests pass."
        );
        assert_eq!(prepare("Done; ", English, &[]), "Done.");
        assert_eq!(
            prepare("Is it  done?\n\nIt is, I think.", English, &[]),
            "Is it done? It is, I think."
        );
        assert_eq!(
            prepare("He said \"it's done.\"", English, &[]),
            "He said \"it's done.\"",
            "a stop inside closing quotes ends the text"
        );
    }

    #[test]
    fn a_respelling_replaces_the_term_whole() {
        let readme = [("README".to_string(), "reed me".to_string())];
        assert_eq!(
            prepare("Read the README now.", English, &readme),
            "Read the reed me now."
        );
        assert_eq!(
            prepare(
                "readme first, then READMEs and the README.",
                English,
                &readme
            ),
            "Reed me first, then READMEs and the reed me."
        );
    }

    /// The packs of Kyutai's 6-layer models read 12 as other words, its
    /// PyTorch too, but English's, which reads its own.
    #[test]
    fn digits_are_read_as_words_first_but_in_english() {
        for (language, text, want) in [
            (
                French,
                "Le script tourne en 12 secondes.",
                "Le script tourne en douze secondes.",
            ),
            (
                Language::Dutch,
                "Er zijn 3 tests mislukt.",
                "Er zijn drie tests mislukt.",
            ),
            (
                Language::German,
                "In den Protokollen stehen 42 Anfragen.",
                "In den Protokollen stehen zweiundvierzig Anfragen.",
            ),
            (
                Language::Portuguese,
                "Há 3 testes falhando.",
                "Há três testes falhando.",
            ),
            (
                Language::Italian,
                "I log mostrano 42 richieste.",
                "I log mostrano quarantadue richieste.",
            ),
            (
                Language::Spanish,
                "Hay 3 pruebas fallidas.",
                "Hay tres pruebas fallidas.",
            ),
        ] {
            assert_eq!(prepare(text, language, &[]), want, "{language:?}");
        }
        assert_eq!(prepare("3 tests", English, &[]), "3 tests.");
        let k8s = [("k8s".to_string(), "kates".to_string())];
        assert_eq!(
            prepare("Le k8s a 2 nœuds", French, &k8s),
            "Le kates a deux nœuds.",
            "a respelling first"
        );
    }

    #[test]
    fn smart_quotes_and_guillemets_are_plain() {
        assert_eq!(
            prepare(
                "c’est «\u{a0}très bien\u{a0}»\u{202f}! dit-il, “oui”.",
                French,
                &[]
            ),
            "C'est \" très bien \" ! dit-il, \"oui\"."
        );
        assert_eq!(
            prepare("It’s “fine”, she said, ‘really’ and „truly“.", English, &[]),
            "It's \"fine\", she said, 'really' and \"truly\"."
        );
        assert_eq!(
            prepare("They said «non» and left again.", English, &[]),
            "They said «non» and left again.",
            "guillemets are French's"
        );
    }

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace()
            .map(|w| {
                w.trim_matches(|c: char| !c.is_alphanumeric())
                    .to_lowercase()
            })
            .collect()
    }

    #[test]
    fn a_long_sentence_is_cut_at_50_tokens() {
        let vocabulary: Vec<String> = (0..60)
            .flat_map(|i| [format!("w{i}"), format!("W{i}")])
            .collect();
        let vocabulary: Vec<&str> = vocabulary.iter().map(String::as_str).collect();
        let tokenizer = fake::words(&vocabulary);
        let sentence = format!(
            "W0 {}.",
            (1..60)
                .map(|i| format!("w{i}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
        let chunks = chunks(&sentence, &tokenizer, 50);
        assert_eq!(chunks.len(), 2, "{chunks:?}");
        for chunk in &chunks {
            assert!(tokenizer.encode(&chunk.text).len() <= 50, "{chunk:?}");
        }
        assert!(!chunks[0].mid_sentence);
        assert!(chunks[1].mid_sentence);
        let joined: Vec<String> = chunks.iter().flat_map(|c| words(&c.text)).collect();
        assert_eq!(joined, words(&sentence), "nothing lost, nothing doubled");
    }

    #[test]
    fn an_oversized_sentence_is_cut_at_its_clauses_first() {
        let tokenizer = fake::words(&[
            "One", "two", "three", "four", "five", "six", "Six", "seven", "eight", "nine", "ten",
        ]);
        let chunks = chunks(
            "One two three four five, six seven eight nine ten.",
            &tokenizer,
            7,
        );
        let texts: Vec<&str> = chunks.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(
            texts,
            ["One two three four five.", "six seven eight nine ten."],
            "the first ends as a sentence; the second goes on from it"
        );
        assert_eq!(
            chunks.iter().map(|c| c.mid_sentence).collect::<Vec<_>>(),
            [false, true]
        );
    }

    #[test]
    fn sentences_are_grouped_up_to_the_limit() {
        let tokenizer = fake::words(&["One", "Two", "Three"]);
        let text = "One. Two. Three.";
        let small: Vec<String> = chunks(text, &tokenizer, 3)
            .into_iter()
            .map(|c| c.text.trim().to_string())
            .collect();
        assert_eq!(small, ["One.", "Two.", "Three."]);
        let whole = chunks(text, &tokenizer, 50);
        assert_eq!(
            whole,
            [Chunk {
                text: text.into(),
                mid_sentence: false
            }]
        );
    }

    /// A tokenizer that knows plugins and the in lowercase, The whole, and
    /// spells other capitals a letter at a time, as English's pack does.
    fn pack() -> Tokenizer {
        let pieces: Vec<(&str, f32, u64)> = [
            "\u{2581}",
            "\u{2581}plug",
            "in",
            "s",
            "\u{2581}P",
            "lu",
            "g",
            "\u{2581}The",
            "\u{2581}the",
            "\u{2581}tab",
            "\u{2581}A",
            "P",
            "I",
            "\u{2581}a",
            "pi",
            "\u{2581}\"",
            "plug",
            ".",
            ",",
            "-",
            "\u{2581}I",
            "\u{2581}i",
            "n",
        ]
        .into_iter()
        .map(|piece| (piece, -1.0, 1))
        .collect();
        Tokenizer::from_model(&fake::model(&pieces)).unwrap()
    }

    /// English's pack splits Plugins as P-lu-g-in-s and says it wrong now
    /// and then, and plugins as plug-in-s, which it says right.
    #[test]
    fn a_capitalised_word_is_read_as_its_lowercase_where_that_is_fewer_pieces() {
        let pack = pack();
        assert_eq!(
            lowered(
                "The Plugins tab, \"Plugins,\" the Plugin-in.",
                English,
                &pack
            ),
            "The plugins tab, \"plugins,\" the plugin-in.",
            "The is one piece in either case, and stays"
        );
        assert_eq!(
            lowered("The API, PlugIns and I.", English, &pack),
            "The API, PlugIns and I.",
            "a word with another capital in it stays, and one no shorter"
        );
        assert_eq!(
            lowered("The Plugins.", French, &pack),
            "The Plugins.",
            "English's alone"
        );
    }

    /// Given "plugins are loaded." the pack starts speaking at once,
    /// without the fifth of a second it leaves before a sentence, and
    /// was heard to drop the first sound of the word.
    #[test]
    fn the_word_that_starts_a_sentence_keeps_its_capital() {
        let pack = pack();
        assert_eq!(
            lowered(
                "Plugins. \"Plugins?\" Plugins, the Plugins.",
                English,
                &pack
            ),
            "Plugins. \"Plugins?\" Plugins, the plugins."
        );
    }

    #[test]
    fn frames_after_eos_follow_the_word_count() {
        assert_eq!(frames_after_eos(3), 3);
        assert_eq!(frames_after_eos(4), 3);
        assert_eq!(frames_after_eos(5), 1);
    }
}
