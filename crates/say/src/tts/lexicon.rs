//! Developer words misaki's dictionaries lack or get wrong, said the way
//! developers say them, in every language. Each goes into misaki's own gold
//! dictionary when a phonemiser is built, so misaki treats it as one of its
//! words: casing, plurals and all. The other languages' voices say them as
//! in American English. There a row with a capital answers only as written
//! or in capitals, so its letters in lower case stay the language's own
//! word (see `american`). A row in lower case answers in any case, even
//! where it is an everyday word of the language: "mise" is one in French,
//! and happens to sound the same.
//!
//! What goes in: words developers say every day, whatever their stack.
//! Programming terms, such as concepts, conventions and formats, and the
//! names of the tools, platforms and AI products nearly all of them use.
//! Not niche names or project names. Add a row only when such a word
//! comes out wrong, in Kokoro's phonemes, American then British.
//!
//! The words the user's vocabulary says how to pronounce go in the same
//! way, over these and over misaki's.

use misaki_rs::lexicon::{Lexicon, PhonemeEntry};
use misaki_rs::{G2P, Language};
use std::collections::HashMap;

/// Each word as it is usually written, and its American and British
/// phonemes.
pub const WORDS: &[(&str, &str, &str)] = &[
    ("async", "ˈAsˌɪŋk", "ˈAsˌɪŋk"),
    ("changelog", "ʧˈAnʤlˌɔɡ", "ʧˈAnʤlˌɒɡ"),
    ("ChatGPT", "ʧˈæt ʤˌipˌitˈi", "ʧˈat ʤˌiːpˌiːtˈiː"),
    ("enum", "ˈinəm", "ˈiːnəm"),
    ("Gemini", "ʤˈɛmənˌI", "ʤˈɛmɪnˌI"),
    ("GitHub", "ɡˈɪthˌʌb", "ɡˈɪthˌʌb"),
    ("JSON", "ʤˈAsᵊn", "ʤˈAsᵊn"),
    ("Midjourney", "mˌɪdʤˈɜɹni", "mˌɪdʤˈɜːni"),
    ("mise", "mˈiz", "mˈiːz"),
    ("nginx", "ˌɛnʤɪnˈɛks", "ˌɛnʤɪnˈɛks"),
    ("OpenAI", "ˌOpən ˌAˈI", "ˌQpən ˌAˈI"),
    ("plugin", "plˈʌɡɪn", "plˈʌɡɪn"),
    ("read-only", "ɹˈidˌOnli", "ɹˈiːdˌQnli"),
    ("README", "ɹˈidmˌi", "ɹˈiːdmˌiː"),
    ("stdout", "stˈændɚd ˈWt", "stˈandəd ˈWt"),
    ("Supabase", "sˈupəbˌAs", "sˈuːpəbˌAs"),
    ("TODO", "tə dˈuː", "tə dˈuː"),
    ("YAML", "jˈæmᵊl", "jˈamᵊl"),
];

/// Words said one way or another by their part of speech, which the
/// tagger tells apart but misaki's dictionary says otherwise: each
/// word, its American and British phonemes by default, then for the parts
/// of speech said differently (misaki's VERB, NOUN, ADJ and ADV, or a
/// Penn Treebank tag such as VBD). The default is the reading a
/// mis-tagged word should get.
pub const BY_TAG: &[ByTag] = &[
    (
        "duplicate",
        ["dˈuːplᵻkˌe\u{200d}ɪt", "djˈuːplɪkˌe\u{200d}ɪt"],
        &[(&["NOUN", "ADJ"], ["dˈuːplᵻkət", "djˈuːplɪkət"])],
    ),
    (
        "duplicates",
        ["dˈuːplᵻkˌe\u{200d}ɪts", "djˈuːplɪkˌe\u{200d}ɪts"],
        &[(&["NOUN"], ["dˈuːplᵻkəts", "djˈuːplɪkəts"])],
    ),
    (
        "live",
        ["lˈɪv", "lˈɪv"],
        &[(&["ADJ", "ADV", "NOUN"], ["lˈIv", "lˈIv"])],
    ),
    (
        "lives",
        ["lˈɪvz", "lˈɪvz"],
        &[(&["NOUN"], ["lˈIvz", "lˈIvz"])],
    ),
    (
        "read",
        ["ɹˈiːd", "ɹˈiːd"],
        &[(&["VBD", "VBN"], ["ɹˈɛd", "ɹˈɛd"])],
    ),
    (
        "tear",
        ["tˈɛɹ", "tˈe\u{200d}ə"],
        &[(&["NOUN"], ["tˈɪ\u{200d}ɹ", "tˈi\u{200d}ə"])],
    ),
    (
        "wind",
        ["wˈa\u{200d}ɪnd", "wˈa\u{200d}ɪnd"],
        &[(&["NOUN"], ["wˈɪnd", "wˈɪnd"])],
    ),
];

/// A word, its default phonemes, and those for other parts of speech.
type ByTag = (
    &'static str,
    [&'static str; 2],
    &'static [(&'static [&'static str], [&'static str; 2])],
);

/// `word`'s American phonemes, for voices that speak another language:
/// developers say these words the same way in all of them. A row in lower
/// case answers in any case. A row with a capital answers as written or
/// all in capitals, so the same letters in lower case stay the language's
/// own word, as Spanish "todo" does beside TODO; and in any case when
/// `any_case`, for a word that cannot be the language's own.
pub fn american(word: &str, any_case: bool) -> Option<&'static str> {
    WORDS
        .iter()
        .find(|&&(listed, ..)| {
            if any_case || !listed.contains(char::is_uppercase) {
                listed.eq_ignore_ascii_case(word)
            } else {
                word == listed || word == listed.to_uppercase()
            }
        })
        .map(|&(_, us, _)| us)
}

/// Adds `WORDS` to `g2p`'s gold dictionary, as written, in lower case and
/// in capitals, over any entry misaki has. Misaki spells out a word in
/// capitals it has no entry for in that case unless its phonemes carry a
/// primary stress.
///
/// Then the user's words, `said` with the phonemes beside each, over
/// those: as written, in lower case, capitalised and in capitals. A plural
/// the dictionary lists as a word of its own follows (see
/// `listed_plurals`); any other plural, and the possessive, misaki makes
/// from the word itself.
pub fn add(g2p: &mut G2P, language: Language, said: &[(String, String)]) {
    // Told from misaki's own entries, before say's words change any.
    let plurals = listed_plurals(&g2p.lexicon, said);
    let pick = |[us, gb]: [&str; 2]| match language {
        Language::EnglishGB => gb.to_string(),
        _ => us.to_string(),
    };
    let entries = WORDS
        .iter()
        .map(|&(word, us, gb)| (word, PhonemeEntry::Simple(pick([us, gb]))))
        .chain(BY_TAG.iter().map(|&(word, default, others)| {
            let mut map = HashMap::from([("DEFAULT".to_string(), Some(pick(default)))]);
            for &(tags, phonemes) in others {
                for tag in tags {
                    map.insert((*tag).to_string(), Some(pick(phonemes)));
                }
            }
            (word, PhonemeEntry::Tagged(map))
        }));
    for (word, entry) in entries {
        for form in [word.to_string(), word.to_lowercase(), word.to_uppercase()] {
            g2p.lexicon.golds.insert(form, entry.clone());
        }
    }
    // The plurals first: one the user lists themselves wins.
    for (word, phonemes) in plurals.iter().chain(said) {
        let entry = PhonemeEntry::Simple(phonemes.clone());
        // misaki reads a curly apostrophe as a straight one.
        let word = word.replace('’', "'");
        let lower = word.to_lowercase();
        for form in [word.to_uppercase(), capitalised(&lower), lower, word] {
            g2p.lexicon.golds.insert(form, entry.clone());
        }
    }
}

/// `lower` with its first letter a capital.
fn capitalised(lower: &str) -> String {
    let mut chars = lower.chars();
    let first = chars.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(chars).collect()
}

/// The plurals of the user's words, `said`, that the dictionary lists as
/// words of their own, each with the user's phonemes and misaki's plural
/// ending. Listed, a plural never reaches its stem, so it would keep the
/// dictionary's reading of a word the user says another way. Only one
/// the dictionary reads as its own word with that ending counts, routers
/// beside router: any other is another word, does beside do.
fn listed_plurals(lexicon: &Lexicon, said: &[(String, String)]) -> Vec<(String, String)> {
    let mut plurals = Vec::new();
    for (word, phonemes) in said {
        let word = word.to_lowercase();
        let Some(stem) = reading(lexicon, &word, "NN") else {
            continue;
        };
        let regular = lexicon.append_s(&stem);
        let mut spelled = vec![format!("{word}s"), format!("{word}es")];
        if let Some(root) = word.strip_suffix('y') {
            spelled.push(format!("{root}ies"));
        }
        for plural in spelled {
            if reading(lexicon, &plural, "NNS").is_some_and(|ps| same(&ps, &regular)) {
                plurals.push((plural, lexicon.append_s(phonemes)));
            }
        }
    }
    plurals
}

/// The dictionary's reading of the lowercase `word` tagged `tag`, if it
/// lists the word.
fn reading(lexicon: &Lexicon, word: &str, tag: &str) -> Option<String> {
    if !lexicon.golds.contains_key(word) && !lexicon.silvers.contains_key(word) {
        return None;
    }
    lexicon.lookup(word, tag, None, None).map(|(ps, _)| ps)
}

/// Whether two readings are one but for stress, length and the joiner of a
/// joined pair, which the dictionary's two halves write differently.
fn same(a: &str, b: &str) -> bool {
    let sounds = |ps: &str| ps.replace(['ˈ', 'ˌ', 'ː', '\u{200d}'], "");
    sounds(a) == sounds(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::g2p::Phonemizer;
    use crate::vocabulary::pronunciations;

    /// `word` as written, in lower case, capitalised and in capitals.
    fn forms(word: &str) -> Vec<String> {
        let lower = word.to_lowercase();
        let mut first = lower.chars();
        let capitalised = first
            .next()
            .map(|c| c.to_uppercase().chain(first).collect())
            .unwrap_or_default();
        vec![word.to_string(), lower, capitalised, word.to_uppercase()]
    }

    #[test]
    fn each_word_is_said_as_listed_in_any_case() {
        for (language, pick) in [(Language::EnglishUS, 1), (Language::EnglishGB, 2)] {
            let phonemizer = Phonemizer::new(language);
            for &(word, us, gb) in WORDS {
                let want = if pick == 1 { us } else { gb };
                for form in forms(word) {
                    let out = phonemizer
                        .phonemize(&format!("Check the {form} now."))
                        .unwrap();
                    assert!(
                        out.contains(&format!(" {want} ")),
                        "{language:?} {form}: {out}"
                    );
                }
            }
        }
    }

    #[test]
    fn in_another_language_a_row_with_a_capital_answers_only_so_written_or_in_capitals() {
        for &(word, us, _) in WORDS {
            let (lower, upper) = (word.to_lowercase(), word.to_uppercase());
            assert_eq!(american(word, false), Some(us), "{word}");
            assert_eq!(american(&upper, false), Some(us), "{upper}");
            // In lower case only a row in lower case answers.
            let listed = (lower == word).then_some(us);
            assert_eq!(american(&lower, false), listed, "{lower}");
            // A word that cannot be the language's own, in any case.
            assert_eq!(american(&lower, true), Some(us), "{lower}");
        }
        // As at the start of a sentence.
        assert_eq!(american("Todo", false), None);
        assert_eq!(american("Changelog", false), american("changelog", false));
    }

    #[test]
    fn live_is_lyve_as_an_adjective_and_liv_as_a_verb() {
        for language in [Language::EnglishUS, Language::EnglishGB] {
            let phonemizer = Phonemizer::new(language);
            for (text, want) in [
                ("We go live tomorrow.", "lˈIv"),
                ("The site is live.", "lˈIv"),
                ("You can hear the whole list live.", "lˈIv"),
                ("That is where the tests live.", "lˈɪv"),
                ("I live in London.", "lˈɪv"),
                // spaCy takes these for verbs; they end the clause.
                ("Everything is committed and live.", "lˈIv"),
                ("It's built and live.", "lˈIv"),
                ("Tested, deployed and live, then.", "lˈIv"),
                ("This is where we work and live.", "lˈɪv"),
                ("Students who studied and live abroad.", "lˈɪv"),
            ] {
                let out = phonemizer.phonemize(text).unwrap();
                assert!(
                    out.contains(&format!(" {want} ")),
                    "{language:?} {text}: {out}"
                );
            }
        }
    }

    #[test]
    fn lives_is_livz_as_a_verb_and_lyvz_as_a_noun() {
        for language in [Language::EnglishUS, Language::EnglishGB] {
            let phonemizer = Phonemizer::new(language);
            for (text, want) in [
                ("Let me know where it lives and let me slip it in.", "lˈɪvz"),
                ("She lives in London.", "lˈɪvz"),
                ("Their lives changed overnight.", "lˈIvz"),
                ("It saves lives every day.", "lˈIvz"),
            ] {
                let out = phonemizer.phonemize(text).unwrap();
                assert!(
                    out.contains(&format!(" {want} ")),
                    "{language:?} {text}: {out}"
                );
            }
        }
    }

    /// The words of `phonemes`, without the punctuation after them.
    fn said(phonemes: &str) -> Vec<&str> {
        phonemes
            .split_whitespace()
            .map(|word| word.trim_end_matches(['.', ',', '?', '!']))
            .collect()
    }

    #[test]
    fn misakis_heteronyms_follow_the_grammar() {
        // Each word, said as a noun or adjective, then as a verb, with its
        // American and British phonemes.
        type Use = (&'static str, [&'static str; 2]);
        let words: &[(&str, Use, Use)] = &[
            (
                "separate",
                (
                    "Keep the tests in a separate file.",
                    ["sˈɛpəɹət", "sˈɛpəɹət"],
                ),
                (
                    "We separate the logs from the output.",
                    ["sˈɛpəɹˌe\u{200d}ɪt", "sˈɛpəɹe\u{200d}ɪt"],
                ),
            ),
            (
                "present",
                ("The key is present in the map.", ["pɹˈɛzᵊnt", "pɹˈɛzᵊnt"]),
                (
                    "I will present the results tomorrow.",
                    ["pɹizˈɛnt", "pɹɪzˈɛnt"],
                ),
            ),
            (
                "project",
                (
                    "The project builds cleanly.",
                    ["pɹˈɑd\u{200d}ʒˌɛkt", "pɹˈɒd\u{200d}ʒɛkt"],
                ),
                (
                    "We project a rise in costs.",
                    ["pɹəd\u{200d}ʒˈɛkt", "pɹəd\u{200d}ʒˈɛkt"],
                ),
            ),
            (
                "object",
                (
                    "Pass the object to the function.",
                    ["ˈɑbd\u{200d}ʒəkt", "ˈɒbd\u{200d}ʒɛkt"],
                ),
                (
                    "Nobody will object to the change.",
                    ["əbd\u{200d}ʒˈɛkt", "əbd\u{200d}ʒˈɛkt"],
                ),
            ),
            (
                "import",
                ("Remove the unused import.", ["ˈɪmpˌɔɹt", "ˈɪmpɔːt"]),
                ("We import the data every night.", ["ɪmpˈɔɹt", "ɪmpˈɔːt"]),
            ),
            (
                "conflict",
                ("There is a merge conflict.", ["kˈɑnflˌɪkt", "kˈɒnflɪkt"]),
                (
                    "These settings conflict with each other.",
                    ["kənflˈɪkt", "kənflˈɪkt"],
                ),
            ),
            (
                "increase",
                ("We saw an increase in latency.", ["ˈɪnkɹˌis", "ˈɪnkɹiːs"]),
                ("We should increase the timeout.", ["ɪnkɹˈis", "ɪnkɹˈiːs"]),
            ),
            (
                "permit",
                ("You need a permit for that.", ["pˈɜɹmɪt", "pˈɜːmɪt"]),
                ("The policy does not permit writes.", ["pəɹmˈɪt", "pəmˈɪt"]),
            ),
            (
                "subject",
                (
                    "What is the subject of the email?",
                    ["sˈʌbd\u{200d}ʒɛkt", "sˈʌbd\u{200d}ʒɛkt"],
                ),
                (
                    "They will subject every patch to review.",
                    ["səbd\u{200d}ʒˈɛkt", "səbd\u{200d}ʒˈɛkt"],
                ),
            ),
            (
                "reject",
                (
                    "That part is a reject.",
                    ["ɹˈid\u{200d}ʒˌɛkt", "ɹˈiːd\u{200d}ʒɛkt"],
                ),
                (
                    "The server will reject the request.",
                    ["ɹəd\u{200d}ʒˈɛkt", "ɹɪd\u{200d}ʒˈɛkt"],
                ),
            ),
            (
                "contrast",
                ("The contrast is too low.", ["kˈɑntɹˌæst", "kˈɒntɹɑːst"]),
                (
                    "We contrast the two approaches.",
                    ["kəntɹˈæst", "kəntɹˈɑːst"],
                ),
            ),
            (
                "convert",
                ("He is a convert to Rust.", ["kˈɑnvˌɜɹt", "kˈɒnvəːt"]),
                ("We convert the file to JSON.", ["kənvˈɜɹt", "kənvˈɜːt"]),
            ),
            (
                "contract",
                ("Sign the contract today.", ["kˈɑntɹˌækt", "kˈɒntɹakt"]),
                (
                    "The market will contract next year.",
                    ["kəntɹˈækt", "kəntɹˈakt"],
                ),
            ),
            (
                "produce",
                (
                    "Fresh produce is expensive.",
                    ["pɹˈo\u{200d}ʊdˌus", "pɹˈɒdjuːs"],
                ),
                ("The build will produce a binary.", ["pɹədˈus", "pɹədjˈuːs"]),
            ),
            (
                "elaborate",
                ("It is an elaborate setup.", ["əlˈæbəɹət", "ɪlˈabəɹət"]),
                (
                    "Could you elaborate on that?",
                    ["əlˈæbəɹˌe\u{200d}ɪt", "ɪlˈabəɹe\u{200d}ɪt"],
                ),
            ),
            (
                "moderate",
                ("The load is moderate.", ["mˈɑdəɹət", "mˈɒdəɹət"]),
                (
                    "Who will moderate the forum?",
                    ["mˈɑdəɹˌe\u{200d}ɪt", "mˈɒdəɹe\u{200d}ɪt"],
                ),
            ),
            (
                "approximate",
                (
                    "Give me an approximate figure.",
                    ["əpɹˈɑksəmət", "əpɹˈɒksɪmət"],
                ),
                (
                    "We can approximate the curve.",
                    ["əpɹˈɑksəmˌe\u{200d}ɪt", "əpɹˈɒksɪme\u{200d}ɪt"],
                ),
            ),
            (
                "alternate",
                ("Use an alternate route.", ["ˈɔltəɹnət", "ɔːltˈɜːnɪt"]),
                (
                    "The colours alternate between rows.",
                    ["ˈɔltəɹnˌe\u{200d}ɪt", "ˈɔːltəne\u{200d}ɪt"],
                ),
            ),
            (
                "associate",
                (
                    "She is an associate at the firm.",
                    ["əsˈo\u{200d}ʊsiət", "əsˈə\u{200d}ʊʃɪət"],
                ),
                (
                    "We associate each key with a value.",
                    ["əsˈo\u{200d}ʊsiˌe\u{200d}ɪt", "əsˈə\u{200d}ʊʃɪe\u{200d}ɪt"],
                ),
            ),
            (
                "estimates",
                ("The estimates were wrong.", ["ˈɛstəməts", "ˈɛstɪməts"]),
                (
                    "It estimates the cost.",
                    ["ˈɛstəmˌe\u{200d}ɪts", "ˈɛstɪme\u{200d}ɪts"],
                ),
            ),
            (
                "house",
                ("The house is quiet.", ["hˈa\u{200d}ʊs", "hˈa\u{200d}ʊs"]),
                (
                    "Where should we house the logs?",
                    ["hˈa\u{200d}ʊz", "hˈa\u{200d}ʊz"],
                ),
            ),
            (
                "houses",
                (
                    "The houses are old.",
                    ["hˈa\u{200d}ʊsᵻz", "hˈa\u{200d}ʊsɪz"],
                ),
                (
                    "This crate houses the parser.",
                    ["hˈa\u{200d}ʊzᵻz", "hˈa\u{200d}ʊzɪz"],
                ),
            ),
            (
                "excuse",
                ("That is no excuse.", ["ɪkskjˈus", "ɪkskjˈuːs"]),
                ("Please excuse the delay.", ["ɪkskjˈuz", "ɪkskjˈuːz"]),
            ),
            (
                "abuse",
                ("Report any abuse.", ["əbjˈus", "əbjˈuːs"]),
                ("Do not abuse the API.", ["əbjˈuz", "əbjˈuːz"]),
            ),
            (
                "use",
                ("What is the use of it?", ["jˈus", "jˈuːs"]),
                ("Use the flag.", ["jˈuz", "jˈuːz"]),
            ),
            (
                "uses",
                ("It has many uses.", ["jˈusᵻz", "jˈuːsɪz"]),
                ("It uses the cache.", ["jˈuzᵻz", "jˈuːzɪz"]),
            ),
        ];
        for (language, pick) in [(Language::EnglishUS, 0), (Language::EnglishGB, 1)] {
            let phonemizer = Phonemizer::new(language);
            for &(word, (noun, nouns), (verb, verbs)) in words {
                assert_ne!(nouns[pick], verbs[pick], "{language:?} {word}");
                for (text, want) in [(noun, nouns[pick]), (verb, verbs[pick])] {
                    let out = phonemizer.phonemize(text).unwrap();
                    assert!(said(&out).contains(&want), "{language:?} {text}: {out}");
                }
            }
        }
    }

    #[test]
    fn two_sound_words_follow_the_grammar() {
        let phonemizer = Phonemizer::new(Language::EnglishGB);
        for (text, word, want) in [
            ("Close the file.", "close", "klˈə\u{200d}ʊz"),
            ("We are close to done.", "close", "klˈə\u{200d}ʊs"),
            ("Use the flag.", "use", "jˈuːz"),
            ("I will use the flag.", "use", "jˈuːz"),
            ("What is the use of it?", "use", "jˈuːs"),
            ("It uses the cache.", "uses", "jˈuːzɪz"),
            ("It has many uses.", "uses", "jˈuːsɪz"),
            ("Tear down the stack.", "tear", "tˈe\u{200d}ə"),
            ("A tear fell.", "tear", "tˈi\u{200d}ə"),
            ("Wind down the server.", "wind", "wˈa\u{200d}ɪnd"),
            ("The wind is strong.", "wind", "wˈɪnd"),
            ("Give me an estimate.", "estimate", "ˈɛstɪmət"),
            ("Estimate the work.", "estimate", "ˈɛstɪme\u{200d}ɪt"),
        ] {
            let out = phonemizer.phonemize(text).unwrap();
            assert!(out.contains(&format!("{want} ")), "{word} in {text}: {out}");
        }
    }

    #[test]
    fn read_record_and_duplicate_follow_the_grammar() {
        for (language, pick) in [(Language::EnglishUS, 0), (Language::EnglishGB, 1)] {
            let phonemizer = Phonemizer::new(language);
            for (text, want) in [
                ("Please read the docs.", ["ɹˈiːd", "ɹˈiːd"]),
                ("I'll read the logs now.", ["ɹˈiːd", "ɹˈiːd"]),
                ("I've read the spec.", ["ɹˈɛd", "ɹˈɛd"]),
                ("She read it twice.", ["ɹˈɛd", "ɹˈɛd"]),
                ("The file was read twice.", ["ɹˈɛd", "ɹˈɛd"]),
                ("Record the session.", ["ɹəkˈɔɹd", "ɹɪkˈɔːd"]),
                ("We record every call.", ["ɹəkˈɔɹd", "ɹɪkˈɔːd"]),
                ("Each record has an ID.", ["ɹˈɛkəɹd", "ɹˈɛkɔːd"]),
                ("Delete the record.", ["ɹˈɛkəɹd", "ɹˈɛkɔːd"]),
                ("It records audio.", ["ɹəkˈɔɹdz", "ɹɪkˈɔːdz"]),
                ("Delete the old records.", ["ɹˈɛkəɹdz", "ɹˈɛkɔːdz"]),
                (
                    "Duplicate the row.",
                    ["dˈuːplᵻkˌe\u{200d}ɪt", "djˈuːplɪkˌe\u{200d}ɪt"],
                ),
                ("Remove the duplicate rows.", ["dˈuːplᵻkət", "djˈuːplɪkət"]),
                ("We found a duplicate.", ["dˈuːplᵻkət", "djˈuːplɪkət"]),
                (
                    "It duplicates the row.",
                    ["dˈuːplᵻkˌe\u{200d}ɪts", "djˈuːplɪkˌe\u{200d}ɪts"],
                ),
                ("Remove the duplicates.", ["dˈuːplᵻkəts", "djˈuːplɪkəts"]),
            ] {
                let out = phonemizer.phonemize(text).unwrap();
                let want = want[pick];
                assert!(
                    out.contains(&format!("{want} ")),
                    "{language:?} {text}: {out}"
                );
            }
        }
    }

    #[test]
    fn a_listed_hyphenated_word_is_one_word() {
        for (language, want) in [
            (Language::EnglishUS, "ɹˌidɹˈa\u{200d}ɪt"),
            (Language::EnglishGB, "ɹˌiːdɹˈa\u{200d}ɪt"),
        ] {
            let out = Phonemizer::new(language)
                .phonemize("Mount it read-write.")
                .unwrap();
            assert!(out.contains(want), "{language:?}: {out}");
        }
    }

    #[test]
    fn a_hyphenated_word_is_said_whole() {
        for (language, want) in [
            (Language::EnglishUS, "ɹˈidˌOnli"),
            (Language::EnglishGB, "ɹˈiːdˌQnli"),
        ] {
            let phonemizer = Phonemizer::new(language);
            for text in ["The disk is read-only.", "A READ-ONLY disk."] {
                let out = phonemizer.phonemize(text).unwrap();
                assert!(out.contains(want), "{language:?} {text}: {out}");
            }
        }
    }

    #[test]
    fn supabase_is_soo_pa_base() {
        let out = Phonemizer::new(Language::EnglishGB)
            .phonemize("Deploy it on Supabase.")
            .unwrap();
        assert!(out.contains(" sˈuːpəbˌAs "), "{out}");
    }

    /// The tool's own word for it: "meez", as in freeze.
    #[test]
    fn mise_is_meez() {
        for (language, want) in [
            (Language::EnglishUS, " mˈiz "),
            (Language::EnglishGB, " mˈiːz "),
        ] {
            let out = Phonemizer::new(language)
                .phonemize("Install it with mise first.")
                .unwrap();
            assert!(out.contains(want), "{language:?}: {out}");
        }
    }

    #[test]
    fn plugin_is_plug_in() {
        for language in [Language::EnglishUS, Language::EnglishGB] {
            let out = Phonemizer::new(language)
                .phonemize("Install the plugin, then the other plugins.")
                .unwrap();
            assert!(out.contains(" plˈʌɡɪn "), "{language:?}: {out}");
            assert!(out.contains(" plˈʌɡɪnz "), "{language:?}: {out}");
        }
    }

    #[test]
    fn a_plural_takes_misakis_ending() {
        let out = Phonemizer::new(Language::EnglishUS)
            .phonemize("Two changelogs.")
            .unwrap();
        assert!(out.contains("ʧˈAnʤlˌɔɡz"), "{out}");
    }

    const BOTH: [Language; 2] = [Language::EnglishUS, Language::EnglishGB];

    /// A phonemiser that says the terms in `vocabulary`, a vocabulary
    /// file's text, the way it says.
    fn saying(language: Language, vocabulary: &str) -> Phonemizer {
        Phonemizer::saying(language, &pronunciations(vocabulary))
    }

    /// `text` as `phonemizer` says it.
    fn say(phonemizer: &Phonemizer, text: &str) -> String {
        phonemizer.phonemize(text).unwrap().trim().to_string()
    }

    /// `words` each said alone and run together as one, the first keeping
    /// its primary stress and the others' made secondary.
    fn compound(phonemizer: &Phonemizer, words: &[&str]) -> String {
        let said = words.iter().enumerate().map(|(i, word)| {
            let ps = say(phonemizer, word);
            if i == 0 { ps } else { ps.replace('ˈ', "ˌ") }
        });
        said.collect()
    }

    /// Asserts `phonemizer` says `want` as a word of `text`.
    fn assert_said(phonemizer: &Phonemizer, text: &str, want: &str) {
        let out = phonemizer.phonemize(text).unwrap();
        assert!(said(&out).contains(&want), "{text}: {want} not in {out}");
    }

    #[test]
    fn a_respelled_term_is_said_as_its_respelling_is() {
        for language in BOTH {
            let plain = Phonemizer::new(language);
            let user = saying(language, "mise: meez\nKokoro: cocoa\nAdweek: ad week");
            assert_eq!(say(&user, "mise"), say(&plain, "meez"), "{language:?}");
            assert_eq!(say(&user, "Kokoro"), say(&plain, "cocoa"), "{language:?}");
            assert_ne!(say(&plain, "Kokoro"), say(&plain, "cocoa"), "{language:?}");

            // Several words are said as one: the first keeps its primary
            // stress and the rest take a secondary one, as a compound does.
            let adweek = compound(&plain, &["ad", "week"]);
            assert_eq!(adweek.matches('ˈ').count(), 1, "{language:?}: {adweek}");
            assert!(adweek.contains('ˌ'), "{language:?}: {adweek}");
            assert_eq!(say(&user, "Adweek"), adweek, "{language:?}");
            assert_ne!(say(&plain, "Adweek"), adweek, "{language:?}: no guess");
            assert_said(&user, "I read it in Adweek, with mise.", &adweek);
        }
    }

    #[test]
    fn a_terms_phonemes_are_spoken_as_given() {
        for language in BOTH {
            let user = saying(language, "nginx: /ɛnʤˈɪnks/\nZustand: /tsˈuːʃtant/");
            assert_eq!(say(&user, "nginx"), "ɛnʤˈɪnks", "{language:?}");
            assert_eq!(say(&user, "Zustand"), "tsˈuːʃtant", "{language:?}");
            let text = "Put nginx before Zustand now.";
            assert_said(&user, text, "ɛnʤˈɪnks");
            assert_said(&user, text, "tsˈuːʃtant");
        }
    }

    #[test]
    fn a_users_word_follows_in_any_case_and_in_its_plural_and_possessive() {
        // misaki's plural ending after a z, in each accent.
        for (language, after_z) in [(Language::EnglishUS, "ᵻz"), (Language::EnglishGB, "ɪz")] {
            let plain = Phonemizer::new(language);
            let user = saying(
                language,
                "mise: meez\nAdweek: ad week\nZustand: /tsˈuːʃtant/",
            );
            for (word, want, ending) in [
                ("mise", say(&plain, "meez"), after_z),
                ("Adweek", compound(&plain, &["ad", "week"]), "s"),
                ("Zustand", "tsˈuːʃtant".to_string(), "s"),
            ] {
                for form in forms(word) {
                    assert_said(&user, &format!("Check the {form} now."), &want);
                }
                let plural = format!("{want}{ending}");
                let lower = word.to_lowercase();
                for text in [
                    format!("Two {word}s."),
                    format!("Two {lower}s."),
                    format!("The {word}'s name."),
                    format!("The {lower}’s name."),
                ] {
                    assert_said(&user, &text, &plural);
                }
            }
        }
    }

    #[test]
    fn a_plural_the_dictionary_lists_follows_the_users_word() {
        for (language, after_ch) in [(Language::EnglishUS, "ᵻz"), (Language::EnglishGB, "ɪz")] {
            let plain = Phonemizer::new(language);
            let user = saying(
                language,
                "router: rotor\ncache: catch\ndo: dew\nCanva: can va",
            );
            // The dictionary lists routers and caches, and reads each as
            // its own router and cache with the ending.
            let routers = format!("{}z", say(&plain, "rotor"));
            assert_ne!(say(&plain, "routers"), routers, "{language:?}");
            assert_said(&user, "Two routers.", &routers);
            assert_said(&user, "Two Routers.", &routers);
            let caches = format!("{}{after_ch}", say(&plain, "catch"));
            assert_said(&user, "It caches the lot.", &caches);
            // Does and canvas are words of their own.
            for word in ["does", "canvas"] {
                assert_eq!(say(&user, word), say(&plain, word), "{language:?}");
            }

            // A plural the user lists is theirs.
            let user = saying(language, "routers: rowters\nrouter: rotor");
            assert_said(&user, "Two routers.", &say(&plain, "rowters"));
            assert_said(&user, "One router.", &say(&plain, "rotor"));
        }
    }

    #[test]
    fn a_users_word_wins_over_pssts_own_and_misakis() {
        for language in BOTH {
            let plain = Phonemizer::new(language);
            // `WORDS` lists GitHub and mise, `BY_TAG` live, and misaki's
            // dictionary water.
            let user = saying(
                language,
                "GitHub: git hoob\nmise: /mˈIs/\nlive: liv\nwater: wotter",
            );
            let github = compound(&plain, &["git", "hoob"]);
            for form in forms("GitHub") {
                assert_said(&user, &format!("Check the {form} now."), &github);
            }
            for form in forms("mise") {
                assert_said(&user, &format!("Check the {form} now."), "mˈIs");
            }
            // Whatever its part of speech.
            let liv = say(&plain, "liv");
            assert_ne!(liv, "lˈIv", "{language:?}");
            for text in ["We go live tomorrow.", "I live in London."] {
                assert_said(&user, text, &liv);
            }
            let wotter = say(&plain, "wotter");
            assert_ne!(say(&plain, "water"), wotter, "{language:?}");
            assert_eq!(say(&user, "water"), wotter, "{language:?}");
            assert_eq!(say(&user, "Water"), wotter, "{language:?}");
        }
    }

    #[test]
    fn a_users_hyphenated_word_is_said_whole() {
        for language in BOTH {
            let plain = Phonemizer::new(language);
            let user = saying(language, "read-only: red only\nvue-router: view rooter");
            let read_only = compound(&plain, &["red", "only"]);
            assert_said(&user, "The disk is read-only.", &read_only);
            let vue_router = compound(&plain, &["view", "rooter"]);
            assert_said(&user, "Add vue-router to it.", &vue_router);
        }
    }

    #[test]
    fn a_phonemiser_tells_how_the_user_says_a_word() {
        let language = Language::EnglishUS;
        let plain = Phonemizer::new(language);
        let user = saying(language, "Adweek: ad week\nnginx: /ɛnʤˈɪnks/");
        let adweek = compound(&plain, &["ad", "week"]);
        assert_eq!(user.said("nginx"), Some("ɛnʤˈɪnks"));
        assert_eq!(user.said("Adweek"), Some(adweek.as_str()));
        assert_eq!(user.said("ADWEEK"), Some(adweek.as_str()));
        assert_eq!(user.said("mise"), None, "say's own word, not the user's");
        assert_eq!(plain.said("nginx"), None);
    }
}
