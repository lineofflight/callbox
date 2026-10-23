//! Words misaki's lexicon lacks. An initialism such as MCP, or a word with
//! no Latin letter, is spelled out letter by letter, as misaki does itself;
//! MCPs and MCP's are spelled with a plural ending. Any other word is
//! lowercased, as FluidAudio does, and guessed by PeterReid's
//! graphemes-to-phonemes model (Apache-2.0), a 750k-parameter BART trained
//! on misaki's lexicon, so it speaks misaki's phonemes. Its ONNX graphs are
//! embedded in the binary; `scripts/export-g2p.py` makes them. A word the
//! model can't take or finish is spelled out too, so the fallback never
//! fails.

use anyhow::{Context, Result, anyhow, bail, ensure};
use misaki_rs::fallback::FallbackError;
use misaki_rs::lexicon::PhonemeEntry;
use misaki_rs::{Fallback, G2P, Language};
use ort::session::Session;
use ort::value::Tensor;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError, Weak};

/// The most tokens the decoder may emit before `</s>` for a word of
/// `chars` characters: its own leading `<s>`, then the phonemes. Within
/// the model's `positions`; scripts/export-g2p.py uses the same bound.
fn max_tokens(chars: usize, positions: usize) -> usize {
    (3 * chars + 4).min(positions - 1)
}

/// Two or more letters and no lower case: MCP, JSON.
fn initialism(word: &str) -> bool {
    word.chars().filter(|c| c.is_alphabetic()).count() >= 2 && !word.chars().any(char::is_lowercase)
}

/// The initialism in a plural or possessive: MCP in MCPs, MCP's, MCP’s.
fn initialism_stem(word: &str) -> Option<&str> {
    ["'s", "’s", "s"]
        .iter()
        .find_map(|suffix| word.strip_suffix(suffix))
        .filter(|stem| initialism(stem))
}

/// Two or more lowercase letters and no vowels: pdf, npx, gh, jq.
fn no_vowels(word: &str) -> bool {
    word.len() >= 2
        && word.chars().all(|c| c.is_ascii_lowercase())
        && !word
            .chars()
            .any(|c| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y'))
}

/// The vowel-less word in a plural or possessive: llm in llms, llm's, llm’s.
fn no_vowels_stem(word: &str) -> Option<&str> {
    ["'s", "’s", "s"]
        .iter()
        .find_map(|suffix| word.strip_suffix(suffix))
        .filter(|stem| no_vowels(stem))
}

/// A single lowercase letter followed by a capitalised part: iPhone, xAI.
fn letter_prefix(word: &str) -> Option<(char, &str)> {
    let mut chars = word.chars();
    let first = chars.next()?;
    let second = chars.next()?;
    if first.is_ascii_lowercase() && second.is_ascii_uppercase() {
        Some((first, &word[first.len_utf8()..]))
    } else {
        None
    }
}

/// The shortest part `Unknown::compound` splits a word into.
const COMPOUND_PART: usize = 3;

/// `<name>.vocab.json`: token ids are indexes into `graphemes` and
/// `phonemes`, the first four of which are the special tokens.
#[derive(Deserialize)]
struct VocabFile {
    bos_token_id: i64,
    eos_token_id: i64,
    unk_token_id: i64,
    max_positions: usize,
    graphemes: Vec<String>,
    phonemes: Vec<String>,
}

/// The first four tokens are `<pad> <s> </s> <unk>`, never phonemes.
const SPECIALS: usize = 4;

/// One model: an encoder over the word's characters and a decoder run once
/// per phoneme, each step over the whole output so far.
struct Model {
    encoder: Mutex<Session>,
    decoder: Mutex<Session>,
    graphemes: HashMap<char, i64>,
    phonemes: Vec<String>,
    bos: i64,
    eos: i64,
    unk: i64,
    positions: usize,
}

impl Model {
    fn embedded(language: Language) -> Result<Self> {
        let (encoder, decoder, vocab) = match language {
            Language::EnglishUS => (
                include_bytes!("../../assets/g2p/en_us.encoder.onnx").as_slice(),
                include_bytes!("../../assets/g2p/en_us.decoder.onnx").as_slice(),
                include_str!("../../assets/g2p/en_us.vocab.json"),
            ),
            Language::EnglishGB => (
                include_bytes!("../../assets/g2p/en_gb.encoder.onnx").as_slice(),
                include_bytes!("../../assets/g2p/en_gb.decoder.onnx").as_slice(),
                include_str!("../../assets/g2p/en_gb.vocab.json"),
            ),
        };
        let vocab: VocabFile = serde_json::from_str(vocab).context("g2p vocab")?;
        let graphemes = vocab
            .graphemes
            .iter()
            .enumerate()
            .skip(SPECIALS)
            .filter_map(|(id, g)| {
                let mut chars = g.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Some((c, id as i64)),
                    _ => None,
                }
            })
            .collect();
        Ok(Self {
            encoder: Mutex::new(session(encoder).context("g2p encoder")?),
            decoder: Mutex::new(session(decoder).context("g2p decoder")?),
            graphemes,
            phonemes: vocab.phonemes,
            bos: vocab.bos_token_id,
            eos: vocab.eos_token_id,
            unk: vocab.unk_token_id,
            positions: vocab.max_positions,
        })
    }

    /// `word` lowercased, as FluidAudio feeds the model, then decoded.
    fn guess(&self, word: &str) -> Result<String> {
        let word = word.to_lowercase();
        let chars = word.chars().count();
        self.decode(&word, max_tokens(chars, self.positions))
    }

    /// Greedy decode of `word`: from `<s>`, append each step's likeliest
    /// token until `</s>`, failing if it hasn't come within `limit` tokens.
    fn decode(&self, word: &str, limit: usize) -> Result<String> {
        let mut ids = vec![self.bos];
        ids.extend(
            word.chars()
                .map(|c| self.graphemes.get(&c).copied().unwrap_or(self.unk)),
        );
        ids.push(self.eos);
        let n = ids.len();
        ensure!(n <= self.positions, "{} characters is too long", n - 2);
        ensure!(limit < self.positions, "{limit} tokens is too many");

        let hidden = {
            let mut encoder = lock(&self.encoder);
            let input_ids = Tensor::from_array(([1usize, n], ids))?;
            encoder
                .run(ort::inputs!["input_ids" => input_ids])?
                .remove("encoder_hidden_states")
                .context("no encoder_hidden_states")?
        };
        let mut decoder = lock(&self.decoder);
        let mut out = vec![self.bos];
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
            if next == self.eos {
                let phonemes: String = out
                    .iter()
                    .filter(|&&id| id as usize >= SPECIALS)
                    .filter_map(|&id| self.phonemes.get(id as usize))
                    .map(String::as_str)
                    .collect();
                ensure!(!phonemes.is_empty(), "no phonemes");
                return Ok(phonemes);
            }
            out.push(next);
        }
        bail!("no end within {limit} tokens")
    }
}

fn lock(session: &Mutex<Session>) -> MutexGuard<'_, Session> {
    session.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A CPU session on one thread: the graphs are too small to gain from more.
fn session(model: &[u8]) -> Result<Session> {
    // The builder's error embeds non-Send ONNX Runtime pointers, so it is
    // rendered to a message rather than crossing `?` (see kokoro.rs).
    Session::builder(&super::environment()?)?
        .with_intra_threads(1)
        .map_err(|e| anyhow!("configure threads: {e}"))?
        .commit_from_memory(model)
        .map_err(Into::into)
}

/// `c` said as its name, from the dictionary's entry for the capital
/// letter, not as `g2p` would tag and read it alone: spaCy's tagger takes a
/// lone A for the article. A letter the dictionary lacks is read by `g2p`.
fn letter(g2p: &G2P, c: char) -> String {
    let capital: String = c.to_uppercase().collect();
    if let Some(PhonemeEntry::Simple(name)) = g2p.lexicon.golds.get(&capital) {
        return format!("{name} ");
    }
    g2p.g2p(&c.to_string())
        .map(|(ps, _)| ps)
        .unwrap_or_default()
}

/// misaki's fallback for words its lexicon lacks.
pub struct Unknown {
    /// Spells letters. The G2P this fallback serves, as misaki spells with
    /// itself; weak, since that G2P owns the fallback. A single letter
    /// never reaches a fallback, so spelling can't recurse.
    letters: Weak<G2P>,
    model: Option<Model>,
}

impl Unknown {
    /// A fallback for `language` that spells with `letters`.
    pub fn new(language: Language, letters: Weak<G2P>) -> Self {
        let model = Model::embedded(language)
            .inspect_err(|e| tracing::warn!("g2p model unavailable, spelling words out: {e:#}"))
            .ok();
        Self { letters, model }
    }

    /// `word` letter by letter, as misaki spells it.
    fn spell(&self, word: &str) -> String {
        let Some(g2p) = self.letters.upgrade() else {
            tracing::warn!(
                "cannot spell a word ({} chars): the phonemiser is gone",
                word.chars().count()
            );
            return String::new();
        };
        let letters: Vec<String> = word.chars().map(|c| letter(&g2p, c)).collect();
        letters.join(" ")
    }

    /// `stem` spelled with misaki's plural ending on its last letter: /z/
    /// after most, so MCPs ends pˈiz, but /s/ after F and /ᵻz/ after S.
    fn spell_plural(&self, stem: &str) -> String {
        let spelled = self.spell(stem);
        match self.letters.upgrade() {
            Some(g2p) => g2p.lexicon.append_s(spelled.trim_end()),
            None => spelled,
        }
    }

    /// A word starting with a single lowercase letter followed by a
    /// capitalised part: its letter's name, then the rest as a word or
    /// spelled out if all capitals.
    fn letter_prefix(&self, word: &str) -> Option<String> {
        let (first, rest) = letter_prefix(word)?;
        let stem = ["'s", "’s", "s"]
            .iter()
            .find_map(|suffix| rest.strip_suffix(suffix));
        let all_caps = match stem {
            Some(stem) => !stem.is_empty() && stem.chars().all(|c| c.is_ascii_uppercase()),
            None => rest.chars().all(|c| c.is_ascii_uppercase()),
        };
        if all_caps {
            return match stem {
                Some(stem) => {
                    let word_stem = &word[..first.len_utf8() + stem.len()];
                    Some(self.spell_plural(word_stem))
                }
                None => Some(self.spell(word)),
            };
        }
        let g2p = self.letters.upgrade()?;
        let letter = self.spell(&first.to_string());
        let letter = letter.trim();
        let (rest_ps, _) = g2p.g2p(&rest.replace('’', "'")).ok()?;
        let rest_ps = rest_ps.trim();
        if rest_ps.is_empty() {
            return None;
        }
        Some(format!("{letter} {rest_ps}"))
    }
    /// A word the lexicon lacks that is two ordinary words it has, both
    /// in lower case in its gold dictionary and so not names or
    /// abbreviations: lockfile, gitignore. Neither part is shorter than
    /// `COMPOUND_PART` letters and the longer is longer than that, since
    /// short words fit inside names by accident. Said as both, each read as
    /// a noun, the second's primary stress made secondary, as English
    /// stresses a compound's first part. A split where a capital starts the
    /// second half wins (CubeSat: cube + sat), then the most even, and of
    /// two as even, the one with the longer second half, as an English
    /// compound ends in its head: pen + test, not pent + est.
    fn compound(&self, word: &str) -> Option<String> {
        if !word.chars().all(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        let lower = word.to_ascii_lowercase();
        let g2p = self.letters.upgrade()?;
        let known = |part: &str| g2p.lexicon.golds.contains_key(part);
        let n = lower.len();
        let split = (COMPOUND_PART..=n.saturating_sub(COMPOUND_PART))
            .filter(|&i| {
                let (a, b) = lower.split_at(i);
                a.len().max(b.len()) > COMPOUND_PART && known(a) && known(b)
            })
            .max_by_key(|&i| {
                let bytes = word.as_bytes();
                let capital = bytes[i - 1].is_ascii_lowercase() && bytes[i].is_ascii_uppercase();
                (capital, i.min(n - i), std::cmp::Reverse(i))
            })?;
        let (a, b) = lower.split_at(split);
        // Each half read as a noun, as a compound's halves are: "live" in
        // a livestream is "lyve", not the verb a lone "live" is tagged.
        let say = |part: &str| {
            g2p.lexicon
                .lookup(part, "NN", None, None)
                .map(|(ps, _)| ps)
                .or_else(|| g2p.g2p(part).ok().map(|(ps, _)| ps))
                .map(|ps| ps.trim().to_string())
                .filter(|ps| !ps.is_empty() && !ps.contains(' '))
        };
        let first = say(a)?;
        let second = say(b)?.replace('ˈ', "ˌ");
        // Kokoro reads misaki's joined pairs ("a\u{200d}ɪ") as their two
        // halves, and its vocabulary has no joiner, so the result keeps to
        // phonemes Kokoro has, as a guess does.
        Some(format!("{first}{second}").replace('\u{200d}', ""))
    }

    /// A name whose capitals start its parts, PyTorch or LangChain, that
    /// `compound` could not split into two ordinary words. Each part is
    /// said on its own: an ordinary word of `COMPOUND_PART` letters or
    /// more from the dictionary, as a noun, anything else as the model
    /// guesses it, since a short part such as "py" would be spelled out.
    /// The later parts' primary stress is made secondary, as in
    /// `compound`. Every part needs a vowel, so a prefix such as Mc keeps
    /// the name whole.
    fn camel(&self, word: &str) -> Option<String> {
        if !word.chars().all(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        let bytes = word.as_bytes();
        let mut starts = vec![0];
        starts.extend(
            (1..bytes.len())
                .filter(|&i| bytes[i - 1].is_ascii_lowercase() && bytes[i].is_ascii_uppercase()),
        );
        if starts.len() < 2 {
            return None;
        }
        starts.push(word.len());
        let parts: Vec<String> = starts
            .windows(2)
            .map(|w| word[w[0]..w[1]].to_ascii_lowercase())
            .collect();
        if !parts
            .iter()
            .all(|p| p.contains(['a', 'e', 'i', 'o', 'u', 'y']))
        {
            return None;
        }
        let g2p = self.letters.upgrade()?;
        let model = self.model.as_ref()?;
        let say = |part: &str| {
            let known = part.len() >= COMPOUND_PART && g2p.lexicon.golds.contains_key(part);
            known
                .then(|| g2p.lexicon.lookup(part, "NN", None, None))
                .flatten()
                .map(|(ps, _)| ps.trim().to_string())
                .or_else(|| model.guess(part).ok())
                .filter(|ps| !ps.is_empty() && !ps.contains(' '))
        };
        let mut said = String::new();
        for (i, part) in parts.iter().enumerate() {
            let ps = say(part)?;
            said.push_str(&if i == 0 { ps } else { ps.replace('ˈ', "ˌ") });
        }
        // Kokoro has no joiner, as in `compound`.
        Some(said.replace('\u{200d}', ""))
    }

    /// Pronounce a word part using misaki's lexicon or Peter Reid's model.
    fn say_word(&self, word: &str) -> String {
        if let Some(g2p) = self.letters.upgrade()
            && let Ok((phonemes, _)) = g2p.g2p(word)
        {
            let phonemes = phonemes.trim();
            if !phonemes.contains("  ") && !phonemes.is_empty() {
                return phonemes.to_string();
            }
        }
        if let Some(model) = &self.model
            && let Ok(phonemes) = model.guess(word)
        {
            return phonemes;
        }
        self.spell(word)
    }

    /// Split runs of capitals off mixed-case words as initialisms and spell
    /// them out, saying the rest as words.
    fn caps_runs(&self, word: &str) -> Option<String> {
        let parts = split_caps(word)?;
        let phonemes: Vec<String> = parts
            .into_iter()
            .map(|part| {
                let p = if let Some(stem) = initialism_stem(part) {
                    self.spell_plural(stem)
                } else if initialism(part) {
                    self.spell(part)
                } else {
                    self.say_word(part)
                };
                p.trim().to_string()
            })
            .collect();
        Some(phonemes.join(" "))
    }
}

/// Split a mixed-case word containing an initialism (a run of capitals) into
/// its parts. Leaves words like iPhone (single lowercase letter prefix) alone.
fn split_caps(word: &str) -> Option<Vec<&str>> {
    let mut chars = word.chars();
    if let (Some(first), Some(second)) = (chars.next(), chars.next())
        && first.is_lowercase()
        && second.is_uppercase()
    {
        return None;
    }
    if !word.chars().any(char::is_lowercase) || !word.chars().any(char::is_uppercase) {
        return None;
    }
    let indices: Vec<(usize, char)> = word.char_indices().collect();
    let n = indices.len();
    let mut splits = vec![0];
    for i in 1..n {
        let (_, prev) = indices[i - 1];
        let (curr_idx, curr) = indices[i];
        if (prev.is_lowercase() || prev.is_numeric()) && curr.is_uppercase() {
            splits.push(curr_idx);
        } else if prev.is_uppercase()
            && curr.is_uppercase()
            && i + 1 < n
            && indices[i + 1].1.is_lowercase()
        {
            let start = *splits.last().unwrap();
            let upper_count = word[start..curr_idx]
                .chars()
                .filter(|c| c.is_uppercase())
                .count();
            if upper_count >= 2 {
                splits.push(curr_idx);
            }
        }
    }
    splits.push(word.len());
    let parts: Vec<&str> = splits.windows(2).map(|w| &word[w[0]..w[1]]).collect();
    let has_initialism = parts
        .iter()
        .any(|part| initialism(part) || initialism_stem(part).is_some());
    if has_initialism { Some(parts) } else { None }
}

impl Fallback for Unknown {
    /// Never an error: misaki would fail the whole text on one.
    fn phonemize(&self, word: &str) -> Result<String, FallbackError> {
        if let Some(stem) = initialism_stem(word).or_else(|| no_vowels_stem(word)) {
            return Ok(self.spell_plural(stem));
        }
        if initialism(word) || no_vowels(word) || !word.chars().any(|c| c.is_ascii_alphabetic()) {
            return Ok(self.spell(word));
        }
        if let Some(ps) = self.letter_prefix(word) {
            return Ok(ps);
        }
        if let Some(phonemes) = self.caps_runs(word) {
            return Ok(phonemes);
        }
        if let Some(phonemes) = self.compound(word) {
            return Ok(phonemes);
        }
        if let Some(phonemes) = self.camel(word) {
            return Ok(phonemes);
        }
        let Some(model) = &self.model else {
            return Ok(self.spell(word));
        };
        match model.guess(word) {
            Ok(phonemes) => Ok(phonemes),
            Err(e) => {
                tracing::warn!(
                    "g2p model failed on a word ({} chars), spelling it out: {e:#}",
                    word.chars().count()
                );
                Ok(self.spell(word))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::kokoro::Vocab;
    use std::sync::Arc;

    const US: Language = Language::EnglishUS;
    const GB: Language = Language::EnglishGB;

    /// A fallback that spells with a plain G2P, returned beside it to keep
    /// it alive.
    fn unknown(language: Language) -> (Unknown, Arc<G2P>) {
        let letters = Arc::new(G2P::new(language));
        (Unknown::new(language, Arc::downgrade(&letters)), letters)
    }

    /// `word` spelled the way misaki spells a word it doesn't know.
    /// `word` letter by letter, each letter its name in misaki's own
    /// dictionary, under its capital.
    fn spelled(language: Language, word: &str) -> String {
        let g2p = G2P::new(language);
        let letters: Vec<String> = word
            .chars()
            .map(|c| {
                let capital: String = c.to_uppercase().collect();
                match g2p.lexicon.golds.get(&capital) {
                    Some(PhonemeEntry::Simple(name)) => format!("{name} "),
                    _ => g2p.g2p(&c.to_string()).unwrap().0,
                }
            })
            .collect();
        letters.join(" ")
    }

    #[test]
    fn a_spelled_letter_is_its_name_in_either_case() {
        let g2p = G2P::new(US);
        assert_eq!(letter(&g2p, 'a'), letter(&g2p, 'A'), "not the article");
        assert_eq!(letter(&g2p, 'z'), letter(&g2p, 'Z'));
    }

    #[test]
    fn capital_runs_inside_mixed_case_words_are_spelled_out() {
        let (unknown_us, _letters_us) = unknown(US);
        let (unknown_gb, _letters_gb) = unknown(GB);

        for (word, want_us, want_gb) in [
            ("DuckDB", "dˈʌk dˈi  bˈi", "dˈʌk dˈiː  bˈiː"),
            (
                "MySQL",
                // "My" said on its own, as misaki says it alone: stressed.
                "mˈa\u{200d}ɪ ˈɛs  kjˈu  ˈɛl",
                "mˈa\u{200d}ɪ ˈɛs  kjˈuː  ˈɛl",
            ),
            ("GraphQL", "ɡɹˈæf kjˈu  ˈɛl", "ɡɹˈɑːf kjˈuː  ˈɛl"),
            (
                "NextJS",
                "nˈɛkst d\u{200d}ʒˈe\u{200d}ɪ  ˈɛs",
                "nˈɛkst d\u{200d}ʒˈe\u{200d}ɪ  ˈɛs",
            ),
            (
                "OpenSSL",
                "ˈo\u{200d}ʊpᵊn ˈɛs  ˈɛs  ˈɛl",
                "ˈə\u{200d}ʊpᵊn ˈɛs  ˈɛs  ˈɛl",
            ),
            (
                "FastAPI",
                "fˈæst ˈe\u{200d}ɪ  pˈi  ˈa\u{200d}ɪ",
                "fˈɑːst ˈe\u{200d}ɪ  pˈiː  ˈa\u{200d}ɪ",
            ),
            (
                "SwiftUI",
                "swˈɪft jˈu  ˈa\u{200d}ɪ",
                "swˈɪft jˈuː  ˈa\u{200d}ɪ",
            ),
            (
                "NotebookLM",
                "nˈo\u{200d}ʊtbˌʊk ˈɛl  ˈɛm",
                "nˈə\u{200d}ʊtbʊk ˈɛl  ˈɛm",
            ),
            (
                "VSCode",
                "vˈi  ˈɛs kˈo\u{200d}ʊd",
                "vˈiː  ˈɛs kˈə\u{200d}ʊd",
            ),
        ] {
            assert_eq!(unknown_us.phonemize(word).unwrap(), want_us, "{word} US");
            assert_eq!(unknown_gb.phonemize(word).unwrap(), want_gb, "{word} GB");
        }

        // iPhone-like words (single lowercase letter prefix) are left to
        // the letter-prefix rule.
        assert!(split_caps("iPhone").is_none());

        // Words without capital runs are left alone
        assert_eq!(unknown_us.phonemize("Zustand").unwrap(), "zˈʌstˌænd");
    }

    #[test]
    fn a_mixed_case_name_is_guessed_in_kokoros_phonemes() {
        let vocab = Vocab::embedded().unwrap();
        let (unknown, _letters) = unknown(US);
        for word in ["Zustand", "Catppuccin", "Ghostty", "Namecheap", "kubectl"] {
            let ps = unknown.phonemize(word).unwrap();
            assert_ne!(ps, spelled(US, word), "{word} spelled out");
            assert!(!ps.contains(' '), "{word}: {ps}");
            assert_eq!(
                vocab.encode(&ps).len(),
                ps.chars().count(),
                "{word}: {ps} has phonemes Kokoro lacks"
            );
        }
        // As PyTorch's `generate` decodes them in scripts/export-g2p.py.
        assert_eq!(unknown.phonemize("Zustand").unwrap(), "zˈʌstˌænd");
        assert_eq!(unknown.phonemize("Catppuccin").unwrap(), "kˈætpˌʌksɪn");
    }

    /// `part` as a camel-case name's part says it: an ordinary word from
    /// the dictionary as a noun, else as the model guesses it.
    fn part(unknown: &Unknown, letters: &G2P, part: &str) -> String {
        let known = part.len() >= COMPOUND_PART && letters.lexicon.golds.contains_key(part);
        known
            .then(|| letters.lexicon.lookup(part, "NN", None, None))
            .flatten()
            .map(|(ps, _)| ps.trim().to_string())
            .unwrap_or_else(|| unknown.model.as_ref().unwrap().guess(part).unwrap())
    }

    #[test]
    fn a_camel_case_name_is_said_a_part_at_a_time() {
        let vocab = Vocab::embedded().unwrap();
        for language in [US, GB] {
            let (unknown, letters) = unknown(language);
            for (word, first, second) in
                [("PyTorch", "py", "torch"), ("LangChain", "lang", "chain")]
            {
                let want = format!(
                    "{}{}",
                    part(&unknown, &letters, first),
                    part(&unknown, &letters, second).replace('ˈ', "ˌ")
                )
                .replace('\u{200d}', "");
                let ps = unknown.phonemize(word).unwrap();
                assert_eq!(ps, want, "{language:?} {word}");
                assert_eq!(vocab.encode(&ps).len(), ps.chars().count(), "{word}: {ps}");
            }
        }
    }

    #[test]
    fn a_part_without_a_vowel_keeps_the_name_whole() {
        let (unknown, _letters) = unknown(US);
        assert_eq!(
            unknown.phonemize("McKinsey").unwrap(),
            unknown.phonemize("mckinsey").unwrap()
        );
    }

    #[test]
    fn the_model_hears_words_lowercased_as_fluidaudio_feeds_it() {
        let (unknown, _letters) = unknown(US);
        assert_eq!(unknown.phonemize("Heroku").unwrap(), "hˈɛɹOkˌu");
        for word in ["Heroku", "Perikles", "OpenWhisperer"] {
            assert_eq!(
                unknown.phonemize(word).unwrap(),
                unknown.phonemize(&word.to_lowercase()).unwrap(),
                "{word}"
            );
        }
    }

    #[test]
    fn an_initialisms_plural_or_possessive_is_spelled_with_a_z() {
        for language in [US, GB] {
            let (unknown, _letters) = unknown(language);
            for (word, stem) in [
                ("APIs", "API"),
                ("MCPs", "MCP"),
                ("MCP's", "MCP"),
                ("API's", "API"),
                ("MCP’s", "MCP"),
            ] {
                let want = format!("{}z", spelled(language, stem).trim_end());
                assert_eq!(unknown.phonemize(word).unwrap(), want, "{word}");
            }
        }
        let (unknown, _letters) = unknown(US);
        assert!(unknown.phonemize("MCPs").unwrap().ends_with("sˈi  pˈiz"));
        // Not every letter's name ends in a vowel: misaki's plural rule.
        assert!(unknown.phonemize("PDFs").unwrap().ends_with("ˈɛfs"));
        assert!(unknown.phonemize("URLs").unwrap().ends_with("ˈɛlz"));
    }

    #[test]
    fn british_english_is_guessed_by_the_british_model() {
        let (unknown, _letters) = unknown(GB);
        assert_eq!(unknown.phonemize("Zustand").unwrap(), "zˈʌstand");
        assert_eq!(unknown.phonemize("Catppuccin").unwrap(), "katpˈʌksɪn");
    }

    #[test]
    fn initialisms_are_spelled_out() {
        for language in [US, GB] {
            let (unknown, _letters) = unknown(language);
            for word in ["MCP", "API", "JSON", "HTTPS"] {
                assert_eq!(
                    unknown.phonemize(word).unwrap(),
                    spelled(language, word),
                    "{word}"
                );
            }
        }
    }

    #[test]
    fn words_with_no_vowels_are_spelled_out() {
        for language in [US, GB] {
            let (unknown, _letters) = unknown(language);
            for word in ["pdf", "npx", "gh", "jq", "pnpm", "fzf", "dbt"] {
                assert_eq!(
                    unknown.phonemize(word).unwrap(),
                    spelled(language, word),
                    "{word}"
                );
            }
        }
    }

    #[test]
    fn a_vowelless_words_plural_or_possessive_is_spelled_with_a_z() {
        for language in [US, GB] {
            let (unknown, _letters) = unknown(language);
            for (word, stem) in [("llms", "llm"), ("llm's", "llm"), ("llm’s", "llm")] {
                let want = format!("{}z", spelled(language, stem).trim_end());
                assert_eq!(unknown.phonemize(word).unwrap(), want, "{word}");
            }
        }
        let (unknown, _letters) = unknown(US);
        assert!(unknown.phonemize("llms").unwrap().ends_with("ˈɛl  ˈɛmz"));
    }

    #[test]
    fn a_single_lowercase_letter_prefix_says_the_letter_then_the_rest() {
        assert!(letter_prefix("DuckDB").is_none());
        assert!(letter_prefix("MySQL").is_none());
        assert!(letter_prefix("macOS").is_none());
        assert!(letter_prefix("MCP").is_none());
        for language in [US, GB] {
            let (unknown, letters) = unknown(language);
            for word in ["xAI", "gRPC", "eBPF"] {
                assert_eq!(
                    unknown.phonemize(word).unwrap(),
                    spelled(language, word),
                    "{word}"
                );
            }
            for (word, stem) in [("xAI's", "xAI"), ("eSIMs", "eSIM")] {
                let want = format!("{}z", spelled(language, stem).trim_end());
                assert_eq!(unknown.phonemize(word).unwrap(), want, "{word}");
            }
            for (word, first, rest) in [
                ("iPhone", "i", "Phone"),
                ("iCloud", "i", "Cloud"),
                ("iMessage", "i", "Message"),
                ("iPhones", "i", "Phones"),
                ("iPhone's", "i", "Phone's"),
            ] {
                // The letter by its name, as `spelled` reads it.
                let first_ps = spelled(language, first);
                let rest_ps = letters.g2p(rest).unwrap().0;
                let want = format!("{} {}", first_ps.trim(), rest_ps.trim());
                assert_eq!(unknown.phonemize(word).unwrap(), want, "{word}");
            }
        }
    }

    #[test]
    fn a_compound_of_two_known_words_is_said_as_both() {
        for language in [US, GB] {
            let (unknown, _letters) = unknown(language);
            let g2p = G2P::new(language);
            let say = |part: &str| g2p.g2p(part).unwrap().0.trim().replace('\u{200d}', "");
            for (word, a, b) in [
                ("lockfile", "lock", "file"),
                ("gitignore", "git", "ignore"),
                // pen + test and pent + est are as even; the longer second half wins.
                ("pentest", "pen", "test"),
                // A capital marks the boundary: cube + sat, not cub + esat.
                ("CubeSat", "cube", "sat"),
                ("MicroBin", "micro", "bin"),
                ("CarPlay", "car", "play"),
            ] {
                let want = format!("{}{}", say(a), say(b).replace('ˈ', "ˌ"));
                assert_eq!(unknown.phonemize(word).unwrap(), want, "{word}");
            }
            for word in ["toolchain", "Webpack", "monorepo", "lockfiles"] {
                let ps = unknown.phonemize(word).unwrap();
                assert_eq!(
                    ps.matches('ˈ').count(),
                    1,
                    "{word}: one primary stress, {ps}"
                );
            }
        }
    }

    #[test]
    fn a_compounds_halves_are_read_as_nouns() {
        // Alone, "live" is the verb; in a compound it is "lyve". Through
        // say's phonemiser, whose lexicon lists "live" by part of speech.
        for language in [US, GB] {
            let phonemizer = crate::tts::g2p::Phonemizer::new(language);
            for word in ["LiveView", "Livestream"] {
                let ps = phonemizer.phonemize(&format!("Use {word} now.")).unwrap();
                assert!(ps.contains(" lˈIv"), "{word}: {ps}");
            }
        }
    }

    #[test]
    fn a_part_under_three_letters_is_no_compound() {
        let (unknown, _letters) = unknown(US);
        // ok + ta, olla + ma, fig + ma: parts this short fit names by accident.
        for word in ["okta", "ollama", "figma"] {
            assert!(unknown.compound(word).is_none(), "{word}");
        }
        assert!(unknown.compound("catppuccin").is_none(), "no split at all");
    }

    #[test]
    fn a_decode_that_runs_past_its_bound_fails() {
        let model = Model::embedded(US).unwrap();
        // <s> and 9 phonemes.
        assert_eq!(model.decode("Zustand", 10).unwrap(), "zˈʌstˌænd");
        assert!(model.decode("Zustand", 9).is_err(), "10 tokens in 9");
        assert!(model.guess(&"q".repeat(63)).is_err(), "past 64 positions");
    }

    #[test]
    fn never_fails_and_spells_what_the_model_cannot_take() {
        let (unknown, _letters) = unknown(US);
        let long = "zorblax".repeat(30);
        let edge = "q".repeat(62);
        let over = "q".repeat(63);
        for word in [
            long.as_str(),
            &edge,
            &over,
            "Ωmega",
            "Привет",
            "''",
            "__",
            "x7y",
            "🙂🙂",
        ] {
            let ps = unknown.phonemize(word);
            assert!(ps.is_ok(), "{word}: {ps:?}");
        }
        for word in [long.as_str(), &over, "Привет", "''"] {
            assert_eq!(
                unknown.phonemize(word).unwrap(),
                spelled(US, word),
                "{word}"
            );
        }
    }
}
