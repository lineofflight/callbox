//! Grapheme to phoneme via the pure-Rust misaki port. Every voice is
//! phonemised as English: British English for `b*` voices, American English
//! for the rest, as OpenWhisperer's English Kokoro does, so a French voice
//! speaks English with its accent. A word misaki's lexicon lacks goes to
//! the fallback in `fallback.rs`: an initialism is spelled out, anything
//! else guessed by a small embedded model. Developer words misaki lacks or
//! gets wrong are added to its dictionary first, from `lexicon.rs`, and
//! over them the words the user's vocabulary says how to pronounce. Where
//! a word has two sounds, misaki picks one by its part of speech, which
//! spaCy's tagger (`tagger.rs`) gives it. There is no espeak and no data
//! directory.
//!
//! misaki's dictionary cannot change once its phonemiser is built, so a
//! change to the vocabulary's pronunciations builds the phonemiser again
//! (see `Phonemizers`).

use super::fallback::Unknown;
use super::tagger;
use crate::vocabulary::{Pronunciation, Said, Vocabulary};
use crate::voices::Accent;
use misaki_rs::{G2P, Language};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError};

pub struct Phonemizer {
    g2p: Arc<G2P>,
    /// The user's words, in lower case, and their phonemes.
    said: HashMap<String, String>,
}

/// The part-of-speech tagger misaki reads each word's tag from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tags {
    /// misaki-rs's own, NLTK's averaged perceptron.
    Perceptron,
    /// spaCy's en_core_web_sm, which Python misaki uses.
    Spacy,
}

/// The tagger say phonemises with.
pub const TAGS: Tags = Tags::Spacy;

/// The misaki language a voice with `accent` is phonemised in.
pub fn language(accent: Accent) -> Language {
    match accent {
        Accent::British => Language::EnglishGB,
        _ => Language::EnglishUS,
    }
}

impl Phonemizer {
    pub fn new(language: Language) -> Self {
        Self::tagged(language, TAGS)
    }

    /// A phonemiser whose words are tagged by `tags`.
    pub fn tagged(language: Language, tags: Tags) -> Self {
        Self::build(language, tags, &[])
    }

    /// A phonemiser that says each term in `said` the user's way, over
    /// say's own words and misaki's, and as one of misaki's words: in any
    /// case, plurals and all. A respelling is said as a phonemiser without
    /// the user's words says it (see `respell`), and a term whose
    /// respelling it cannot say is left out (see `words`).
    pub fn saying(language: Language, said: &[Said]) -> Self {
        let respelt = |(_, how): &Said| matches!(how, Pronunciation::Respelling(_));
        // Built to say the respellings, then dropped.
        let plain = said.iter().any(respelt).then(|| Self::new(language));
        let words = words(said, |text| plain.as_ref()?.respell(text));
        Self::build(language, TAGS, &words)
    }

    /// A phonemiser tagged by `tags` that says each of `words`, the user's,
    /// with the phonemes beside it.
    fn build(language: Language, tags: Tags, words: &[(String, String)]) -> Self {
        // The fallback spells with the G2P it serves.
        let g2p = Arc::new_cyclic(|g2p| {
            let fallback = Unknown::new(language, g2p.clone());
            let mut g2p = G2P::with_fallback(language, Some(Box::new(fallback)));
            if tags == Tags::Spacy {
                g2p.set_tagger(Box::new(tagger::shared()));
            }
            super::lexicon::add(&mut g2p, language, words);
            g2p
        });
        let said = words
            .iter()
            .map(|(word, phonemes)| (key(word), phonemes.clone()))
            .collect();
        Self { g2p, said }
    }

    /// `respelling` said as one word: each of its words as this phonemiser
    /// says it alone, run together, the first keeping its primary stress
    /// and the later ones' made secondary, as a compound's is. `None` if
    /// nothing of it can be said.
    fn respell(&self, respelling: &str) -> Option<String> {
        let words = respelling
            .split(|c: char| c.is_whitespace() || c == '-')
            .filter(|word| !word.is_empty());
        let mut said = String::new();
        for (i, word) in words.enumerate() {
            let phonemes: String = self.phonemize(word).ok()?.split_whitespace().collect();
            said.push_str(&if i == 0 {
                phonemes
            } else {
                phonemes.replace('ˈ', "ˌ")
            });
        }
        (!said.is_empty()).then_some(said)
    }

    /// How the user says `word`, in any case, if they say: its phonemes,
    /// for a voice speaking another language to say it the same way.
    pub fn said(&self, word: &str) -> Option<&str> {
        self.said.get(&key(word)).map(String::as_str)
    }

    /// `text` in Kokoro's phonemes. A curly apostrophe, which agents often
    /// write, is read as a straight one: misaki knows only "I'll", and
    /// would spell the "ll" of "I’ll" out as letters.
    pub fn phonemize(&self, text: &str) -> anyhow::Result<String> {
        let (phonemes, _tokens) = self
            .g2p
            .g2p(&text.replace('’', "'"))
            .map_err(|e| anyhow::anyhow!("g2p failed: {e:?}"))?;
        Ok(phonemes)
    }
}

/// Each term of `said` and its phonemes, a respelling's as `respell` says
/// it. A term whose respelling cannot be said, or that `respell` panics
/// on, is left out with a warning, as the vocabulary leaves out a
/// malformed one: a panic in misaki must not stop say starting.
fn words(said: &[Said], respell: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let mut words = Vec::new();
    for (term, how) in said {
        let phonemes = match how {
            Pronunciation::Phonemes(phonemes) => Ok(phonemes.clone()),
            Pronunciation::Respelling(text) => catch_unwind(AssertUnwindSafe(|| respell(text)))
                .map_err(|_| "the phonemiser failed on its respelling")
                .and_then(|phonemes| phonemes.ok_or("its respelling cannot be said")),
        };
        match phonemes {
            Ok(phonemes) => words.push((term.clone(), phonemes)),
            Err(why) => {
                tracing::warn!("vocabulary: the pronunciation of {term} is ignored: {why}");
            }
        }
    }
    words
}

/// What a user's word is found under, whatever its case or apostrophe.
fn key(word: &str) -> String {
    word.replace('’', "'").to_lowercase()
}

/// One phonemiser per language, each built on first use and shared by
/// every accent phonemised in it, and built again when the pronunciations
/// in the user's vocabulary change.
#[derive(Default)]
pub struct Phonemizers {
    vocabulary: Vocabulary,
    us: Slot,
    gb: Slot,
}

/// A language's phonemiser, and the pronunciations it was built to say.
type Slot = Mutex<Option<(Arc<[Said]>, Arc<Phonemizer>)>>;

impl Phonemizers {
    /// Phonemisers that say the words in `vocabulary` as it says, and
    /// follow its file as it changes.
    pub fn saying(vocabulary: Vocabulary) -> Self {
        Self {
            vocabulary,
            ..Self::default()
        }
    }

    /// The phonemiser for a voice with `accent`, saying the vocabulary's
    /// words as the file says now. Checks the file on every call, and
    /// builds the phonemiser again only when a pronunciation in it
    /// changed. Blocks, on the file system and while it builds.
    pub fn get(&self, accent: Accent) -> Arc<Phonemizer> {
        let language = language(accent);
        let slot = match language {
            Language::EnglishUS => &self.us,
            Language::EnglishGB => &self.gb,
        };
        let said = self.vocabulary.pronunciations();
        let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((built, phonemizer)) = &*slot
            && *built == said
        {
            return phonemizer.clone();
        }
        if slot.is_some() {
            tracing::info!(
                "vocabulary: {} pronunciations now, building {language:?}'s phonemiser again",
                said.len()
            );
        }
        let phonemizer = Arc::new(Phonemizer::saying(language, &said));
        *slot = Some((said, phonemizer.clone()));
        phonemizer
    }

    /// The American phonemiser when the user says any word their own way,
    /// for a voice speaking another language to say it as that does.
    /// `None`, and nothing built, when they say none.
    pub fn american(&self) -> Option<Arc<Phonemizer>> {
        let said = self.vocabulary.pronunciations();
        (!said.is_empty()).then(|| self.get(Accent::American))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn produces_ipa_for_plain_english() {
        for language in [Language::EnglishUS, Language::EnglishGB] {
            let out = Phonemizer::new(language).phonemize("Hello world").unwrap();
            assert!(!out.is_empty());
            assert!(!out.is_ascii(), "expected IPA characters, got {out}");
        }
    }

    #[test]
    fn british_voices_are_phonemised_as_british_english_and_the_rest_as_american() {
        for accent in Accent::ALL {
            let want = if accent == Accent::British {
                Language::EnglishGB
            } else {
                Language::EnglishUS
            };
            assert_eq!(language(accent), want, "{accent:?}");
        }
        let word = "water";
        let us = Phonemizer::new(Language::EnglishUS)
            .phonemize(word)
            .unwrap();
        let gb = Phonemizer::new(Language::EnglishGB)
            .phonemize(word)
            .unwrap();
        assert_ne!(us, gb, "{word}: both {us}");
    }

    #[test]
    fn known_words_and_initialisms_are_phonemised_as_misaki_alone_does() {
        for language in [Language::EnglishUS, Language::EnglishGB] {
            let phonemizer = Phonemizer::new(language);
            let plain = G2P::new(language);
            for text in [
                "Hello world, this is a test of the water.",
                "Check the MCP server, the API and the URL.",
            ] {
                assert_eq!(
                    phonemizer.phonemize(text).unwrap(),
                    plain.g2p(text).unwrap().0,
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn unknown_words_are_guessed_in_the_voices_english() {
        let phonemizers = Phonemizers::default();
        for (accent, want) in [
            (Accent::American, "zˈʌstˌænd"),
            (Accent::French, "zˈʌstˌænd"),
            (Accent::British, "zˈʌstand"),
        ] {
            let got = phonemizers.get(accent).phonemize("Zustand").unwrap();
            assert_eq!(got.trim_end(), want, "{accent:?}");
        }
    }

    #[test]
    fn a_curly_apostrophe_is_read_as_a_straight_one() {
        for language in [Language::EnglishUS, Language::EnglishGB] {
            let phonemizer = Phonemizer::new(language);
            for (curly, straight) in [
                ("I’ll take a look.", "I'll take a look."),
                ("Don’t worry, it’s fine.", "Don't worry, it's fine."),
            ] {
                assert_eq!(
                    phonemizer.phonemize(curly).unwrap(),
                    phonemizer.phonemize(straight).unwrap(),
                    "{curly}"
                );
            }
        }
    }

    #[test]
    fn an_initialisms_plural_ends_in_z() {
        let phonemizer = Phonemizer::new(Language::EnglishUS);
        for text in ["Two MCPs.", "The MCP's tools."] {
            let got = phonemizer.phonemize(text).unwrap();
            assert!(got.contains("pˈiz"), "{text}: {got}");
        }
    }

    fn tags(phonemizer: &Phonemizer, text: &str) -> Vec<String> {
        let (_, tokens) = phonemizer.g2p.g2p(text).unwrap();
        tokens.into_iter().map(|t| t.tag).collect()
    }

    #[test]
    fn tags_with_spacy_unless_told_to_use_misakis_own_tagger() {
        let text = "Record the session.";
        for language in [Language::EnglishUS, Language::EnglishGB] {
            let spacy = ["VB", "DT", "NN", "."];
            assert_eq!(tags(&Phonemizer::new(language), text), spacy);
            assert_eq!(
                tags(&Phonemizer::tagged(language, Tags::Spacy), text),
                spacy
            );
            let perceptron = Phonemizer::tagged(language, Tags::Perceptron);
            assert_eq!(tags(&perceptron, text), ["NNP", "DT", "NN", "."]);
        }
    }

    #[test]
    fn a_spelled_out_a_is_the_letter_whatever_the_tagger() {
        for tags in [Tags::Spacy, Tags::Perceptron] {
            let phonemizer = Phonemizer::tagged(Language::EnglishUS, tags);
            for text in ["Two APIs.", "The IPA's vowels.", "AZERTY's digits."] {
                let got = phonemizer.phonemize(text).unwrap();
                assert!(got.contains("ˈe\u{200d}ɪ"), "{tags:?} {text}: {got}");
                assert!(!got.contains('ɐ'), "{tags:?} {text}: {got}");
            }
        }
    }

    #[test]
    fn accents_that_share_a_language_share_its_phonemiser() {
        let phonemizers = Phonemizers::default();
        let american = phonemizers.get(Accent::American);
        for accent in Accent::ALL {
            let shared = Arc::ptr_eq(&phonemizers.get(accent), &american);
            assert_eq!(shared, accent != Accent::British, "{accent:?}");
        }
    }

    /// `text` as a voice with `accent` says it.
    fn say(phonemizers: &Phonemizers, accent: Accent, text: &str) -> String {
        let phonemes = phonemizers.get(accent).phonemize(text).unwrap();
        phonemes.trim().to_string()
    }

    /// "ad" and "week" run together as one word, as `plain` says them.
    fn ad_week(plain: &Phonemizer) -> String {
        let say = |word| plain.phonemize(word).unwrap().trim().to_string();
        format!("{}{}", say("ad"), say("week").replace('ˈ', "ˌ"))
    }

    #[test]
    fn a_changed_vocabulary_changes_speech_without_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(crate::vocabulary::FILE);
        let phonemizers = Phonemizers::saying(Vocabulary::open(Some(file.clone())));
        let (american, british) = (Accent::American, Accent::British);
        let us = Phonemizer::new(Language::EnglishUS);
        let guess = us.phonemize("Adweek").unwrap().trim().to_string();

        assert_eq!(say(&phonemizers, american, "Adweek"), guess, "no file");

        std::fs::write(&file, "Adweek: ad week\n").unwrap();
        assert_ne!(ad_week(&us), guess);
        assert_eq!(say(&phonemizers, american, "Adweek"), ad_week(&us));
        let gb = Phonemizer::new(Language::EnglishGB);
        assert_eq!(say(&phonemizers, british, "Adweek"), ad_week(&gb));

        // New phonemes, and a term that says nothing of how it sounds.
        std::fs::write(&file, "Codex\nAdweek: /ˈædwɪk/\n").unwrap();
        assert_eq!(say(&phonemizers, american, "Adweek"), "ˈædwɪk");
        assert_eq!(say(&phonemizers, british, "Adweek"), "ˈædwɪk");

        std::fs::remove_file(&file).unwrap();
        assert_eq!(say(&phonemizers, american, "Adweek"), guess, "file gone");
    }

    /// misaki-rs panics on "böing", slicing inside its "ö". Until it reads
    /// the word the term is skipped, and then it is said as respelled:
    /// either way the phonemiser is built, and says the term after it.
    #[test]
    fn a_respelling_misaki_panics_on_does_not_stop_the_rest_being_said() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(crate::vocabulary::FILE);
        std::fs::write(&file, "Boeing: böing\nAdweek: ad week\n").unwrap();
        let phonemizers = Phonemizers::saying(Vocabulary::open(Some(file)));
        for (accent, language) in [
            (Accent::American, Language::EnglishUS),
            (Accent::British, Language::EnglishGB),
        ] {
            let adweek = ad_week(&Phonemizer::new(language));
            assert_eq!(say(&phonemizers, accent, "Adweek"), adweek, "{accent:?}");
        }
    }

    /// What `tracing` printed while `f` ran.
    fn logged(f: impl FnOnce()) -> String {
        struct Sink(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Sink {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let out = Arc::new(Mutex::new(Vec::new()));
        let writer = out.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || Sink(writer.clone()))
            .with_ansi(false)
            .finish();
        tracing::subscriber::with_default(subscriber, f);
        String::from_utf8(out.lock().unwrap().clone()).unwrap()
    }

    #[test]
    fn a_term_whose_respelling_panics_is_reported_ignored_and_skipped() {
        let text = "Boeing: boing\nAdweek: ad week\nmise: mmm\nnginx: /ɛnʤˈɪnks/";
        let said = crate::vocabulary::pronunciations(text);
        let mut got = Vec::new();
        let log = logged(|| {
            got = words(&said, |respelling| match respelling {
                "boing" => panic!("a bug in misaki"),
                "mmm" => None,
                _ => Some(respelling.replace(' ', "")),
            });
        });
        let want = [("Adweek", "adweek"), ("nginx", "ɛnʤˈɪnks")];
        assert_eq!(got, want.map(|(term, ps)| (term.into(), ps.into())));
        for (term, why) in [
            ("Boeing", "the phonemiser failed on its respelling"),
            ("mise", "its respelling cannot be said"),
        ] {
            let reported = format!("vocabulary: the pronunciation of {term} is ignored: {why}");
            assert!(log.contains(&reported), "{term}: {log}");
        }
        assert_eq!(log.lines().count(), 2, "{log}");
    }

    #[test]
    fn a_phonemiser_is_built_again_only_when_the_pronunciations_change() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(crate::vocabulary::FILE);
        std::fs::write(&file, "Adweek: /ˈædwɪk/\n").unwrap();
        let phonemizers = Phonemizers::saying(Vocabulary::open(Some(file.clone())));
        let built = phonemizers.get(Accent::American);
        assert!(Arc::ptr_eq(&phonemizers.get(Accent::French), &built));

        // The file changed, but not how anything is said.
        std::fs::write(&file, "Codex, Kokoro\nAdweek: /ˈædwɪk/\n").unwrap();
        assert!(Arc::ptr_eq(&phonemizers.get(Accent::American), &built));

        // A different length: a file rewritten at the same size within one
        // tick of its clock is taken for unchanged.
        std::fs::write(&file, "Codex, Kokoro\nAdweek: /ˈadwik/\n").unwrap();
        assert!(!Arc::ptr_eq(&phonemizers.get(Accent::American), &built));
    }

    #[test]
    fn the_american_phonemiser_is_handed_out_only_with_words_of_the_users() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(crate::vocabulary::FILE);
        let phonemizers = Phonemizers::saying(Vocabulary::open(Some(file.clone())));
        assert!(Phonemizers::default().american().is_none());
        assert!(phonemizers.american().is_none(), "no file");
        std::fs::write(&file, "Codex\nClaude Code\n").unwrap();
        assert!(phonemizers.american().is_none(), "nothing to say their way");

        std::fs::write(&file, "Codex\nAdweek: /ˈædwɪk/\n").unwrap();
        let american = phonemizers.american().unwrap();
        assert_eq!(american.said("adweek"), Some("ˈædwɪk"));
        assert!(Arc::ptr_eq(&american, &phonemizers.get(Accent::Spanish)));
    }

    /// Every word the two taggers make sound different, over the tagger's
    /// test sentences as Kokoro is given them, with the tags each gave and
    /// how often. A report, not a check: `cargo test --release --lib
    /// words_the_taggers_say_differently -- --ignored --nocapture`.
    #[test]
    #[ignore = "a report"]
    fn words_the_taggers_say_differently() {
        use std::collections::BTreeMap;
        let agent = include_str!("../../tests/tagger/agent.txt")
            .lines()
            .map(|line| {
                let words: Vec<&str> = line
                    .split(' ')
                    .map(|t| t.rsplit_once('/').unwrap().0)
                    .collect();
                words.join(" ")
            });
        let sentences: Vec<String> = include_str!("../../tests/tagger/sentences.txt")
            .lines()
            .map(str::to_string)
            .chain(agent)
            .collect();
        for language in [Language::EnglishUS, Language::EnglishGB] {
            let old = Phonemizer::tagged(language, Tags::Perceptron);
            let new = Phonemizer::tagged(language, Tags::Spacy);
            let mut changes: BTreeMap<(String, String, String), (usize, String, String)> =
                BTreeMap::new();
            for sentence in &sentences {
                let text = super::super::normalize::normalize(&sentence.replace('’', "'"));
                let (_, before) = old.g2p.g2p(&text).unwrap();
                let (_, after) = new.g2p.g2p(&text).unwrap();
                assert_eq!(before.len(), after.len(), "{text}");
                for (b, a) in before.iter().zip(&after) {
                    let (bp, ap) = (b.phonemes.clone(), a.phonemes.clone());
                    if bp != ap {
                        let key = (
                            b.text.clone(),
                            bp.unwrap_or_default(),
                            ap.unwrap_or_default(),
                        );
                        let entry = changes
                            .entry(key)
                            .or_insert((0, String::new(), text.clone()));
                        entry.0 += 1;
                        let tags = format!("{}>{}", b.tag, a.tag);
                        if !entry.1.split(' ').any(|t| t == tags) {
                            entry.1 = format!("{} {tags}", entry.1).trim().to_string();
                        }
                    }
                }
            }
            let total: usize = changes.values().map(|c| c.0).sum();
            println!("\n{language:?}: {total} words in {} ways", changes.len());
            for ((word, before, after), (n, tags, example)) in &changes {
                println!("{word}\t{before} -> {after}\t{n}\t{tags}\t{example}");
            }
        }
    }
}
