//! Phonemes for the languages Kokoro's non-English voices speak natively,
//! guessed word by word by Charsiu's multilingual grapheme-to-phoneme model
//! (a 12-layer tiny ByT5; code MIT, the weights' licence unconfirmed) and
//! mapped onto the phonemes Kokoro's voices were trained on. Its ONNX
//! graphs, quantised to int8, are embedded in the binary;
//! `scripts/export-charsiu.py` makes them. Numbers are read as words
//! first. A word the model can't take or finish is left out of the speech
//! with a warning, so phonemising never fails. Each language has its own
//! mapping and numbers.

use super::g2p::Phonemizer;
use super::{french, hindi, italian, portuguese, spanish};
use crate::language::Language;
use anyhow::{Context, Result, anyhow, bail, ensure};
use ort::session::Session;
use ort::value::Tensor;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

/// ByT5 ids 0 to 2 are `<pad> </s> <unk>`; byte b is id b + 3.
const OFFSET: i64 = 3;
/// The decoder starts from `<pad>`.
const PAD: i64 = 0;
const EOS: i64 = 1;
/// The longest word, in UTF-8 bytes, sent to the model, as in
/// scripts/export-charsiu.py.
const MAX_WORD: usize = 64;
/// Words remembered, with their phonemes, most recently used kept.
const RECENT: usize = 512;
/// Punctuation Kokoro pauses at. Any other symbol is dropped.
const PAUSES: &str = ",.!?;:…—";

/// The most tokens the decoder may emit before `</s>` for a word of
/// `bytes` UTF-8 bytes. scripts/export-charsiu.py uses the same bound.
fn max_tokens(bytes: usize) -> usize {
    2 * bytes + 16
}

/// `word` after Charsiu's `tag` for its language, as token ids.
fn tokens(tag: &str, word: &str) -> Vec<i64> {
    format!("{tag}: {word}")
        .bytes()
        .map(|b| i64::from(b) + OFFSET)
        .collect()
}

/// An encoder over the tagged word's bytes and a decoder run once per
/// output byte, each step over the whole output so far.
struct Model {
    encoder: Mutex<Session>,
    decoder: Mutex<Session>,
}

impl Model {
    fn embedded() -> Result<Self> {
        let encoder = include_bytes!("../../assets/charsiu/encoder.onnx");
        let decoder = include_bytes!("../../assets/charsiu/decoder.onnx");
        Ok(Self {
            encoder: Mutex::new(session(encoder).context("charsiu encoder")?),
            decoder: Mutex::new(session(decoder).context("charsiu decoder")?),
        })
    }

    /// Greedy decode of `ids`: from `<pad>`, append each step's likeliest
    /// token until `</s>`, failing if it hasn't come within `limit` tokens.
    fn decode(&self, ids: Vec<i64>, limit: usize) -> Result<String> {
        let n = ids.len();
        let hidden = {
            let mut encoder = lock(&self.encoder);
            let input_ids = Tensor::from_array(([1usize, n], ids))?;
            encoder
                .run(ort::inputs!["input_ids" => input_ids])?
                .remove("encoder_hidden_states")
                .context("no encoder_hidden_states")?
        };
        let mut decoder = lock(&self.decoder);
        let mut out = vec![PAD];
        while out.len() <= limit + 1 {
            let decoder_input_ids = Tensor::from_array(([1usize, out.len()], out.clone()))?;
            let outputs = decoder.run(ort::inputs![
                "decoder_input_ids" => decoder_input_ids,
                "encoder_hidden_states" => &hidden,
            ])?;
            let (_, logits) = outputs
                .get("logits")
                .context("no logits")?
                .try_extract_tensor::<f32>()?;
            let next = logits
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(id, _)| id as i64)
                .context("no logits")?;
            if next == EOS {
                let bytes: Vec<u8> = out[1..]
                    .iter()
                    .filter_map(|&id| u8::try_from(id - OFFSET).ok())
                    .collect();
                let ipa = String::from_utf8(bytes).context("not UTF-8")?;
                ensure!(!ipa.is_empty(), "no phonemes");
                return Ok(ipa);
            }
            out.push(next);
        }
        bail!("no end within {limit} tokens")
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A CPU session on one thread, as fallback.rs builds its own.
fn session(model: &[u8]) -> Result<Session> {
    // The builder's error embeds non-Send ONNX Runtime pointers, so it is
    // rendered to a message rather than crossing `?` (see kokoro.rs).
    Session::builder(&super::environment()?)?
        .with_intra_threads(1)
        .map_err(|e| anyhow!("configure threads: {e}"))?
        .commit_from_memory(model)
        .map_err(Into::into)
}

type Key = (Language, String);

/// Recent words and their phonemes, None for a word left out.
#[derive(Default)]
struct Recent {
    words: HashMap<Key, (Option<String>, u64)>,
    clock: u64,
}

impl Recent {
    fn get(&mut self, key: &Key) -> Option<Option<String>> {
        self.clock += 1;
        let (phonemes, used) = self.words.get_mut(key)?;
        *used = self.clock;
        Some(phonemes.clone())
    }

    /// Remembers `key`, forgetting the least recently used word if full.
    fn put(&mut self, key: Key, phonemes: Option<String>) {
        if self.words.len() >= RECENT && !self.words.contains_key(&key) {
            let oldest = self
                .words
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                self.words.remove(&oldest);
            }
        }
        self.clock += 1;
        self.words.insert(key, (phonemes, self.clock));
    }
}

enum Piece<'a> {
    Word(&'a str),
    Pause(char),
}

/// Joins letters into words: Devanagari's virama and nukta, and the zero
/// width joiners, are not alphabetic.
fn in_word(c: char) -> bool {
    c.is_alphabetic() || matches!(c, '\u{093C}' | '\u{094D}' | '\u{200C}' | '\u{200D}')
}

/// `text` as words, apostrophes inside them kept, and the punctuation
/// Kokoro pauses at. Anything else separates words.
fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut start = None;
    let apostrophe = |c: char| matches!(c, '\'' | '’');
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        if in_word(c) || (apostrophe(c) && start.is_some()) {
            start.get_or_insert(i);
            continue;
        }
        if let Some(from) = start.take() {
            let word = text[from..i].trim_end_matches(apostrophe);
            pieces.push(Piece::Word(word));
        }
        if PAUSES.contains(c) {
            pieces.push(Piece::Pause(c));
        }
    }
    pieces
}

/// Whether `c` is a letter of the script `language` is written in.
fn in_script(language: Language, c: char) -> bool {
    match language {
        Language::Hindi => ('\u{0900}'..='\u{097F}').contains(&c),
        _ => c.is_alphabetic() && (c <= '\u{024F}' || ('\u{1E00}'..='\u{1EFF}').contains(&c)),
    }
}

/// `text` with its numbers written as words in `language`.
fn read_numbers(language: Language, text: &str) -> Cow<'_, str> {
    match language {
        Language::English | Language::German | Language::Japanese => text.into(),
        Language::Spanish => spanish::read_numbers(text).into(),
        Language::French => french::read_numbers(text).into(),
        Language::Italian => italian::read_numbers(text).into(),
        Language::Portuguese => portuguese::read_numbers(text).into(),
        Language::Hindi => hindi::read_numbers(text).into(),
    }
}

/// Charsiu's IPA for the lowercase `word` in Kokoro's phonemes. English
/// and Japanese, which have their own phonemisers, never get here.
fn map(language: Language, word: &str, ipa: &str) -> String {
    match language {
        Language::English | Language::German | Language::Japanese => ipa.into(),
        Language::Spanish => spanish::map(word, ipa),
        Language::French => french::map(word, ipa),
        Language::Italian => italian::map(word, ipa),
        Language::Portuguese => portuguese::map(word, ipa),
        Language::Hindi => hindi::map(word, ipa),
    }
}

/// The phonemiser for every language but English, with the model built on
/// first use.
#[derive(Default)]
pub struct Multilingual {
    model: OnceLock<Option<Model>>,
    recent: Mutex<Recent>,
}

impl Multilingual {
    /// `text` in `language` as Kokoro's phonemes. Never fails: a word that
    /// can't be phonemised is left out with a warning. English is misaki's,
    /// in g2p.rs, and comes back empty.
    pub fn phonemize(&self, language: Language, text: &str) -> String {
        self.phonemize_with(language, text, None)
    }

    /// As `phonemize`, the user's words said as `american`, the American
    /// phonemiser, says them.
    pub fn phonemize_with(
        &self,
        language: Language,
        text: &str,
        american: Option<&Phonemizer>,
    ) -> String {
        let Some(tag) = language.charsiu() else {
            tracing::warn!("{} is not phonemised by Charsiu", language.name());
            return String::new();
        };
        let text = read_numbers(language, text);
        let mut out = String::new();
        for piece in pieces(&text) {
            match piece {
                Piece::Word(word) => {
                    // The user's word, over say's own and the language's.
                    let said = american.and_then(|american| american.said(word));
                    let said = said.map(str::to_string);
                    if let Some(phonemes) = said.or_else(|| self.word(language, tag, word)) {
                        if !out.is_empty() {
                            out.push(' ');
                        }
                        out.push_str(&phonemes);
                    }
                }
                Piece::Pause(c) if !out.is_empty() => out.push(c),
                Piece::Pause(_) => {}
            }
        }
        out
    }

    fn model(&self) -> Option<&Model> {
        self.model
            .get_or_init(|| {
                Model::embedded()
                    .inspect_err(|e| tracing::warn!("charsiu unavailable: {e:#}"))
                    .ok()
            })
            .as_ref()
    }

    /// `word`'s phonemes, remembered or guessed.
    fn word(&self, language: Language, tag: &str, word: &str) -> Option<String> {
        let lower = word.to_lowercase();
        // A word in another script cannot be the language's own: it is a
        // developer word in any case, or left out.
        let own = lower.chars().any(|c| in_script(language, c));
        if let Some(phonemes) = super::lexicon::american(word, !own) {
            return Some(phonemes.to_string());
        }
        let word = lower;
        if !own {
            tracing::warn!(
                "a word ({} chars) is not written in {}; leaving it out",
                word.chars().count(),
                language.name()
            );
            return None;
        }
        if word.len() > MAX_WORD {
            tracing::warn!(
                "a word ({} chars) is too long to phonemise; leaving it out",
                word.chars().count()
            );
            return None;
        }
        let key = (language, word);
        if let Some(known) = lock(&self.recent).get(&key) {
            return known;
        }
        let phonemes = self.guess(language, tag, &key.1);
        lock(&self.recent).put(key, phonemes.clone());
        phonemes
    }

    fn guess(&self, language: Language, tag: &str, word: &str) -> Option<String> {
        let Some(model) = self.model() else {
            tracing::warn!(
                "no phonemiser for a word ({} chars); leaving it out",
                word.chars().count()
            );
            return None;
        };
        match model.decode(tokens(tag, word), max_tokens(word.len())) {
            Ok(ipa) => Some(map(language, word, &ipa)),
            Err(e) => {
                tracing::warn!(
                    "charsiu failed on a word ({} chars), leaving it out: {e:#}",
                    word.chars().count()
                );
                None
            }
        }
    }

    #[cfg(test)]
    fn remembered(&self) -> usize {
        lock(&self.recent).words.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::kokoro::Vocab;
    use crate::vocabulary::pronunciations;

    const ES: Language = Language::Spanish;

    #[test]
    fn a_two_sound_english_word_is_left_to_the_language() {
        // "record" is listed by part of speech for English only; in French
        // it is a French word.
        let out = Multilingual::default().phonemize(Language::French, "un record");
        assert!(
            !out.contains("ɹˈɛkəɹd") && !out.contains("ɹəkˈɔɹd"),
            "{out}"
        );
    }

    #[test]
    fn a_developer_word_is_said_as_developers_say_it_in_any_language() {
        let multilingual = Multilingual::default();
        for language in [ES, Language::French, Language::Hindi] {
            let out = multilingual.phonemize(language, "Mira el CHANGELOG");
            assert!(out.contains("ʧˈAnʤlˌɔɡ"), "{language:?}: {out}");
        }
    }

    #[test]
    fn a_lower_case_word_is_the_languages_own_beside_a_developer_word_in_capitals() {
        let multilingual = Multilingual::default();
        // TODO is a developer word; "todo" is Spanish and Portuguese for
        // "all".
        for (language, text, want) in [
            (ES, "Todo está listo.", "tˈoðo estˈa lˈisto."),
            (ES, "Ya está todo.", "ʝˈa estˈa tˈoðo."),
            (Language::Portuguese, "todo", "tˈodu"),
        ] {
            assert_eq!(multilingual.phonemize(language, text), want, "{text}");
        }
        for language in [ES, Language::Portuguese] {
            let out = multilingual.phonemize(language, "Hay un TODO.");
            assert!(out.contains("tə dˈuː"), "{language:?}: {out}");
        }
        // Hindi has no word in Latin letters to take it for.
        let out = multilingual.phonemize(Language::Hindi, "todo ठीक है");
        assert!(out.starts_with("tə dˈuː "), "{out}");
    }

    /// mise is in lower case as a developer word too, and an everyday
    /// French word: both sound the same.
    #[test]
    fn french_says_mise_as_developers_do() {
        let multilingual = Multilingual::default();
        let french = multilingual.guess(Language::French, "<fra>", "mise");
        assert_eq!(
            french.as_deref(),
            crate::tts::lexicon::american("mise", false)
        );
    }

    #[test]
    fn a_users_word_is_said_their_way_in_any_language() {
        let said = pronunciations("Adweek: ad week\nchangelog: /ʧˈeɪnʤlɑɡ/");
        let american = Phonemizer::saying(misaki_rs::Language::EnglishUS, &said);
        let adweek = american.said("Adweek").unwrap();
        let multilingual = Multilingual::default();
        for language in [ES, Language::French, Language::Hindi] {
            let text = "Mira el ADWEEK y el Changelog";
            let out = multilingual.phonemize_with(language, text, Some(&american));
            assert!(out.contains(adweek), "{language:?}: {out}");
            // Over say's own word, which stands without the user's.
            assert!(out.contains("ʧˈeɪnʤlɑɡ"), "{language:?}: {out}");
            let out = multilingual.phonemize(language, text);
            assert!(out.contains("ʧˈAnʤlˌɔɡ"), "{language:?}: {out}");
            assert!(!out.contains(adweek), "{language:?}: {out}");
        }
    }

    #[test]
    fn a_word_is_its_tag_and_utf8_bytes_each_plus_3() {
        let want: Vec<i64> = "<spa>: día".bytes().map(|b| i64::from(b) + 3).collect();
        assert_eq!(tokens("<spa>", "día"), want);
        assert_eq!(tokens("<spa>", "día")[7..], [103, 198, 176, 100]);
    }

    #[test]
    fn the_decode_bound_grows_with_the_word() {
        assert_eq!(max_tokens(4), 24);
        assert_eq!(max_tokens(MAX_WORD), 144);
    }

    #[test]
    fn a_decode_that_runs_past_its_bound_fails() {
        let model = Model::embedded().unwrap();
        // As PyTorch's `generate` decodes it in scripts/export-charsiu.py.
        assert_eq!(model.decode(tokens("<spa>", "hola"), 3).unwrap(), "ola");
        assert!(
            model.decode(tokens("<spa>", "hola"), 2).is_err(),
            "3 bytes in 2"
        );
    }

    #[test]
    fn spanish_is_spoken_in_kokoros_phonemes() {
        let multilingual = Multilingual::default();
        assert_eq!(
            multilingual.phonemize(ES, "Listo, he corregido la prueba."),
            "lˈisto, ˈe korexˈiðo la pɾwˈeβa."
        );
        let vocab = Vocab::embedded().unwrap();
        for text in [
            "He revisado el código y encontré un error en la función que calcula los impuestos.",
            "¿Quieres que actualice las dependencias antes de abrir la solicitud de cambios?",
            "No he podido conectar con la base de datos, así que voy a reintentarlo en un minuto.",
        ] {
            let ps = multilingual.phonemize(ES, text);
            assert_eq!(
                vocab.encode(&ps).len(),
                ps.chars().count(),
                "{text}: {ps} has phonemes Kokoro lacks"
            );
        }
    }

    #[test]
    fn every_language_is_spoken_in_kokoros_phonemes() {
        let multilingual = Multilingual::default();
        let vocab = Vocab::embedded().unwrap();
        for (language, text, want) in [
            (
                Language::French,
                "C'est fait, j'ai corrigé le test.",
                "sɛ fˈɛ, ʒɛ kɔʁiʒˈe lə tˈɛst.",
            ),
            (
                Language::Italian,
                "Fatto, ho corretto il test.",
                "fatto, ɔ korretto il tɛst.",
            ),
            (
                Language::Portuguese,
                "Pronto, corrigi o teste.",
                "pɾˈo\u{303}tu, koʁiʒˈi ɔ tˈɛsʧi.",
            ),
            (
                Language::Hindi,
                "हो गया, मैंने टेस्ट ठीक कर दिया है।",
                "hoː ɡˈʌjaː, mˈɛ\u{303}ːnneː ʈˈeːsʈ ʈʰˈiːk kˈʌɾ dˈijaː hɛː",
            ),
        ] {
            let ps = multilingual.phonemize(language, text);
            assert_eq!(ps, want, "{text}");
            assert_eq!(
                vocab.encode(&ps).len(),
                ps.chars().count(),
                "{text}: {ps} has phonemes Kokoro lacks"
            );
        }
    }

    #[test]
    fn numbers_are_read_before_they_are_phonemised() {
        let multilingual = Multilingual::default();
        let ps = multilingual.phonemize(ES, "Hay 3 pruebas fallidas.");
        assert_eq!(ps, multilingual.phonemize(ES, "Hay tres pruebas fallidas."));
        assert!(ps.contains("tɾˈes"), "{ps}");
        for (language, digits, words) in [
            (Language::French, "Il y a 3 tests.", "Il y a trois tests."),
            (Language::Italian, "Ci sono 3 test.", "Ci sono tre test."),
            (Language::Portuguese, "Há 3 testes.", "Há três testes."),
            (Language::Hindi, "3 टेस्ट फ़ेल हैं", "तीन टेस्ट फ़ेल हैं"),
        ] {
            assert_eq!(
                multilingual.phonemize(language, digits),
                multilingual.phonemize(language, words),
                "{digits}"
            );
        }
    }

    #[test]
    fn punctuation_kokoro_pauses_at_is_kept_and_the_rest_dropped() {
        let multilingual = Multilingual::default();
        let ps = multilingual.phonemize(ES, "¿Sí? ¡No! (Quizá) «ya»; bueno: vale…");
        assert_eq!(ps, "sˈi? nˈo! kisˈa ʝˈa; bwˈeno: bˈale…");
    }

    #[test]
    fn a_word_is_phonemised_once_and_remembered() {
        let multilingual = Multilingual::default();
        let once = multilingual.phonemize(ES, "prueba");
        assert_eq!(
            multilingual.phonemize(ES, "Prueba prueba PRUEBA"),
            [once.as_str(); 3].join(" ")
        );
        assert_eq!(multilingual.remembered(), 1);
    }

    #[test]
    fn only_the_most_recent_words_are_remembered() {
        let mut recent = Recent::default();
        for i in 0..RECENT + 10 {
            recent.put((ES, format!("w{i}")), Some(i.to_string()));
        }
        assert_eq!(recent.words.len(), RECENT);
        assert_eq!(
            recent.get(&(ES, "w0".into())),
            None,
            "the oldest went first"
        );
        let last = format!("w{}", RECENT + 9);
        assert_eq!(
            recent.get(&(ES, last)),
            Some(Some((RECENT + 9).to_string()))
        );

        // A word asked for again is recent again.
        let mut recent = Recent::default();
        for i in 0..RECENT {
            recent.put((ES, format!("w{i}")), None);
        }
        recent.get(&(ES, "w0".into()));
        recent.put((ES, "new".into()), None);
        assert!(recent.get(&(ES, "w0".into())).is_some(), "kept");
        assert!(recent.get(&(ES, "w1".into())).is_none(), "evicted");
    }

    #[test]
    fn never_fails_and_leaves_out_what_the_model_cannot_take() {
        let multilingual = Multilingual::default();
        let long = "a".repeat(MAX_WORD + 1);
        // Taken, but the model repeats itself and never ends.
        let endless = "ab".repeat(MAX_WORD / 2);
        for (text, want) in [
            ("", ""),
            ("¿¡", ""),
            ("🙂 🙂", ""),
            ("Привет", ""),
            (long.as_str(), ""),
            (endless.as_str(), ""),
            ("sí Привет", "sˈi"),
            ("sí 🙂.", "sˈi."),
        ] {
            assert_eq!(multilingual.phonemize(ES, text), want, "{text}");
        }
        let ps = multilingual.phonemize(ES, "supercalifragilisticoespialidoso");
        assert_eq!(ps, "supeɾkalifɾaxilistikoespjaliðˈoso");
    }

    #[test]
    fn english_is_left_to_misaki() {
        assert_eq!(
            Multilingual::default().phonemize(Language::English, "hello"),
            ""
        );
    }
}
