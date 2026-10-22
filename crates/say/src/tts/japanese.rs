//! Japanese, which Charsiu can't read: kanji need a dictionary. jpreprocess,
//! OpenJTalk's frontend rewritten in Rust, splits the text into words and
//! reads each with naist-jdic; the katakana it reads is mapped onto the
//! phonemes Kokoro's Japanese voices were trained on, as misaki's copy of
//! cutlet maps them. A Latin-script word the dictionary lacks, such as
//! GitHub, is phonemised as English; one it has, such as GB (ギガバイト),
//! is read as it says, and so are numbers. In the spike Whisper misheard
//! 2.0% of the characters spoken this way, as many as with misaki itself.
//!
//! The dictionary is 76 MB, so rather than being embedded it downloads in
//! the background the first time Japanese is spoken (see
//! `models::dictionary`), and no utterance waits for it. Until it is ready,
//! or when it can't be, kana are read as written, Latin-script words as
//! English, and kanji are left out.

use super::g2p::Phonemizer;
use super::normalize::normalize;
use anyhow::{Result, anyhow, ensure};
use jpreprocess::{DefaultTokenizer, JPreprocess, NJD, SystemDictionaryConfig};
use jpreprocess_core::pos::POS;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// A dictionary that failed to download or load is not tried again for
/// this long, so a failing download does not hold up every utterance.
const RETRY_AFTER: Duration = Duration::from_secs(600);

/// Small kana, which after another make one mora with it.
const SMALL: &str = "ゃゅょぁぃぅぇぉ";

/// Each kana in Kokoro's phonemes, as misaki's cutlet reads it. Katakana
/// are read as the hiragana they match; the four with none are here.
#[rustfmt::skip]
const KANA: [(char, &str); 88] = [
    ('ぁ', "a"), ('あ', "a"), ('ぃ', "i"), ('い', "i"), ('ぅ', "ɯ"), ('う', "ɯ"),
    ('ぇ', "e"), ('え', "e"), ('ぉ', "o"), ('お', "o"), ('か', "ka"), ('が', "ɡa"),
    ('き', "kʲi"), ('ぎ', "ɡʲi"), ('く', "kɯ"), ('ぐ', "ɡɯ"), ('け', "ke"), ('げ', "ɡe"),
    ('こ', "ko"), ('ご', "ɡo"), ('さ', "sa"), ('ざ', "ʣa"), ('し', "ɕi"), ('じ', "ʥi"),
    ('す', "sɨ"), ('ず', "zɨ"), ('せ', "se"), ('ぜ', "ʣe"), ('そ', "so"), ('ぞ', "ʣo"),
    ('た', "ta"), ('だ', "da"), ('ち', "ʨi"), ('ぢ', "ʥi"), ('つ', "ʦɨ"), ('づ', "zɨ"),
    ('て', "te"), ('で', "de"), ('と', "to"), ('ど', "do"), ('な', "na"), ('に', "ɲi"),
    ('ぬ', "nɯ"), ('ね', "ne"), ('の', "no"), ('は', "ha"), ('ば', "ba"), ('ぱ', "pa"),
    ('ひ', "çi"), ('び', "bʲi"), ('ぴ', "pʲi"), ('ふ', "ɸɯ"), ('ぶ', "bɯ"), ('ぷ', "pɯ"),
    ('へ', "he"), ('べ', "be"), ('ぺ', "pe"), ('ほ', "ho"), ('ぼ', "bo"), ('ぽ', "po"),
    ('ま', "ma"), ('み', "mʲi"), ('む', "mɯ"), ('め', "me"), ('も', "mo"), ('ゃ', "ja"),
    ('や', "ja"), ('ゅ', "jɯ"), ('ゆ', "jɯ"), ('ょ', "jo"), ('よ', "jo"), ('ら', "ɾa"),
    ('り', "ɾʲi"), ('る', "ɾɯ"), ('れ', "ɾe"), ('ろ', "ɾo"), ('ゎ', "βa"), ('わ', "βa"),
    ('ゐ', "i"), ('ゑ', "e"), ('を', "o"), ('ゔ', "vɯ"), ('ゕ', "ka"), ('ゖ', "ke"),
    ('ヷ', "va"), ('ヸ', "vʲi"), ('ヹ', "ve"), ('ヺ', "vo"),
];

/// Two kana read as one mora, the second small.
#[rustfmt::skip]
const PAIRS: [(&str, &str); 76] = [
    ("いぇ", "je"), ("うぃ", "βi"), ("うぇ", "βe"), ("うぉ", "βo"), ("きぇ", "kʲe"),
    ("きゃ", "kʲa"), ("きゅ", "kʲɨ"), ("きょ", "kʲo"), ("ぎゃ", "ɡʲa"), ("ぎゅ", "ɡʲɨ"),
    ("ぎょ", "ɡʲo"), ("くぁ", "kᵝa"), ("くぃ", "kᵝi"), ("くぇ", "kᵝe"), ("くぉ", "kᵝo"),
    ("ぐぁ", "ɡᵝa"), ("ぐぃ", "ɡᵝi"), ("ぐぇ", "ɡᵝe"), ("ぐぉ", "ɡᵝo"), ("しぇ", "ɕe"),
    ("しゃ", "ɕa"), ("しゅ", "ɕɨ"), ("しょ", "ɕo"), ("じぇ", "ʥe"), ("じゃ", "ʥa"),
    ("じゅ", "ʥɨ"), ("じょ", "ʥo"), ("ちぇ", "ʨe"), ("ちゃ", "ʨa"), ("ちゅ", "ʨɨ"),
    ("ちょ", "ʨo"), ("ぢゃ", "ʥa"), ("ぢゅ", "ʥɨ"), ("ぢょ", "ʥo"), ("つぁ", "ʦa"),
    ("つぃ", "ʦʲi"), ("つぇ", "ʦe"), ("つぉ", "ʦo"), ("てぃ", "tʲi"), ("てゅ", "tʲɨ"),
    ("でぃ", "dʲi"), ("でゅ", "dʲɨ"), ("とぅ", "tɯ"), ("どぅ", "dɯ"), ("にぇ", "ɲe"),
    ("にゃ", "ɲa"), ("にゅ", "ɲɨ"), ("にょ", "ɲo"), ("ひぇ", "çe"), ("ひゃ", "ça"),
    ("ひゅ", "çɨ"), ("ひょ", "ço"), ("びゃ", "bʲa"), ("びゅ", "bʲɨ"), ("びょ", "bʲo"),
    ("ぴゃ", "pʲa"), ("ぴゅ", "pʲɨ"), ("ぴょ", "pʲo"), ("ふぁ", "ɸa"), ("ふぃ", "ɸʲi"),
    ("ふぇ", "ɸe"), ("ふぉ", "ɸo"), ("ふゅ", "ɸʲɨ"), ("ふょ", "ɸʲo"), ("みゃ", "mʲa"),
    ("みゅ", "mʲɨ"), ("みょ", "mʲo"), ("りゃ", "ɾʲa"), ("りゅ", "ɾʲɨ"), ("りょ", "ɾʲo"),
    ("ゔぁ", "va"), ("ゔぃ", "vʲi"), ("ゔぇ", "ve"), ("ゔぉ", "vo"), ("ゔゅ", "bʲɨ"),
    ("ゔょ", "bʲo"),
];

fn kana(c: char) -> Option<&'static str> {
    KANA.iter().find(|(k, _)| *k == c).map(|(_, ps)| *ps)
}

fn pair(first: char, second: char) -> Option<&'static str> {
    PAIRS
        .iter()
        .find(|(k, _)| k.chars().eq([first, second]))
        .map(|(_, ps)| *ps)
}

/// Katakana as the hiragana it matches; anything else as it is.
fn hiragana(c: char) -> char {
    match c {
        'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
        _ => c,
    }
}

/// A word or a mark, as the dictionary reads it.
#[derive(Debug, Clone, PartialEq)]
enum Piece {
    /// A word, by its pronunciation in katakana.
    Kana(String),
    /// A Latin-script word the dictionary doesn't know, and its letters
    /// as the dictionary spells them, in case English fails.
    Latin { word: String, spelled: String },
    /// Punctuation Kokoro pauses at.
    Pause(char),
    /// An opening quote.
    Open,
    /// A closing quote.
    Close,
}

/// `pron`, a word's pronunciation in katakana as jpreprocess gives it, in
/// Kokoro's phonemes.
fn read(pron: &str) -> String {
    // ’ marks a devoiced mora, which misaki does not.
    let kana: Vec<char> = pron.chars().filter(|&c| c != '’').map(hiragana).collect();
    let mut out = String::new();
    for (i, &c) in kana.iter().enumerate() {
        let before = i.checked_sub(1).map(|j| kana[j]);
        mora(before, c, kana.get(i + 1).copied(), &mut out);
    }
    out
}

/// Appends kana `c` to `out`, given the kana either side of it.
fn mora(before: Option<char>, c: char, after: Option<char>, out: &mut String) {
    // A pair is read at its small kana.
    if let Some(ps) = before.and_then(|b| pair(b, c)) {
        out.push_str(ps);
        return;
    }
    if after.is_some_and(|a| pair(c, a).is_some()) {
        return;
    }
    if let Some(small) = after.filter(|&a| SMALL.contains(a)) {
        // A pair the table lacks: this kana's consonant, the small one's
        // vowel. A small tsu before one is silent.
        if c != 'っ' {
            let mut consonant = kana(c).unwrap_or_default().chars();
            consonant.next_back();
            out.push_str(consonant.as_str());
            out.push_str(kana(small).unwrap_or_default());
        }
        return;
    }
    if SMALL.contains(c) {
        return;
    }
    match c {
        'ー' => out.push('ː'),
        'っ' => out.push('ʔ'),
        'ん' => out.push(nasal(after)),
        _ => out.push_str(kana(c).unwrap_or_default()),
    }
}

/// ん, as the kana after it shapes it: m before a lip consonant, ŋ before
/// k or ɡ, ɲ before a palatal, n before another made with the tongue tip,
/// and ɴ before anything else or nothing.
fn nasal(after: Option<char>) -> char {
    match after.and_then(kana).and_then(|ps| ps.chars().next()) {
        Some('m' | 'p' | 'b') => 'm',
        Some('k' | 'ɡ') => 'ŋ',
        Some('ɲ' | 'ʨ' | 'ʥ') => 'ɲ',
        Some('n' | 't' | 'd' | 'ɾ' | 'z') => 'n',
        _ => 'ɴ',
    }
}

/// The punctuation `surface` is, as Kokoro reads it: a pause or a quote.
/// A space, a bracket or any other symbol is none.
fn punctuation(surface: &str) -> Option<Piece> {
    let pause = match surface.trim().chars().next()? {
        '、' | '，' | ',' => ',',
        '。' | '．' | '.' => '.',
        '？' | '?' => '?',
        '！' | '!' => '!',
        '：' | ':' => ':',
        '；' | ';' => ';',
        '…' => '…',
        '「' | '『' => return Some(Piece::Open),
        '」' | '』' => return Some(Piece::Close),
        _ => return None,
    };
    Some(Piece::Pause(pause))
}

/// A full-width letter, digit or symbol as its ASCII; anything else as it
/// is.
fn ascii(c: char) -> char {
    match c {
        '！'..='～' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        c => c,
    }
}

/// `surface` in ASCII, if it is a word in Latin script. jpreprocess writes
/// one in full-width letters.
fn latin(surface: &str) -> Option<String> {
    let ascii: String = surface.chars().map(ascii).collect();
    (ascii.is_ascii() && ascii.chars().any(|c| c.is_ascii_alphabetic())).then_some(ascii)
}

/// Whether `surface` is written in katakana alone.
fn katakana(surface: &str) -> bool {
    !surface.is_empty() && surface.chars().all(|c| matches!(c, 'ァ'..='ヺ' | 'ー'))
}

/// The words and punctuation of `njd`, as jpreprocess read them. Katakana
/// the dictionary splits, as it does リファクタリング, are one word again:
/// written together, they are a loanword or a compound of them.
fn pieces(njd: &NJD) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut in_katakana = false;
    for node in &njd.nodes {
        let surface = node.get_string();
        let pron = node.get_pron();
        let this = katakana(surface);
        let joins = std::mem::replace(&mut in_katakana, this) && this;
        if pron.mora_size() == 0 {
            pieces.extend(punctuation(surface));
            continue;
        }
        let kana = pron.to_string();
        if joins && let Some(Piece::Kana(word)) = pieces.last_mut() {
            word.push_str(&kana);
            continue;
        }
        // A word the dictionary lacks is spelled out as a filler.
        let known = !matches!(node.get_pos(), POS::Filler);
        pieces.push(match latin(surface) {
            Some(word) if !known => Piece::Latin {
                word,
                spelled: kana,
            },
            _ => Piece::Kana(kana),
        });
    }
    pieces
}

/// `word` as English, its numbers read in English, or spelled out as
/// `spelled` says if that fails.
fn english_word(english: &Phonemizer, word: &str, spelled: &str) -> String {
    match english.phonemize(&normalize(word)) {
        Ok(ps) if !ps.trim().is_empty() => ps.trim().to_string(),
        Ok(_) => read(spelled),
        Err(e) => {
            tracing::warn!(
                "a word ({} chars) is spelled out: {e:#}",
                word.chars().count()
            );
            read(spelled)
        }
    }
}

/// Whether no space goes between `before` and `after`: a word split after
/// its small tsu is joined again, as misaki joins it.
fn joined(before: Option<char>, after: Option<char>) -> bool {
    let pause = |c: Option<char>| c.is_some_and(|c| "!\",.:;?—…”".contains(c));
    (after == Some('ʔ') && !pause(before)) || (before == Some('ʔ') && after != Some('“'))
}

/// `pieces` in Kokoro's phonemes: words one space apart, and punctuation
/// against the word it follows, or precedes for an opening quote.
fn phonemes(pieces: &[Piece], english: &Phonemizer) -> String {
    let mut out = String::new();
    let mut open = false;
    for piece in pieces {
        let (ps, hugs) = match piece {
            Piece::Kana(pron) => (read(pron), false),
            Piece::Latin { word, spelled } => (english_word(english, word, spelled), false),
            Piece::Pause(_) if out.is_empty() => continue,
            Piece::Pause(c) => (c.to_string(), true),
            Piece::Open => ("“".into(), false),
            Piece::Close => ("”".into(), true),
        };
        if ps.is_empty() {
            continue;
        }
        if !out.is_empty() && !hugs && !open && !joined(out.chars().last(), ps.chars().next()) {
            out.push(' ');
        }
        out.push_str(&ps);
        open = *piece == Piece::Open;
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Script {
    Hiragana,
    Katakana,
    Latin,
}

/// The script `c` is written in, full-width letters and digits counting
/// as Latin; None for kanji, punctuation and anything else.
fn script(c: char) -> Option<Script> {
    match c {
        'ぁ'..='ゖ' => Some(Script::Hiragana),
        'ァ'..='ヺ' | 'ー' => Some(Script::Katakana),
        c if ascii(c).is_ascii_alphanumeric() => Some(Script::Latin),
        _ => None,
    }
}

/// `text` as read without the dictionary: each run of hiragana, of
/// katakana or of Latin letters and digits a word, and punctuation as
/// ever. Kanji, which only the dictionary can read, are left out.
fn scan(text: &str) -> Vec<Piece> {
    let chars: Vec<char> = text.chars().collect();
    let mut pieces = Vec::new();
    let mut run = String::new();
    let mut current = None;
    for (i, &c) in chars.iter().enumerate() {
        let next = chars.get(i + 1).map(|&n| ascii(n));
        // A decimal point or an apostrophe inside a Latin word, and a long
        // mark after hiragana, keep the run going.
        let within = match (current, ascii(c)) {
            (Some(Script::Latin), '.' | ',') => {
                run.ends_with(|p: char| p.is_ascii_digit())
                    && next.is_some_and(|n| n.is_ascii_digit())
            }
            (Some(Script::Latin), '\'') => next.is_some_and(|n| n.is_ascii_alphabetic()),
            (Some(Script::Hiragana), 'ー') => true,
            _ => false,
        };
        let this = if within { current } else { script(c) };
        if this != current {
            flush(&mut run, current, &mut pieces);
            current = this;
        }
        match this {
            Some(Script::Latin) => run.push(ascii(c)),
            Some(_) => run.push(c),
            None => pieces.extend(punctuation(&c.to_string())),
        }
    }
    flush(&mut run, current, &mut pieces);
    pieces
}

/// Ends `run`, written in `script`, as a word of `pieces`.
fn flush(run: &mut String, script: Option<Script>, pieces: &mut Vec<Piece>) {
    if run.is_empty() {
        return;
    }
    let word = std::mem::take(run);
    pieces.push(match script {
        Some(Script::Latin) => Piece::Latin {
            word,
            spelled: String::new(),
        },
        _ => Piece::Kana(word),
    });
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Fetch = dyn Fn() -> Result<PathBuf> + Send + Sync;
type Parser = JPreprocess<DefaultTokenizer>;

enum State {
    /// Not asked for yet.
    Idle,
    /// Being fetched and loaded on a thread of its own.
    Loading,
    Ready(Arc<Parser>),
    /// Failed then; tried again after `RETRY_AFTER`.
    Failed(Instant),
}

/// The dictionary, shared with the thread that loads it.
struct Dictionary {
    fetch: Box<Fetch>,
    state: Mutex<State>,
    /// Whether reading without it has been warned of since the last load
    /// began, so a run of utterances read so is warned of once.
    warned: AtomicBool,
}

/// The phonemiser for Japanese. Its dictionary loads on a thread of its
/// own, so no utterance waits for it; until it has, kana are read as
/// written and kanji left out.
pub struct Japanese(Arc<Dictionary>);

impl Default for Japanese {
    /// Fetches the dictionary into the model cache.
    fn default() -> Self {
        Self::new(crate::models::dictionary)
    }
}

impl Japanese {
    /// Reads Japanese with the dictionary in the directory `fetch` gives,
    /// fetched in the background the first time it is needed. `fetch` may
    /// block.
    pub fn new(fetch: impl Fn() -> Result<PathBuf> + Send + Sync + 'static) -> Self {
        Self(Arc::new(Dictionary {
            fetch: Box::new(fetch),
            state: Mutex::new(State::Idle),
            warned: AtomicBool::new(false),
        }))
    }

    /// Starts loading the dictionary in the background, unless it is
    /// loaded, on its way, or failed less than `RETRY_AFTER` ago. Returns
    /// at once.
    pub fn prepare(&self) {
        self.parser();
    }

    /// Whether the dictionary is loaded. Starts loading it as `prepare`
    /// does.
    pub fn ready(&self) -> bool {
        self.parser().is_some()
    }

    /// `text` in Kokoro's phonemes, its Latin-script words phonemised by
    /// `english`. Never waits for the dictionary: without it, kana are
    /// read as written and kanji left out, and text that is all kanji
    /// fails, saying so.
    pub fn phonemize(&self, text: &str, english: &Phonemizer) -> Result<String> {
        let parsed = self.parser().and_then(|parser| {
            let mut njd = parser
                .text_to_njd(text)
                .inspect_err(|e| {
                    tracing::warn!("jpreprocess failed on {} chars: {e}", text.chars().count())
                })
                .ok()?;
            njd.preprocess();
            Some(pieces(&njd))
        });
        if let Some(pieces) = parsed {
            return Ok(phonemes(&pieces, english));
        }
        if !self.0.warned.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                "the Japanese dictionary isn't ready: kana are read as written and kanji left out until it is"
            );
        }
        let phonemes = phonemes(&scan(text), english);
        ensure!(
            !phonemes.is_empty(),
            "nothing in this utterance ({} chars) can be read until the Japanese dictionary is ready",
            text.chars().count()
        );
        Ok(phonemes)
    }

    /// The dictionary's parser once loaded; until then None, and the load
    /// started if it is due.
    fn parser(&self) -> Option<Arc<Parser>> {
        let mut state = lock(&self.0.state);
        match &*state {
            State::Ready(parser) => return Some(parser.clone()),
            State::Loading => return None,
            State::Failed(at) if at.elapsed() < RETRY_AFTER => return None,
            State::Idle | State::Failed(_) => {}
        }
        *state = State::Loading;
        self.0.warned.store(false, Ordering::Relaxed);
        let dictionary = self.0.clone();
        let spawned = std::thread::Builder::new()
            .name("say-dictionary".into())
            .spawn(move || {
                let loaded = catch_unwind(AssertUnwindSafe(|| {
                    (dictionary.fetch)().and_then(|dir| load(&dir))
                }))
                .unwrap_or_else(|_| Err(anyhow!("panicked")));
                *lock(&dictionary.state) = match loaded {
                    Ok(parser) => {
                        tracing::info!("Japanese dictionary loaded");
                        State::Ready(Arc::new(parser))
                    }
                    Err(e) => {
                        tracing::warn!("no Japanese dictionary: {e:#}");
                        State::Failed(Instant::now())
                    }
                };
            });
        if let Err(e) = spawned {
            tracing::warn!("no Japanese dictionary: {e}");
            *state = State::Failed(Instant::now());
        }
        None
    }
}

/// jpreprocess over the dictionary in `dir`.
fn load(dir: &Path) -> Result<JPreprocess<DefaultTokenizer>> {
    let dictionary = SystemDictionaryConfig::File(dir.to_path_buf())
        .load()
        .map_err(|e| anyhow!("load {}: {e}", dir.display()))?;
    Ok(JPreprocess::with_dictionaries(dictionary, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::g2p;
    use crate::tts::kokoro::Vocab;
    use crate::voices::Accent;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    fn english() -> Phonemizer {
        Phonemizer::new(g2p::language(Accent::Japanese))
    }

    fn check(cases: &[(&str, &str)]) {
        for (pron, want) in cases {
            assert_eq!(read(pron), *want, "{pron}");
        }
    }

    #[test]
    fn kana_are_read_as_misaki_reads_them() {
        check(&[
            ("テスト", "tesɨto"),
            ("コノ", "kono"),
            ("ヲ", "o"),
            ("ありがとう", "aɾʲiɡatoɯ"),
            ("ハヒフヘホ", "haçiɸɯheho"),
            ("ザジズゼゾ", "ʣaʥizɨʣeʣo"),
            ("ダヂヅデド", "daʥizɨdedo"),
            ("ワ", "βa"),
        ]);
    }

    #[test]
    fn a_small_kana_makes_one_mora_with_the_kana_before_it() {
        check(&[
            ("キャッシュ", "kʲaʔɕɨ"),
            ("チョット", "ʨoʔto"),
            ("ファイル", "ɸaiɾɯ"),
            ("ジョブ", "ʥobɯ"),
            ("ティー", "tʲiː"),
            ("ウィ", "βi"),
            ("クォ", "kᵝo"),
            ("リュ", "ɾʲɨ"),
            // A pair the table lacks: the consonant, then the small vowel.
            ("スィ", "si"),
            ("ミェ", "mʲe"),
            // On its own a small kana is silent.
            ("ァ", ""),
        ]);
    }

    #[test]
    fn a_small_tsu_is_a_glottal_stop_and_a_long_mark_lengthens() {
        check(&[
            ("カップ", "kaʔpɯ"),
            ("アッ", "aʔ"),
            ("ジッコー", "ʥiʔkoː"),
            ("エラー", "eɾaː"),
            ("サーバー", "saːbaː"),
            // Before a small kana it is silent.
            ("ッャ", ""),
        ]);
    }

    #[test]
    fn n_takes_the_place_of_the_consonant_after_it() {
        check(&[
            ("シンブン", "ɕimbɯɴ"),
            ("カンパイ", "kampai"),
            ("サンマ", "samma"),
            ("リンゴ", "ɾʲiŋɡo"),
            ("テンキ", "teŋkʲi"),
            ("コンニャク", "koɲɲakɯ"),
            ("パンチ", "paɲʨi"),
            ("カンジ", "kaɲʥi"),
            ("アンナイ", "annai"),
            ("カンタン", "kantaɴ"),
            ("コンド", "kondo"),
            ("ゲンリ", "ɡenɾʲi"),
            ("ケンサ", "keɴsa"),
            ("ホンヤ", "hoɴja"),
            ("センエン", "seɴeɴ"),
        ]);
    }

    #[test]
    fn devoicing_marks_go_and_katakana_only_kana_are_read() {
        check(&[
            ("サク’セー", "sakɯseː"),
            ("マシ’タ", "maɕita"),
            ("ヴァ", "va"),
            ("ヴ", "vɯ"),
            ("ヷ", "va"),
            ("カA", "ka"),
        ]);
    }

    #[test]
    fn punctuation_kokoro_pauses_at_is_kept_and_the_rest_dropped() {
        for (surface, want) in [
            ("、", Some(Piece::Pause(','))),
            ("，", Some(Piece::Pause(','))),
            ("。", Some(Piece::Pause('.'))),
            ("．", Some(Piece::Pause('.'))),
            ("？　", Some(Piece::Pause('?'))),
            ("！", Some(Piece::Pause('!'))),
            ("：", Some(Piece::Pause(':'))),
            ("；", Some(Piece::Pause(';'))),
            ("…", Some(Piece::Pause('…'))),
            ("「", Some(Piece::Open)),
            ("『", Some(Piece::Open)),
            ("」", Some(Piece::Close)),
            ("』", Some(Piece::Close)),
            ("　", None),
            ("・", None),
            ("（", None),
            ("）", None),
            ("＃", None),
        ] {
            assert_eq!(punctuation(surface), want, "{surface:?}");
        }
    }

    #[test]
    fn a_latin_word_is_turned_back_into_ascii() {
        for (surface, want) in [
            ("ＧｉｔＨｕｂ", Some("GitHub")),
            ("ｎｐｍ", Some("npm")),
            ("Ｖ２", Some("V2")),
            ("ｄｏｎ＇ｔ", Some("don't")),
            ("main", Some("main")),
            ("２", None),
            ("テスト", None),
            ("ＧＢ用", None),
        ] {
            assert_eq!(latin(surface).as_deref(), want, "{surface}");
        }
    }

    fn njd(lines: &[&str]) -> NJD {
        NJD::from_strings(lines.iter().map(|l| l.to_string()).collect())
    }

    #[test]
    fn a_latin_word_the_dictionary_knows_is_read_as_it_says_and_any_other_is_english() {
        let got = pieces(&njd(&[
            "ＧＢ,名詞,接尾,助数詞,*,*,*,ＧＢ,ギガバイト,ギガバイト,4/5,*,-1",
            "ｖ,記号,アルファベット,*,*,*,*,ｖ,ブイ,ブイ,1/2,*,-1",
            // Unknown, so spelled out letter by letter as a filler.
            "ｍａｉｎ,フィラー,*,*,*,*,*,ｍａｉｎ,エムエーアイエヌ,エムエーアイエヌ,0/8,*,-1",
            // A filler, but not Latin.
            "ええ,フィラー,*,*,*,*,*,ええ,エエ,エエ,1/2,*,-1",
            "、,記号,読点,*,*,*,*,、,、,、,0/0,*,-1",
        ]));
        assert_eq!(
            got,
            [
                Piece::Kana("ギガバイト".into()),
                Piece::Kana("ブイ".into()),
                Piece::Latin {
                    word: "main".into(),
                    spelled: "エムエーアイエヌ".into()
                },
                Piece::Kana("エエ".into()),
                Piece::Pause(','),
            ]
        );
    }

    #[test]
    fn a_loanword_the_dictionary_splits_is_one_word_again() {
        let got = pieces(&njd(&[
            "リ,名詞,固有名詞,一般,*,*,*,リ,リ,リ,0/1,*,-1",
            "ファクタ,名詞,一般,*,*,*,*,ファクタ,ファクタ,ファクタ,1/3,*,-1",
            "リング,名詞,一般,*,*,*,*,リング,リング,リング,1/3,*,-1",
            "を,助詞,格助詞,一般,*,*,*,を,ヲ,ヲ,0/1,*,-1",
            "ユニット,名詞,一般,*,*,*,*,ユニット,ユニット,ユニット,1/4,*,-1",
            "・,記号,一般,*,*,*,*,・,・,・,0/0,*,-1",
            "テスト,名詞,サ変接続,*,*,*,*,テスト,テスト,テスト,1/3,*,-1",
            "ＡＰＩ,名詞,一般,*,*,*,*,ＡＰＩ,エーピーアイ,エーピーアイ,3/6,*,-1",
            "テスト,名詞,サ変接続,*,*,*,*,テスト,テスト,テスト,1/3,*,-1",
        ]));
        assert_eq!(
            got,
            [
                Piece::Kana("リファクタリング".into()),
                Piece::Kana("ヲ".into()),
                Piece::Kana("ユニット".into()),
                Piece::Kana("テスト".into()),
                Piece::Kana("エーピーアイ".into()),
                Piece::Kana("テスト".into()),
            ]
        );
        assert_eq!(read("リファクタリング"), "ɾʲiɸakɯtaɾʲiŋɡɯ");
    }

    #[test]
    fn words_are_a_space_apart_and_punctuation_hugs_the_word_before() {
        let english = english();
        let kana = |k: &str| Piece::Kana(k.into());
        for (pieces, want) in [
            (
                vec![
                    Piece::Pause(','),
                    kana("テスト"),
                    kana("ヲ"),
                    kana("ジッコー"),
                    kana("シ"),
                    kana("タ"),
                    Piece::Pause('.'),
                ],
                "tesɨto o ʥiʔkoː ɕi ta.",
            ),
            (
                vec![
                    kana("ホント"),
                    Piece::Pause('?'),
                    kana("エエ"),
                    Piece::Pause('!'),
                ],
                "honto? ee!",
            ),
            (
                vec![Piece::Open, kana("ハイ"), Piece::Close, kana("ト")],
                "“hai” to",
            ),
            // A word split after its small tsu is joined again.
            (vec![kana("イッ"), kana("タ")], "iʔta"),
            (
                vec![kana("アッ"), Piece::Pause(','), kana("ソー")],
                "aʔ, soː",
            ),
            (vec![kana("ア"), kana("ッタ")], "aʔta"),
            (vec![], ""),
        ] {
            assert_eq!(phonemes(&pieces, &english), want, "{pieces:?}");
        }
    }

    #[test]
    fn a_latin_word_is_phonemised_as_english() {
        let english = english();
        let github = english.phonemize("GitHub").unwrap();
        let pieces = [
            Piece::Latin {
                word: "GitHub".into(),
                spelled: "ジーアイティーエイチユービー".into(),
            },
            Piece::Kana("ノ".into()),
        ];
        assert_eq!(phonemes(&pieces, &english), format!("{} no", github.trim()));
        assert!(!github.trim().is_empty());
    }

    #[test]
    fn a_latin_word_of_the_users_is_said_their_way() {
        let said = crate::vocabulary::pronunciations("GitHub: /ɡˈɪthuːb/");
        let english = Phonemizer::saying(g2p::language(Accent::Japanese), &said);
        let pieces = [
            Piece::Latin {
                word: "GitHub".into(),
                spelled: "ジーアイティーエイチユービー".into(),
            },
            Piece::Kana("ノ".into()),
        ];
        assert_eq!(phonemes(&pieces, &english), "ɡˈɪthuːb no");
    }

    #[test]
    fn without_the_dictionary_kana_are_read_as_written_and_kanji_left_out() {
        let english = english();
        let number = |n: &str| english.phonemize(&normalize(n)).unwrap();
        for (text, want) in [
            ("テストを実行しました。", "tesɨto o ɕimaɕita.".to_string()),
            ("サーバーの応答は、はやい！", "saːbaː no ha, hajai!".into()),
            // The kanji gone, った joins the word before, as a word split
            // after its small tsu would.
            ("「はい」と言った", "“hai” toʔta".into()),
            ("エラーが3件", format!("eɾaː ɡa {}", number("3").trim())),
            ("約１．５倍", number("1.5").trim().to_string()),
        ] {
            assert_eq!(phonemes(&scan(text), &english), want, "{text}");
        }
        let github = english.phonemize("GitHub").unwrap();
        assert_eq!(
            phonemes(&scan("GitHubの"), &english),
            format!("{} no", github.trim())
        );
    }

    /// A fetch that counts its calls and blocks until the sender it comes
    /// with is dropped, then fails.
    fn gated() -> (Japanese, Arc<AtomicUsize>, mpsc::Sender<()>) {
        let (open, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let fetches = Arc::new(AtomicUsize::new(0));
        let japanese = {
            let fetches = fetches.clone();
            Japanese::new(move || {
                fetches.fetch_add(1, Ordering::SeqCst);
                let _ = gate.lock().unwrap().recv();
                anyhow::bail!("offline")
            })
        };
        (japanese, fetches, open)
    }

    #[test]
    fn phonemising_never_waits_for_the_dictionary_and_one_fetch_serves_all() {
        let (japanese, fetches, open) = gated();
        let english = english();
        let vocab = Vocab::embedded().unwrap();
        let started = Instant::now();
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    let text = "設定ファイルを更新して、変更をコミットしました。";
                    let ps = japanese.phonemize(text, &english).unwrap();
                    assert_eq!(ps, "ɸaiɾɯ o ɕite, o komʲiʔto ɕimaɕita.");
                    assert!(!vocab.encode(&ps).is_empty());
                });
            }
        });
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "waited {:?}",
            started.elapsed()
        );
        assert!(!japanese.ready(), "still fetching");
        // The fetch is on a thread of its own, which on a busy machine
        // may not have begun yet.
        let asked = Instant::now();
        while fetches.load(Ordering::SeqCst) == 0 {
            assert!(asked.elapsed() < Duration::from_secs(10), "no fetch began");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(fetches.load(Ordering::SeqCst), 1, "one fetch");
        drop(open);
    }

    #[test]
    fn all_kanji_without_the_dictionary_says_why_nothing_is_spoken() {
        let (japanese, _, _open) = gated();
        let e = japanese.phonemize("実行完了。", &english()).unwrap_err();
        assert_eq!(
            e.to_string(),
            "nothing in this utterance (5 chars) can be read until the Japanese dictionary is ready",
            "never the utterance itself"
        );
    }

    /// Waits for `japanese`'s dictionary to load, failing after `limit`.
    fn wait(japanese: &Japanese, limit: Duration) {
        let started = Instant::now();
        while !japanese.ready() {
            assert!(started.elapsed() < limit, "no dictionary in {limit:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_dictionary_that_fails_is_not_fetched_again_at_once() {
        let fetches = Arc::new(AtomicUsize::new(0));
        let empty = tempfile::tempdir().unwrap();
        let broken = {
            let (dir, fetches) = (empty.path().to_path_buf(), fetches.clone());
            Japanese::new(move || {
                fetches.fetch_add(1, Ordering::SeqCst);
                Ok(dir.clone())
            })
        };
        let english = english();
        let started = Instant::now();
        while !matches!(*lock(&broken.0.state), State::Failed(_)) {
            assert_eq!(broken.phonemize("テスト", &english).unwrap(), "tesɨto");
            assert!(started.elapsed() < Duration::from_secs(5), "never failed");
            std::thread::sleep(Duration::from_millis(10));
        }
        for _ in 0..3 {
            assert_eq!(broken.phonemize("テスト", &english).unwrap(), "tesɨto");
        }
        assert!(!broken.ready());
        assert_eq!(fetches.load(Ordering::SeqCst), 1, "one try");
    }

    #[test]
    #[ignore = "downloads the Japanese dictionary"]
    fn the_dictionary_is_used_as_soon_as_it_lands() {
        let (open, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let japanese = Japanese::new(move || {
            let _ = gate.lock().unwrap().recv();
            crate::models::dictionary()
        });
        let english = english();
        let text = "テストを実行しました。";
        let without = japanese.phonemize(text, &english).unwrap();
        assert_eq!(without, "tesɨto o ɕimaɕita.", "read without it");
        drop(open);
        wait(&japanese, Duration::from_secs(330));
        let with = japanese.phonemize(text, &english).unwrap();
        assert_eq!(with, "tesɨto o ʥiʔkoː ɕi maɕi ta.");
    }

    fn downloaded() -> Japanese {
        let japanese = Japanese::default();
        wait(&japanese, Duration::from_secs(330));
        japanese
    }

    #[test]
    #[ignore = "downloads the Japanese dictionary"]
    fn the_spikes_sentences_are_read_in_kokoros_phonemes() {
        let japanese = downloaded();
        let english = english();
        for (text, want) in [
            (
                "テストを実行したところ、3件のエラーが見つかりました。",
                "tesɨto o ʥiʔkoː ɕi ta tokoɾo, saɴ ɡeɴ no eɾaː ɡa mʲiʦɨkaɾʲi maɕi ta.",
            ),
            (
                "サーバーの応答時間は約200ミリ秒です。",
                "saːbaː no oːtoː ʥikaɴ βa jakɯ ɲi çakɯ mʲiɾʲi bʲoː desɨ.",
            ),
            (
                "メモリ使用量が1.5GBを超えました。",
                "memoɾʲi ɕijoː ɾʲoɯ ɡa iʔteɴ ɡo ɡʲiɡabaito o koe maɕi ta.",
            ),
        ] {
            assert_eq!(japanese.phonemize(text, &english).unwrap(), want, "{text}");
        }
        let main = japanese
            .phonemize("このブランチはmainより進んでいます", &english)
            .unwrap();
        let english_main = english.phonemize("main").unwrap();
        assert!(main.contains(english_main.trim()), "{main}");
        let vocab = Vocab::embedded().unwrap();
        for text in [
            "データベースへの接続を確認してから、もう一度ビルドします。",
            "「はい」と言った？ ええ！ あっ、そう。今日は（本当に）いい天気です；でも・・・",
            "GitHubのPull Requestを作成しました。npm installを実行してから、もう一度お試しください。",
        ] {
            let ps = japanese.phonemize(text, &english).unwrap();
            assert_eq!(
                vocab.encode(&ps).len(),
                ps.chars().filter(|&c| c != '\u{200D}').count(),
                "{text}: {ps} has phonemes Kokoro lacks"
            );
        }
    }
}
