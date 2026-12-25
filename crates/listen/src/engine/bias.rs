//! The vocabulary heard: a span of words that looks or sounds like a term
//! is scored again on its own audio, as the term, by the transducer's
//! forward algorithm from the same predictor state, and the term replaces
//! the span when its log-probability plus a boost a piece is at least the
//! words'. The audio decides; the boost says how much worse a term may
//! score and still win. The text filter's plain replacement stays for the
//! ways of saying a term the vocabulary lists outright; a way it marks
//! `~`, a word of its own the term is misheard as, is never replaced
//! there, and always scored here.
//!
//! A word of a term's letters in another case is the text filter's to
//! put right, where the vocabulary lists the term. A term an agent said
//! has no such rule: heard in another case, it is scored as the term
//! within `CASE`, as the joint writes a name it has never seen in lower
//! case, which scores near it, and a word of a name's letters in it,
//! which scores far below.
//!
//! Letters are compared with their accents folded away, ü as u and ç as
//! c, so "Gülsu" is close to "gilso" and "gulsa", which is how a
//! recogniser that has never seen the name writes it. The term itself
//! keeps its accents, in what is typed and in the pieces scored; where the
//! recogniser has no piece for one of its letters, as for İ or ğ, the
//! pieces scored spell it plain.
//!
//! After Hex's rescoring in its transcribe.cpp fork, MIT
//! (`src/arch/parakeet/vocabulary.cpp` and `rescore_vocabulary` in
//! `decoder.cpp`, <https://github.com/anomalyco/transcribe.cpp>), which
//! measured it against a bonus on a term's pieces while decoding, which
//! either never fired or fired on ordinary speech. Here a dictation is
//! scored once it has ended, heard whole, before any of it is typed.

use crate::vocabulary::{Rule, Vocabulary, normalise};
use anyhow::Result;
use std::collections::HashMap;
use std::ops::Range;

/// Nats a piece of the term may score below the words heard and still
/// win. Measured on 918 clips of ordinary speech, 11,325 words, with a
/// list of 30 names loaded: nothing wrong is replaced up to 5, and "VS
/// Code" becomes "VS Codex" at 5.5; on the same 30 names said 258 times
/// by macOS voices, 71 come out right with no list, 157 at 4, and 2.5,
/// Hex's default, hears about 30 fewer.
pub const BOOST: f32 = 4.0;
/// Nats a piece may score below the words heard where only their case
/// differs. Said by Pocket, Scaleway, Coolify and Hetzner in lower case
/// score at most 0.2 below as written; "code", "settings", "studio",
/// "display" and "mark" in an agent's case, 3.5 and more.
pub const CASE: f32 = 1.0;
/// The most words a term is heard as.
pub const SPAN: usize = 4;
/// The most terms rescored, and the most pieces one spells.
pub(crate) const TERMS: usize = 64;
const PIECES: usize = 12;
/// The most spans scored at one go.
const CANDIDATES: usize = 16;
/// Frames scored before a span's first piece and after its last, and the
/// most frames a span may cover.
const LEAD: usize = 4;
const TAIL: usize = 6;
const WINDOW: usize = 96;
/// A term with fewer letters sounds like too many words to be matched by
/// sound: only its listed ways of saying it find it, or, for an acronym,
/// capitals a letter off (`ACRONYM`).
const FUZZY: usize = 5;
/// How many capitals an acronym has, as ISBN, MARC or RIS: too short to
/// match by sound, which would find it in "is" and "his", so matched only
/// by capitals of its length, a letter off, as the recogniser writes
/// letters it has heard one by one: "ISPN" or "I S P N" for ISBN.
const ACRONYM: std::ops::RangeInclusive<usize> = 3..=4;

/// The log-probabilities the joint gives at one frame for one predictor
/// state; a token it does not list scores no higher than the lowest it does.
pub trait Probs {
    fn log_prob(&self, token: i32) -> f32;
}

/// A transducer's predictor and joint, as rescoring runs them: the state
/// after each piece, and the joint at a frame kept from the encoder.
pub trait Joint {
    type State: Clone;
    type Probs: Probs;

    fn blank(&self) -> i32;

    /// The predictor state after `token` follows `state`.
    fn advance(&mut self, state: &Self::State, token: i32) -> Result<Self::State>;

    /// The joint at encoder frame `frame` (counted from the dictation's
    /// start) with the predictor at `state`.
    fn probs(&mut self, frame: usize, state: &Self::State) -> Result<Self::Probs>;
}

/// One term, as the recogniser could spell it.
pub struct Term {
    pub text: String,
    pub ids: Vec<i32>,
    /// Its letters, accents folded away, as every span's are.
    letters: String,
    /// Its letters as written, accents and combining marks kept: a word of
    /// these alone is the term in another case, which is the text filter's
    /// to put right.
    exact: String,
    skeleton: String,
    /// The letters of each way the vocabulary says it is heard, and
    /// replaces outright.
    heard: Vec<(String, String)>,
    /// The letters of each word of its own it is misheard as, which only
    /// the audio makes the term.
    sounds: Vec<(String, String)>,
    /// Written in capitals alone, as `ACRONYM` has them.
    acronym: bool,
    /// Whether the text filter types its own words as written: it does a
    /// term the vocabulary lists, never one an agent said.
    cased: bool,
    /// Its plural, as the recogniser could spell it: the term and an s.
    plural: Option<Vec<i32>>,
}

impl Term {
    /// Each way it is heard, replaced outright or not: letters and
    /// skeleton.
    fn ways(&self) -> impl Iterator<Item = &(String, String)> {
        self.heard.iter().chain(&self.sounds)
    }
}

/// The vocabulary's terms the recogniser can spell, with the recogniser's
/// pieces.
pub struct Terms {
    pieces: Vec<String>,
    terms: Vec<Term>,
}

impl Terms {
    /// The terms of `vocabulary` spelled in `pieces`, the recogniser's
    /// table, each with a space before it as a word starts; a term the
    /// pieces cannot spell, or past the limits, is left to the text filter.
    pub fn compile(vocabulary: &Vocabulary, pieces: &[String]) -> Terms {
        let index: HashMap<&str, i32> = pieces
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.is_empty() && !(p.starts_with('<') && p.ends_with('>')))
            .map(|(i, p)| (p.as_str(), i as i32))
            .collect();
        let longest = pieces.iter().map(|p| p.chars().count()).max().unwrap_or(0);
        let mut terms: Vec<Term> = Vec::new();
        // In the order listed, so a project's terms, which go first, are
        // among the `TERMS` rescored.
        for text in vocabulary.terms() {
            if terms.len() == TERMS {
                break;
            }
            let exact = as_written(text);
            let own = folded(&letters(text));
            let spell = |text: &str| encode(&format!(" {text}"), &index, longest);
            let ids = spell(text).or_else(|| spell(&fold_cased(text)));
            let Some(ids) = ids.filter(|ids| !own.is_empty() && ids.len() <= PIECES) else {
                continue;
            };
            let plural = spell(&format!("{text}s"))
                .or_else(|| spell(&format!("{}s", fold_cased(text))))
                .filter(|plural| plural.len() <= PIECES + 1);
            // Each way of hearing it but its own letters, once.
            let ways = |rules: &[Rule]| {
                let mut ways: Vec<(String, String)> = Vec::new();
                for rule in rules.iter().filter(|rule| rule.term == *text) {
                    let said = folded(&letters(&rule.heard.concat()));
                    if !said.is_empty() && said != own && !ways.iter().any(|(l, _)| *l == said) {
                        let skeleton = skeleton(&said);
                        ways.push((said, skeleton));
                    }
                }
                ways
            };
            let heard = ways(vocabulary.rules());
            let mut sounds = ways(vocabulary.sounds());
            sounds.retain(|(l, _)| !heard.iter().any(|(h, _)| h == l));
            terms.push(Term {
                text: text.clone(),
                ids,
                skeleton: skeleton(&own),
                letters: own,
                exact,
                heard,
                sounds,
                acronym: ACRONYM.contains(&text.len()) && capitals(text),
                cased: vocabulary.rules().iter().any(|rule| {
                    rule.term == *text
                        && rule
                            .heard
                            .iter()
                            .eq(&text.split_whitespace().map(normalise).collect::<Vec<_>>())
                }),
                plural,
            });
        }
        Terms {
            pieces: pieces.to_vec(),
            terms,
        }
    }

    pub fn terms(&self) -> &[Term] {
        &self.terms
    }

    /// As `rank`, with whether the letters are written in capitals alone,
    /// `caps`, which is all an acronym is close to.
    fn near(&self, term: &Term, letters: &str, caps: bool) -> Option<f32> {
        self.rank(term, letters)
            .or_else(|| acronym(letters, &term.letters).filter(|_| caps && term.acronym))
    }

    /// As `near`, by the term's own letters alone, never the ways it is
    /// heard: how close a plural's stem is to it, so "girls", a way Gülsu
    /// is heard, is never the plural of Gülsu for "girl".
    fn stem_near(&self, term: &Term, letters: &str, caps: bool) -> Option<f32> {
        if letters == term.letters {
            return Some(0.01);
        }
        fuzzy(letters, &term.letters, &term.skeleton)
            .or_else(|| acronym(letters, &term.letters).filter(|_| caps && term.acronym))
    }

    /// How close `letters` are to the term, lower closer: 0 for a way of
    /// hearing it listed, 0.01 for its own letters, else by the letters and
    /// consonant sounds off, or `None` for not close.
    fn rank(&self, term: &Term, letters: &str) -> Option<f32> {
        if term.ways().any(|(l, _)| l == letters) {
            return Some(0.0);
        }
        if letters == term.letters {
            return Some(0.01);
        }
        let own = fuzzy(letters, &term.letters, &term.skeleton);
        term.ways()
            .filter_map(|(l, s)| fuzzy(letters, l, s))
            .chain(own)
            .min_by(f32::total_cmp)
    }
}

/// How far `letters` are from a target of `target` letters, or `None` for
/// too far: more than a third of the letters off and more than one sound
/// off (none, in a short name, which then matches ordinary words).
fn fuzzy(letters: &str, target: &str, target_skeleton: &str) -> Option<f32> {
    let l = target.chars().count();
    let s = letters.chars().count();
    if l < FUZZY || s * 2 < l || s > l * 2 {
        return None;
    }
    let d_letters = edit_distance(letters, target);
    let d_sounds = edit_distance(&skeleton(letters), target_skeleton);
    let sounds_off = usize::from(target_skeleton.chars().count() >= 5);
    if d_letters > 1.max(l / 3) && d_sounds > sounds_off {
        return None;
    }
    Some(d_letters as f32 / l as f32 + 0.5 * d_sounds as f32)
}

/// How far `letters`, capitals heard, are from an acronym's `target`, or
/// `None` for too far: a letter off, of the same length.
fn acronym(letters: &str, target: &str) -> Option<f32> {
    let l = target.chars().count();
    if letters.chars().count() != l {
        return None;
    }
    let d = edit_distance(letters, target);
    (d <= 1).then_some(d as f32 / l as f32)
}

/// Whether `text` is capitals alone, as an acronym is written.
fn capitals(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_uppercase())
}

/// The letters and digits of `text`, lower case, without the combining
/// marks lower case gives İ or decomposed text carries.
pub fn letters(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// `letters` with the combining marks kept, as the text filter matches
/// words: "Ilyas" is not "İlyas" there, so the audio has to say.
fn as_written(text: &str) -> String {
    text.chars()
        .filter(|&c| c.is_alphanumeric() || combining(c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// An accent written apart from its letter.
fn combining(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}')
}

/// `letters` with each accented Latin letter as the plain one under it,
/// and a ligature as its two: "gülsu" is "gulsu", "straße" "strasse".
/// Letters of other scripts stay as they are.
pub fn folded(letters: &str) -> String {
    let mut out = String::with_capacity(letters.len());
    for c in letters.chars() {
        match fold(c) {
            Some(plain) => out.push_str(plain),
            None => out.push(c),
        }
    }
    out
}

/// `text` with its accented Latin letters plain, case kept: how a term is
/// spelled where the pieces lack one of them.
fn fold_cased(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().filter(|&c| !combining(c)) {
        let lower = c.to_lowercase().next().unwrap_or(c);
        match (c, fold(lower)) {
            ('İ', _) => out.push('I'),
            ('Ĳ', _) => out.push_str("IJ"),
            ('ẞ', _) => out.push_str("SS"),
            (_, Some(plain)) if c.is_uppercase() => {
                let mut plain = plain.chars();
                out.extend(plain.next().map(|first| first.to_ascii_uppercase()));
                out.push_str(plain.as_str());
            }
            (_, Some(plain)) => out.push_str(plain),
            (_, None) => out.push(c),
        }
    }
    out
}

/// The plain letters a lower-case accented Latin letter stands on: those
/// of Latin-1 and Latin Extended-A, Romanian's two with a comma, and the
/// commoner of Extended-B.
fn fold(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'ǎ' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' | 'ǧ' => "g",
        'ĥ' | 'ħ' => "h",
        'ƒ' => "f",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | 'ǐ' => "i",
        'ĳ' => "ij",
        'ĵ' => "j",
        'ķ' | 'ĸ' | 'ǩ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' | 'ŉ' | 'ŋ' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ơ' | 'ǒ' | 'ǫ' => "o",
        'œ' => "oe",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' | 'ſ' => "s",
        'ß' => "ss",
        'ţ' | 'ť' | 'ŧ' | 'ț' => "t",
        'þ' => "th",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ư' | 'ǔ' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        _ => return None,
    })
}

/// A rough skeleton of the consonant sounds of `letters`, for what sounds
/// alike: an initial vowel is `*`, later vowels and h, w and y drop,
/// voiced consonants go voiceless (b and v to p, d to t, g to k, z to s),
/// c and q to k, x to ks, ph to f, and repeats collapse. "abattoir", "a
/// bat war" and "avatar" all give "*ptr". Accents fold away first
/// (`folded`), so "gülsu" and "gulsa" both give "kls".
pub fn skeleton(letters: &str) -> String {
    let letters = folded(letters);
    let mut out = String::new();
    let push = |c: char, out: &mut String| {
        if !out.ends_with(c) {
            out.push(c);
        }
    };
    let chars: Vec<char> = letters.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            'a' | 'e' | 'i' | 'o' | 'u' | 'y' if i == 0 => out.push('*'),
            'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'w' => {}
            'h' => {
                if i == 0 {
                    push('h', &mut out);
                }
            }
            'b' | 'v' => push('p', &mut out),
            'd' => push('t', &mut out),
            'g' | 'c' | 'q' => push('k', &mut out),
            'z' => push('s', &mut out),
            'x' => {
                push('k', &mut out);
                push('s', &mut out);
            }
            'p' if chars.get(i + 1) == Some(&'h') => {
                push('f', &mut out);
                i += 1;
            }
            _ => push(c, &mut out),
        }
        i += 1;
    }
    out
}

pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let substitution = diagonal + usize::from(x != y);
            diagonal = row[j + 1];
            row[j + 1] = substitution.min(row[j] + 1).min(row[j + 1] + 1);
        }
    }
    row[b.len()]
}

/// `text` as pieces, the longest that fits at each point, or `None` where
/// none does.
fn encode(text: &str, index: &HashMap<&str, i32>, longest: usize) -> Option<Vec<i32>> {
    let mut ids = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let ends: Vec<usize> = rest
            .char_indices()
            .map(|(i, _)| i)
            .skip(1)
            .chain(std::iter::once(rest.len()))
            .take(longest)
            .collect();
        let found = ends
            .iter()
            .rev()
            .find_map(|&end| index.get(&rest[..end]).map(|&id| (id, end)))?;
        ids.push(found.0);
        rest = &rest[found.1..];
    }
    Some(ids)
}

/// log P(`ids` | the frames) under the transducer, starting from `start`:
/// every alignment that has emitted all of `ids` by the last frame, then
/// emits `next` there, or blank. Every alignment emits each piece once at
/// some frame and nothing scores above 0, so the sum of each piece's best
/// frame bounds the result: once that bound falls below `floor`, scoring
/// stops and the bound is returned.
pub fn score<J: Joint>(
    joint: &mut J,
    frames: Range<usize>,
    start: &J::State,
    ids: &[i32],
    next: Option<i32>,
    floor: f32,
) -> Result<f32> {
    let w = frames.len();
    let u_max = ids.len();
    if w == 0 {
        return Ok(f32::NEG_INFINITY);
    }
    let blank = joint.blank();
    // lp_blank[u][t] and lp_tok[u][t]: blank, and the next piece, at frame
    // t with u pieces emitted.
    let mut lp_blank = vec![f32::NEG_INFINITY; (u_max + 1) * w];
    let mut lp_tok = vec![f32::NEG_INFINITY; (u_max + 1) * w];
    let mut lp_next = f32::NEG_INFINITY;
    let mut state = start.clone();
    let mut bound = 0.0;
    for u in 0..=u_max {
        for t in 0..w {
            let probs = joint.probs(frames.start + t, &state)?;
            lp_blank[u * w + t] = probs.log_prob(blank);
            if u < u_max {
                lp_tok[u * w + t] = probs.log_prob(ids[u]);
            } else if t == w - 1 {
                lp_next = next.map_or(lp_blank[u * w + t], |n| probs.log_prob(n));
            }
        }
        if u < u_max {
            let best = lp_tok[u * w..(u + 1) * w]
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max);
            bound += best;
            if bound < floor {
                return Ok(bound);
            }
            state = joint.advance(&state, ids[u])?;
        }
    }
    // alpha[t][u]: emitted ids[..u] and standing on frame t.
    let mut alpha = vec![f32::NEG_INFINITY; w * (u_max + 1)];
    for t in 0..w {
        for u in 0..=u_max {
            let mut a = if t == 0 && u == 0 {
                0.0
            } else {
                f32::NEG_INFINITY
            };
            if t > 0 {
                a = log_add(
                    a,
                    alpha[(t - 1) * (u_max + 1) + u] + lp_blank[u * w + t - 1],
                );
            }
            if u > 0 {
                a = log_add(a, alpha[t * (u_max + 1) + u - 1] + lp_tok[(u - 1) * w + t]);
            }
            alpha[t * (u_max + 1) + u] = a;
        }
    }
    Ok(alpha[(w - 1) * (u_max + 1) + u_max] + lp_next)
}

fn log_add(a: f32, b: f32) -> f32 {
    if a == f32::NEG_INFINITY {
        return b;
    }
    if b == f32::NEG_INFINITY {
        return a;
    }
    let hi = a.max(b);
    hi + (a.min(b) - hi).exp().ln_1p()
}

/// A piece the recogniser emitted: at which frame, and the predictor state
/// it was picked with, which rescoring starts from.
pub struct Token<S> {
    pub id: i32,
    pub frame: usize,
    pub state: S,
}

/// A word of the text being heard: its pieces from the one that starts it.
struct Word<S> {
    tokens: Vec<Token<S>>,
    text: String,
    /// Pieces of the word proper, before any punctuation after it.
    core: usize,
    /// Where the punctuation after it starts in `text`.
    core_text: usize,
}

impl<S> Word<S> {
    /// Its letters, accents folded away, as a term's are.
    fn letters(&self) -> String {
        folded(&self.exact())
    }

    /// Its letters as heard, accents kept.
    fn exact(&self) -> String {
        as_written(&self.text[..self.core_text])
    }

    /// The word proper, from its first letter or digit.
    fn core(&self) -> &str {
        self.text[..self.core_text].trim_start_matches(|c: char| !c.is_alphanumeric())
    }

    /// Written in capitals alone, as an acronym is, or as a letter said
    /// alone.
    fn caps(&self) -> bool {
        capitals(self.core())
    }

    /// The word without the s that ends it, after a letter or a digit: a
    /// plural's stem.
    fn stem(&self) -> Option<&str> {
        let stem = self.core().strip_suffix(['s', 'S'])?;
        stem.ends_with(char::is_alphanumeric).then_some(stem)
    }

    /// Whether it can be in a span: a word proper, not an address or path.
    /// The punctuation after it is none of it: a full stop ends a
    /// sentence, and a name with it.
    fn spannable(&self) -> bool {
        self.core > 0 && !self.text[..self.core_text].contains(['.', '/', '@', ':', '\\', '_'])
    }

    fn punctuated(&self) -> bool {
        self.core < self.tokens.len()
    }

    /// Letters alone, once the space before it is dropped.
    fn plain(&self) -> bool {
        self.text[..self.core_text]
            .trim_start()
            .chars()
            .all(char::is_alphanumeric)
    }
}

/// The words heard and not yet given out, and the terms they are scored
/// against.
pub struct Pending<S> {
    terms: Terms,
    boost: f32,
    words: Vec<Word<S>>,
}

impl<S: Clone> Pending<S> {
    pub fn new(terms: Terms, boost: f32) -> Pending<S> {
        Pending {
            terms,
            boost,
            words: Vec::new(),
        }
    }

    pub fn reset(&mut self) {
        self.words.clear();
    }

    pub fn push(&mut self, token: Token<S>) {
        let piece = self
            .terms
            .pieces
            .get(token.id as usize)
            .cloned()
            .unwrap_or_default();
        let starts = piece.starts_with(' ') || self.words.is_empty();
        if starts {
            self.words.push(Word {
                tokens: Vec::new(),
                text: String::new(),
                core: 0,
                core_text: 0,
            });
        }
        let word = self.words.last_mut().expect("a word was just started");
        word.text.push_str(&piece);
        word.tokens.push(token);
        if piece.chars().any(char::is_alphanumeric) {
            word.core = word.tokens.len();
            word.core_text = word.text.len();
        }
    }

    /// Give out the words heard, now they are over and `end` frames were
    /// decoded: each as heard, or the term that won in its place.
    pub fn resolve<J: Joint<State = S>>(&mut self, joint: &mut J, end: usize) -> Result<String> {
        let whole = self.words.len();
        let mut out = String::new();
        let mut a = 0;
        let mut scored = 0;
        while a < whole {
            let mut replaced = None;
            // The words' own score, once a span, whichever terms it is
            // scored against.
            let mut heard: Vec<(usize, f32)> = Vec::new();
            for (len, term, _, plural) in self.candidates(a, whole) {
                if scored == CANDIDATES {
                    break;
                }
                scored += 1;
                match self.rescore(joint, a, len, (term, plural), end, &mut heard) {
                    Ok(Some(text)) => {
                        replaced = Some((len, text));
                        break;
                    }
                    Ok(None) => {}
                    // The words stand as heard: a term missed, never the
                    // dictation.
                    Err(e) => {
                        tracing::warn!("rescoring the vocabulary failed: {e:#}");
                        break;
                    }
                }
            }
            match replaced {
                Some((len, text)) => {
                    out.push_str(&text);
                    a += len;
                }
                None => {
                    out.push_str(&self.words[a].text);
                    a += 1;
                }
            }
        }
        self.words.clear();
        Ok(out)
    }

    /// The spans starting at word `a`, within the first `whole` words, worth
    /// scoring, closest first: their length in words, the term, the rank,
    /// and whether the span is the term's plural.
    fn candidates(&self, a: usize, whole: usize) -> Vec<(usize, usize, f32, bool)> {
        let mut found = Vec::new();
        let span_letters = |range: Range<usize>| -> String {
            self.words[range].iter().map(Word::letters).collect()
        };
        // The letters of the words in `range`, with the last as its stem
        // where `plural`, and whether all are written in capitals.
        let form = |range: Range<usize>, plural: bool| -> Option<(String, bool)> {
            let (last, before) = self.words[range].split_last()?;
            let (letters, caps) = if plural {
                let stem = last.stem()?;
                (folded(&as_written(stem)), capitals(stem))
            } else {
                (last.letters(), last.caps())
            };
            let words: String = before.iter().map(Word::letters).collect();
            Some((words + &letters, caps && before.iter().all(Word::caps)))
        };
        for len in 1..=SPAN.min(whole - a) {
            let span = &self.words[a..a + len];
            if span.iter().any(|w| !w.spannable()) || span[..len - 1].iter().any(Word::punctuated) {
                break;
            }
            let letters = span_letters(a..a + len);
            for (t, term) in self.terms.terms.iter().enumerate() {
                // Said as listed: the text filter's, unless listed as a
                // sound, which only the audio makes the term.
                if term.heard.iter().any(|(l, _)| *l == letters) {
                    continue;
                }
                // A single word of the term's letters alone differs in
                // case only: the text filter's where it lists the term,
                // else the audio's, within `CASE`. A split, a join, a
                // hyphen or an accent is the audio's within the boost.
                if recased(span, term) {
                    if !term.cased && span[0].core() != term.text {
                        found.push((1, t, 0.0, false));
                    }
                    continue;
                }
                // An inflection of the term is the term, already written.
                if let Some(rest) = letters.strip_prefix(term.letters.as_str())
                    && matches!(rest, "s" | "es" | "ed" | "d" | "ing" | "er" | "ers")
                {
                    continue;
                }
                // As heard, and as the plural of what is close to the term.
                for plural in [false, true] {
                    if plural && term.plural.is_none() {
                        continue;
                    }
                    let near = |range: Range<usize>, plural: bool| {
                        let (letters, caps) = form(range, plural)?;
                        if plural {
                            self.terms.stem_near(term, &letters, caps)
                        } else {
                            self.terms.near(term, &letters, caps)
                        }
                    };
                    let Some(rank) = near(a..a + len, plural) else {
                        continue;
                    };
                    // A longer span loses to a shorter one inside it at
                    // least as close, so a term never swallows the word
                    // beside it.
                    if len > 1 {
                        let tail = near(a + 1..a + len, plural);
                        let head = near(a..a + len - 1, false);
                        if tail.is_some_and(|r| r <= rank) || head.is_some_and(|r| r <= rank) {
                            continue;
                        }
                    }
                    found.push((len, t, rank, plural));
                }
            }
        }
        found.sort_by(|x, y| x.2.total_cmp(&y.2));
        found
    }

    /// Score the span of `len` words at `a` against `term`, or its plural,
    /// on its frames; the term's text, with the span's punctuation, and its
    /// s if a plural, where it wins.
    fn rescore<J: Joint<State = S>>(
        &self,
        joint: &mut J,
        a: usize,
        len: usize,
        (term, plural): (usize, bool),
        end: usize,
        scores: &mut Vec<(usize, f32)>,
    ) -> Result<Option<String>> {
        let span = &self.words[a..a + len];
        let last_word = &span[len - 1];
        let first = &span[0].tokens[0];
        let last = &last_word.tokens[last_word.core - 1];
        let heard: Vec<i32> = span
            .iter()
            .enumerate()
            .flat_map(|(i, w)| {
                let core = if i + 1 == len { w.core } else { w.tokens.len() };
                w.tokens[..core].iter().map(|t| t.id)
            })
            .collect();
        // A few frames either side of the span, short of the pieces beside
        // it: where the next piece falls inside the tail, both must end by
        // emitting it there, else by a blank at the window's last frame.
        let before = a
            .checked_sub(1)
            .and_then(|b| self.words[b].tokens.last())
            .map_or(0, |t| t.frame);
        let s = first.frame.saturating_sub(LEAD).max(before);
        let mut e = last.frame + 1 + TAIL;
        let mut next = None;
        let following = last_word
            .tokens
            .get(last_word.core)
            .or_else(|| self.words.get(a + len).and_then(|w| w.tokens.first()));
        if let Some(t) = following
            && t.frame <= e
        {
            e = t.frame;
            next = Some(t.id);
        }
        let e = e.min(end.saturating_sub(1));
        if e < s || e + 1 - s > WINDOW {
            return Ok(None);
        }
        let frames = s..e + 1;
        let term = &self.terms.terms[term];
        let ids = if plural {
            term.plural.as_deref()
        } else {
            Some(&term.ids[..])
        };
        let (Some(ids), Some(ending)) = (ids, plural_ending(last_word, plural)) else {
            return Ok(None);
        };
        // As much as for the term alone: its s is heard as said.
        let boost = if recased(span, term) {
            CASE
        } else {
            self.boost
        };
        let boost = boost * term.ids.len() as f32;
        let heard_lp = match scores.iter().find(|(l, _)| *l == len) {
            Some(&(_, lp)) => lp,
            None => {
                let lp = score(
                    joint,
                    frames.clone(),
                    &first.state,
                    &heard,
                    next,
                    f32::NEG_INFINITY,
                )?;
                scores.push((len, lp));
                lp
            }
        };
        let term_lp = score(joint, frames, &first.state, ids, next, heard_lp - boost)?;
        if term_lp + boost < heard_lp {
            return Ok(None);
        }
        let text = &span[0].text;
        let space = if text.starts_with(' ') { " " } else { "" };
        let leading: String = text
            .trim_start()
            .chars()
            .take_while(|c| !c.is_alphanumeric())
            .collect();
        let trailing = &last_word.text[last_word.core_text..];
        Ok(Some(format!(
            "{space}{leading}{}{ending}{trailing}",
            term.text
        )))
    }
}

/// Whether `span` is one word of `term`'s letters, as written, in
/// another case or the same.
fn recased<S>(span: &[Word<S>], term: &Term) -> bool {
    matches!(span, [word] if word.exact() == term.exact && word.plain())
}

/// The s that makes `word` a plural, as heard, where `plural`; nothing
/// where not, and `None` where it has none.
fn plural_ending<S>(word: &Word<S>, plural: bool) -> Option<&str> {
    if !plural {
        return Some("");
    }
    let stem = word.stem()?;
    Some(&word.core()[stem.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table of pieces: a space starts a word, as the loader writes ▁.
    fn pieces() -> Vec<String> {
        [
            "<unk>", " ", " H", "er", "dr", "d", " her", " hur", "e", "r", " voice", " ink", " V",
            "oice", "I", "nk", " Ghost", "ty", " the", " sc", "ale", " T", "ail", "s", "c", "a",
            "l", " open", " code", "O", "pen", "C", "ode", "'", ",", ".", "t", "h", "i", "n", "g",
            "o", " G", "y", " K", "ok", "oro", " Z", "ed", "p", "-", " ghost", " to", " Gü", "lsu",
            " girls", " gul", "su", " Jürgen", " Zoë", " café", " girl",
        ]
        .iter()
        .map(|p| p.to_string())
        .collect()
    }

    fn id(piece: &str) -> i32 {
        pieces().iter().position(|p| p == piece).unwrap() as i32
    }

    fn terms(vocabulary: &str) -> Terms {
        Terms::compile(&Vocabulary::parse(vocabulary), &pieces())
    }

    #[test]
    fn a_term_is_spelled_by_the_longest_pieces_that_fit() {
        let t = terms("Herdr: herder, hurder\nVoiceInk: voice ink\nGhostty\nC++: see plus plus\n");
        let mut names: Vec<&str> = t.terms().iter().map(|t| t.text.as_str()).collect();
        names.sort_unstable();
        // C++ has no piece for +.
        assert_eq!(names, ["Ghostty", "Herdr", "VoiceInk"]);
        let term = |name: &str| t.terms().iter().find(|t| t.text == name).unwrap();
        assert_eq!(term("Herdr").ids, [id(" H"), id("er"), id("dr")]);
        assert_eq!(term("Herdr").letters, "herdr");
        assert_eq!(term("Herdr").skeleton, "hrtr");
        let mut heard: Vec<&str> = term("Herdr")
            .heard
            .iter()
            .map(|(l, _)| l.as_str())
            .collect();
        heard.sort_unstable();
        assert_eq!(heard, ["herder", "hurder"]);
        assert_eq!(
            term("VoiceInk").ids,
            [id(" V"), id("oice"), id("I"), id("nk")]
        );
        // Said as "voice ink", the same letters as its own: nothing to add.
        assert!(term("VoiceInk").heard.is_empty());
    }

    #[test]
    fn the_skeleton_keeps_the_consonant_sounds() {
        for word in ["abattoir", "abatwar", "avatar"] {
            assert_eq!(skeleton(word), "*ptr", "{word}");
        }
        assert_eq!(skeleton("hyprland"), "hprlnt");
        assert_eq!(skeleton("kokoro"), "kr", "repeats collapse");
        assert_eq!(skeleton("cocoarow"), "kr");
        assert_eq!(skeleton("phoenix"), "fnks");
        assert_eq!(skeleton("tailscale"), "tlskl");
        assert_eq!(skeleton("the"), "t");
    }

    #[test]
    fn letters_drop_case_and_punctuation() {
        assert_eq!(letters("Voice Ink,"), "voiceink");
        assert_eq!(edit_distance("herder", "herdr"), 1);
        assert_eq!(edit_distance("", "abc"), 3);
    }

    #[test]
    fn a_span_is_close_to_a_term_by_letters_or_by_sound() {
        let t = terms("Herdr\nTailscale\nKokoro: cocoa row\nZed\n");
        let term = |name: &str| t.terms().iter().find(|t| t.text == name).unwrap();
        let herdr = term("Herdr");
        assert!(t.rank(herdr, "herder").is_some());
        assert!(t.rank(herdr, "hurder").is_some(), "one sound off");
        assert!(t.rank(herdr, "hello").is_none());
        let tailscale = term("Tailscale");
        assert!(t.rank(tailscale, "tailscale").is_some());
        assert!(t.rank(tailscale, "tailskale").is_some());
        assert!(
            t.rank(tailscale, "thescale").is_some(),
            "within a third of the letters"
        );
        assert!(t.rank(tailscale, "scale").is_none());
        let kokoro = term("Kokoro");
        assert_eq!(t.rank(kokoro, "cocoarow"), Some(0.0), "as listed");
        assert!(
            t.rank(kokoro, "cocoaroe").is_some(),
            "close to the way it is said"
        );
        // Zed is too short to match by sound: "said" would.
        let zed = term("Zed");
        assert!(t.rank(zed, "said").is_none());
        assert!(t.rank(zed, "zedd").is_none());
    }

    #[test]
    fn accents_fold_to_the_letters_under_them() {
        assert_eq!(folded("gülsu"), "gulsu");
        assert_eq!(folded("jürgen"), "jurgen");
        assert_eq!(folded("zoë"), "zoe");
        assert_eq!(folded("café"), "cafe");
        assert_eq!(folded("straße"), "strasse");
        assert_eq!(folded("çağrı"), "cagri");
        assert_eq!(folded("łódź"), "lodz");
        assert_eq!(folded("señor"), "senor");
        assert_eq!(folded("ærøskøbing"), "aeroskobing");
        assert_eq!(folded("herdr2"), "herdr2", "plain letters and numbers stay");
        // So a name sounds as its plain letters do.
        assert_eq!(skeleton("gülsu"), "kls");
        for heard in ["gilso", "gulsa", "gilisuo"] {
            assert_eq!(skeleton(heard), "kls", "{heard}");
        }
        assert_eq!(skeleton("jürgen"), skeleton("jurgen"));
        assert_eq!(skeleton("örnek"), "*rnk", "a vowel still, first");
    }

    /// A capital whose lower case carries a combining mark, and accents
    /// written apart from their letters, leave the letters alone.
    #[test]
    fn combining_marks_are_no_letters() {
        assert_eq!(letters("İlyas"), "ilyas");
        assert_eq!(folded(&letters("İlyas")), "ilyas");
        assert_eq!(skeleton(&letters("İlyas")), "*ls");
        assert_eq!(skeleton(&letters("İlyas")), skeleton("ilyas"));
        assert_eq!(skeleton(&letters("İlyas")), skeleton("elias"));
        assert_eq!(letters("Gu\u{308}lsu"), "gulsu");
    }

    #[test]
    fn rarer_latin_letters_fold_too() {
        assert_eq!(folded(&letters("ĲſẞŊŉĸ")), "ijsssnnk");
        assert_eq!(folded("ƒơưǎǐǒǔǧǩǫ"), "fouaiougko");
    }

    /// A table with no accented piece, nor a ligature.
    fn plain_pieces() -> Vec<String> {
        [
            "<unk>", " I", " O", " S", " G", " Oe", "J", "l", "y", "a", "s", "k", "e", "r", "o",
            "g", "u", "z",
        ]
        .iter()
        .map(|p| p.to_string())
        .collect()
    }

    fn plain_id(piece: &str) -> i32 {
        plain_pieces().iter().position(|p| p == piece).unwrap() as i32
    }

    #[test]
    fn a_term_with_a_letter_the_pieces_lack_is_spelled_plain() {
        for (term, pieces) in [
            ("İlyas", &[" I", "l", "y", "a", "s"][..]),
            ("İlker", &[" I", "l", "k", "e", "r"]),
            ("Oğuz", &[" O", "g", "u", "z"]),
            ("Şule", &[" S", "u", "l", "e"]),
            ("I\u{307}lyas", &[" I", "l", "y", "a", "s"]),
            ("Œrs", &[" Oe", "r", "s"]),
            ("Ĳs", &[" I", "J", "s"]),
        ] {
            let t = Terms::compile(&Vocabulary::parse(term), &plain_pieces());
            let [compiled] = t.terms() else {
                panic!("{term} not compiled");
            };
            assert_eq!(compiled.text, term, "kept as written");
            let want: Vec<i32> = pieces.iter().map(|p| plain_id(p)).collect();
            assert_eq!(compiled.ids, want, "{term}");
        }
    }

    #[test]
    fn plain_spelling_keeps_the_case() {
        assert_eq!(fold_cased("İĲẞŒŞĞÑÇ"), "IIJSSOeSGNC");
        assert_eq!(fold_cased("ıĳßœşğñç"), "iijssoesgnc");
        assert_eq!(fold_cased("Gu\u{308}lsu C++ 2 Ω"), "Gulsu C++ 2 Ω");
    }

    /// Heard with the very pieces it is spelled in, the plain word is still
    /// scored, as the text filter would not make it the term.
    #[test]
    fn a_word_heard_plain_is_typed_as_the_term_is_written() {
        for (term, heard) in [
            ("İlyas", &[" I", "l", "y", "a", "s"][..]),
            ("İlker", &[" I", "l", "k", "e", "r"]),
            ("Gu\u{308}z", &[" G", "u", "z"]),
        ] {
            let mut table = vec![vec![(-1i32, 0.9f32.ln())]; 20];
            for (i, piece) in heard.iter().enumerate() {
                table[i + 2].push((plain_id(piece), 0.9f32.ln()));
            }
            let mut joint = Fake {
                table,
                floor: 1e-6f32.ln(),
            };
            let t = Terms::compile(&Vocabulary::parse(term), &plain_pieces());
            let mut pending = Pending::new(t, BOOST);
            for (i, piece) in heard.iter().enumerate() {
                pending.push(Token {
                    id: plain_id(piece),
                    frame: i + 2,
                    state: vec![],
                });
            }
            let out = pending.resolve(&mut joint, 14).unwrap();
            assert_eq!(out, format!(" {term}"));
        }
    }

    #[test]
    fn a_name_with_accents_is_close_to_what_it_is_heard_as_without() {
        let t = terms("Gülsu\nJürgen\nZoë\ncafé\n");
        let term = |name: &str| t.terms().iter().find(|t| t.text == name).unwrap();
        // Spelled as written, accents and all.
        let gulsu = term("Gülsu");
        assert_eq!(gulsu.ids, [id(" Gü"), id("lsu")]);
        assert_eq!(
            (gulsu.letters.as_str(), gulsu.exact.as_str()),
            ("gulsu", "gülsu")
        );
        for heard in ["gilso", "gulsa", "gilisuo"] {
            assert!(t.rank(gulsu, heard).is_some(), "{heard}");
        }
        assert_eq!(t.rank(gulsu, "gulsu"), Some(0.01), "its own letters");
        assert!(t.rank(term("Jürgen"), "jurgen").is_some());
        assert!(t.rank(term("Jürgen"), "yurgen").is_some());
        assert_eq!(t.rank(term("Zoë"), "zoe"), Some(0.01));
        assert_eq!(t.rank(term("café"), "cafe"), Some(0.01));
        // Ordinary words stay as far off as they were.
        for (name, word) in [
            ("Gülsu", "girls"),
            ("Gülsu", "hello"),
            ("Gülsu", "guess"),
            ("Jürgen", "journey"),
            ("Jürgen", "german"),
            ("Zoë", "so"),
            ("Zoë", "zone"),
            ("café", "calf"),
            ("café", "coffee"),
        ] {
            assert!(t.rank(term(name), word).is_none(), "{word} for {name}");
        }
        // No closer to any word than the name without its accents is.
        let plain = terms("gulsu\n");
        for word in [
            "girls", "gulls", "goals", "class", "gilso", "guess", "pulse",
        ] {
            assert_eq!(
                t.rank(gulsu, word),
                plain.rank(&plain.terms()[0], word),
                "{word}"
            );
        }
    }

    #[test]
    fn a_sound_ranks_as_a_way_listed() {
        let t = terms("Gülsu: ~girls\nVoiceInk: ~voice sync\n");
        let term = |name: &str| t.terms().iter().find(|t| t.text == name).unwrap();
        assert_eq!(t.rank(term("Gülsu"), "girls"), Some(0.0));
        assert!(
            term("Gülsu").heard.is_empty(),
            "nothing of the text filter's"
        );
        assert_eq!(
            t.rank(term("VoiceInk"), "voicesync"),
            Some(0.0),
            "of two words"
        );
    }

    /// Only 64 terms are rescored: the first listed, a project's before the
    /// user's, whatever their length in words.
    #[test]
    fn the_terms_rescored_are_the_first_listed() {
        let words = ["voice", "ink", "code", "open", "the", "ghost", "to", "her"];
        let mut user = String::new();
        for a in words {
            for b in words {
                user.push_str(&format!("{a} {b}\n"));
            }
        }
        user.push_str("Ghostty\n");
        let t = Terms::compile(&Vocabulary::over("Herdr\nC++\n", &user), &pieces());
        assert_eq!(t.terms().len(), TERMS);
        assert_eq!(t.terms()[0].text, "Herdr");
        assert_eq!(t.terms()[1].text, "voice voice", "C++ cannot be spelled");
        assert!(!t.terms().iter().any(|t| t.text == "Ghostty"));
    }

    /// A joint whose probabilities are a table by frame, the predictor's
    /// state the pieces fed so far; a piece the table does not name at a
    /// frame has the floor.
    struct Fake {
        table: Vec<Vec<(i32, f32)>>,
        floor: f32,
    }

    struct FakeProbs(Vec<(i32, f32)>, f32);

    impl Probs for FakeProbs {
        fn log_prob(&self, token: i32) -> f32 {
            self.0
                .iter()
                .find(|(t, _)| *t == token)
                .map_or(self.1, |(_, p)| *p)
        }
    }

    impl Joint for Fake {
        type State = Vec<i32>;
        type Probs = FakeProbs;

        fn blank(&self) -> i32 {
            -1
        }

        fn advance(&mut self, state: &Vec<i32>, token: i32) -> Result<Vec<i32>> {
            let mut next = state.clone();
            next.push(token);
            Ok(next)
        }

        fn probs(&mut self, frame: usize, _: &Vec<i32>) -> Result<FakeProbs> {
            Ok(FakeProbs(self.table[frame].clone(), self.floor))
        }
    }

    #[test]
    fn the_score_sums_every_alignment() {
        // Two frames; piece 1 at either; blank everywhere.
        let lp = |p: f32| p.ln();
        let mut joint = Fake {
            table: vec![
                vec![(1, lp(0.5)), (-1, lp(0.5))],
                vec![(1, lp(0.2)), (-1, lp(0.8))],
            ],
            floor: lp(0.001),
        };
        // Emit at frame 0 then blank at 0 and 1: 0.5 * 0.5 * 0.8; or blank
        // at 0, emit at 1, blank at 1: 0.5 * 0.2 * 0.8.
        let got = score(&mut joint, 0..2, &vec![], &[1], None, f32::NEG_INFINITY).unwrap();
        let want = (0.5 * 0.5 * 0.8 + 0.5 * 0.2 * 0.8f32).ln();
        assert!((got - want).abs() < 1e-5, "{got} vs {want}");
        // With a next piece to end on instead of the last blank.
        let got = score(&mut joint, 0..2, &vec![], &[1], Some(2), f32::NEG_INFINITY).unwrap();
        let want = (0.5 * 0.5 * 0.001 + 0.5 * 0.2 * 0.001f32).ln();
        assert!((got - want).abs() < 1e-5, "{got} vs {want}");
        // Below the floor, the bound comes back instead.
        let got = score(&mut joint, 0..2, &vec![], &[1, 1], None, -1.0).unwrap();
        assert!(got < -1.0 && got > -2.0, "{got}");
    }

    fn token(piece: &str, frame: usize) -> Token<Vec<i32>> {
        Token {
            id: id(piece),
            frame,
            state: vec![],
        }
    }

    /// A table where the heard pieces are likely at their frames, and the
    /// term's pieces `term_p` as likely at the same frames.
    fn fake(heard: &[(&str, usize)], term: &[(&str, usize)], term_p: f32, frames: usize) -> Fake {
        fake_in(id, heard, term, term_p, frames)
    }

    /// As `fake`, with pieces numbered by `id`.
    fn fake_in(
        id: fn(&str) -> i32,
        heard: &[(&str, usize)],
        term: &[(&str, usize)],
        term_p: f32,
        frames: usize,
    ) -> Fake {
        let mut table = vec![vec![(-1i32, 0.9f32.ln())]; frames];
        for (piece, frame) in heard {
            table[*frame].push((id(piece), 0.9f32.ln()));
        }
        for (piece, frame) in term {
            table[*frame].push((id(piece), term_p.ln()));
        }
        Fake {
            table,
            floor: 1e-6f32.ln(),
        }
    }

    /// A joint that fails at every frame, as one whose frames are gone.
    struct Broken;

    impl Joint for Broken {
        type State = Vec<i32>;
        type Probs = FakeProbs;

        fn blank(&self) -> i32 {
            -1
        }

        fn advance(&mut self, state: &Vec<i32>, token: i32) -> Result<Vec<i32>> {
            let mut next = state.clone();
            next.push(token);
            Ok(next)
        }

        fn probs(&mut self, _: usize, _: &Vec<i32>) -> Result<FakeProbs> {
            anyhow::bail!("no frames")
        }
    }

    #[test]
    fn a_rescoring_that_fails_gives_out_the_words_heard() {
        let mut pending = Pending::new(terms("Herdr\n"), BOOST);
        for (piece, frame) in [(" her", 5), ("d", 6), ("er", 7)] {
            pending.push(token(piece, frame));
        }
        pending.push(token(" the", 10));
        let out = pending.resolve(&mut Broken, 14).unwrap();
        assert_eq!(out, " herder the");
    }

    #[test]
    fn a_term_replaces_the_words_when_it_scores_within_the_boost() {
        let heard = [(" her", 5), ("d", 6), ("er", 7)];
        let term = [(" H", 5), ("er", 6), ("dr", 7)];
        for (p, replaced) in [(0.3, true), (0.001, false)] {
            let mut joint = fake(&heard, &term, p, 20);
            let mut pending = Pending::new(terms("Herdr\n"), BOOST);
            for (piece, frame) in heard {
                pending.push(token(piece, frame));
            }
            pending.push(token(" the", 10));
            let out = pending.resolve(&mut joint, 14).unwrap();
            assert_eq!(
                out,
                if replaced {
                    " Herdr the"
                } else {
                    " herder the"
                },
                "{p}"
            );
            assert_eq!(pending.words.len(), 0);
        }
    }

    #[test]
    fn punctuation_around_the_words_stays() {
        let heard = [(" her", 5), ("d", 6), ("er", 7), (",", 8)];
        let term = [(" H", 5), ("er", 6), ("dr", 7)];
        let mut joint = fake(&heard, &term, 0.3, 20);
        let mut pending = Pending::new(terms("Herdr\n"), BOOST);
        for (piece, frame) in heard {
            pending.push(token(piece, frame));
        }
        pending.push(token(" the", 10));
        assert_eq!(pending.resolve(&mut joint, 14).unwrap(), " Herdr, the");
    }

    /// A full stop after a word is punctuation, not the dot of an address:
    /// a name that ends a sentence is scored as any other.
    #[test]
    fn a_term_at_the_end_of_a_sentence_is_scored_too() {
        let heard = [(" her", 5), ("d", 6), ("er", 7), (".", 8)];
        let term = [(" H", 5), ("er", 6), ("dr", 7)];
        let mut joint = fake(&heard, &term, 0.3, 20);
        let mut pending = Pending::new(terms("Herdr\n"), BOOST);
        for (piece, frame) in heard {
            pending.push(token(piece, frame));
        }
        assert_eq!(pending.resolve(&mut joint, 14).unwrap(), " Herdr.");
        // A dot inside a word still makes it an address, left alone.
        for (piece, frame) in [
            (" her", 5),
            ("d", 6),
            ("er", 7),
            (".", 8),
            ("t", 9),
            ("o", 10),
        ] {
            pending.push(token(piece, frame));
        }
        assert_eq!(pending.resolve(&mut joint, 14).unwrap(), " herder.to");
    }

    /// Between other words, a term replaces its own and no more.
    #[test]
    fn a_term_between_other_words_replaces_only_its_own() {
        let heard = [(" her", 5), ("d", 6), ("er", 7)];
        let term = [(" H", 5), ("er", 6), ("dr", 7)];
        for (p, want) in [(0.3, "Herdr"), (0.001, "herder")] {
            let mut joint = fake(&heard, &term, p, 20);
            let mut pending = Pending::new(terms("Herdr\n"), BOOST);
            pending.push(token(" to", 2));
            for (piece, frame) in heard {
                pending.push(token(piece, frame));
            }
            pending.push(token(" the", 10));
            let out = pending.resolve(&mut joint, 21).unwrap();
            assert_eq!(out, format!(" to {want} the"), "{p}");
            assert!(pending.words.is_empty());
        }
    }

    #[test]
    fn a_hyphen_inside_the_term_s_letters_is_a_candidate_but_its_case_is_not() {
        let mut joint = fake(&[], &[], 0.5, 20);
        let mut pending = Pending::new(terms("Ghostty\n"), BOOST);
        pending.push(token(" Ghost", 1));
        pending.push(token("-", 2));
        pending.push(token("ty", 3));
        pending.push(token(" the", 5));
        assert_eq!(pending.candidates(0, 1).len(), 1, "Ghost-ty");
        pending.resolve(&mut joint, 7).unwrap();
        pending.push(token(" ghost", 8));
        pending.push(token("ty", 9));
        pending.push(token(" the", 11));
        assert!(
            pending.candidates(0, 1).is_empty(),
            "ghostty is the text filter's"
        );
    }

    /// "girls", listed as a sound of Gülsu, is scored against it on its
    /// own audio, and stands where it scores better: said for real.
    #[test]
    fn a_sound_is_replaced_only_where_the_term_scores_within_the_boost() {
        let heard = [(" girls", 5)];
        let term = [(" Gü", 5), ("lsu", 6)];
        for (p, want) in [(0.3, " Gülsu the"), (0.001, " girls the")] {
            let mut joint = fake(&heard, &term, p, 20);
            let mut pending = Pending::new(terms("Gülsu: ~girls\n"), BOOST);
            pending.push(token(" girls", 5));
            pending.push(token(" the", 10));
            assert_eq!(pending.candidates(0, 1).len(), 1);
            let out = pending.resolve(&mut joint, 14).unwrap();
            assert_eq!(out, want, "{p}");
        }
        // Listed outright, it is the text filter's to replace.
        let mut pending = Pending::new(terms("Gülsu: girls\n"), BOOST);
        pending.push(token(" girls", 5));
        pending.push(token(" the", 10));
        assert!(pending.candidates(0, 1).is_empty());
        // With no sound listed, "girls" is too far from Gülsu to score.
        let mut pending = Pending::new(terms("Gülsu\n"), BOOST);
        pending.push(token(" girls", 5));
        pending.push(token(" the", 10));
        assert!(pending.candidates(0, 1).is_empty());
    }

    /// Heard without its accents, a name is not its own letters in another
    /// case, which the text filter would put right: the audio decides.
    #[test]
    fn a_name_heard_without_its_accents_is_a_candidate() {
        let heard = [(" gul", 5), ("su", 6)];
        let term = [(" Gü", 5), ("lsu", 6)];
        let mut joint = fake(&heard, &term, 0.3, 20);
        let mut pending = Pending::new(terms("Gülsu\n"), BOOST);
        pending.push(token(" gul", 5));
        pending.push(token("su", 6));
        pending.push(token(" the", 10));
        assert_eq!(pending.candidates(0, 1).len(), 1);
        assert_eq!(pending.resolve(&mut joint, 14).unwrap(), " Gülsu the");
        pending.push(token(" Gü", 15));
        pending.push(token("lsu", 16));
        pending.push(token(" the", 18));
        assert!(pending.candidates(0, 1).is_empty(), "as written already");
    }

    /// Terms an agent said alone, which no rule of the text filter's puts
    /// in case.
    fn said(terms: &[&str]) -> Terms {
        let said: Vec<String> = terms.iter().map(|t| t.to_string()).collect();
        Terms::compile(&Vocabulary::default().and_said(&said), &pieces())
    }

    /// A term an agent said, heard in another case, has no rule of the
    /// text filter's to put it right: the audio says whether it is the
    /// term, within `CASE`, far less than for other letters, as an
    /// ordinary word in a name's case scores far worse.
    #[test]
    fn a_term_said_heard_in_another_case_is_typed_as_spelled_where_the_audio_says() {
        let heard = [(" ghost", 5), ("ty", 6)];
        let term = [(" Ghost", 5)];
        for (p, want) in [(0.5, " Ghostty the"), (0.01, " ghostty the")] {
            let mut joint = fake(&heard, &term, p, 20);
            let mut pending = Pending::new(said(&["Ghostty"]), BOOST);
            for (piece, frame) in heard {
                pending.push(token(piece, frame));
            }
            pending.push(token(" the", 10));
            assert_eq!(pending.candidates(0, 2).len(), 1, "{p}");
            assert_eq!(pending.resolve(&mut joint, 14).unwrap(), want, "{p}");
        }
        // Heard as spelled, there is nothing to score.
        let mut pending = Pending::new(said(&["Ghostty"]), BOOST);
        pending.push(token(" Ghost", 5));
        pending.push(token("ty", 6));
        pending.push(token(" the", 10));
        assert!(pending.candidates(0, 2).is_empty());
    }

    #[test]
    fn a_split_term_is_a_candidate_but_an_inflection_is_not() {
        let mut joint = fake(&[(" Ghost", 1), ("ty", 2), ("s", 3)], &[], 0.5, 20);
        let mut pending = Pending::new(terms("Ghostty\nVoiceInk\n"), BOOST);
        pending.push(token(" Ghost", 1));
        pending.push(token("ty", 2));
        pending.push(token("s", 3));
        pending.push(token(" the", 5));
        assert!(
            pending.candidates(0, 1).is_empty(),
            "Ghosttys is Ghostty inflected"
        );
        pending.resolve(&mut joint, 7).unwrap();
        pending.push(token(" voice", 8));
        pending.push(token(" ink", 9));
        pending.push(token(" the", 11));
        let found = pending.candidates(0, 2);
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1),
            (2, 1),
            "voice ink, as VoiceInk's own letters"
        );
    }

    /// A table for acronyms: their pieces, a letter alone as a word said
    /// letter by letter comes out, a plural's s, and short words.
    fn caps_pieces() -> Vec<String> {
        [
            "<unk>", " IS", "BN", "PN", "s", " I", " S", " B", " P", " N", " is", " in", " as",
            " an", " DN", "B", "P", " RI", "S", " MAR", "C", "K", " his", " Mark", " mark", " the",
            " IX", ",",
        ]
        .iter()
        .map(|p| p.to_string())
        .collect()
    }

    fn caps_id(piece: &str) -> i32 {
        caps_pieces().iter().position(|p| p == piece).unwrap() as i32
    }

    fn caps_terms(vocabulary: &str) -> Terms {
        Terms::compile(&Vocabulary::parse(vocabulary), &caps_pieces())
    }

    /// Pending words heard as `words`, each its pieces, a frame a piece
    /// from frame 5, and a word apart.
    fn caps_heard(terms: Terms, words: &[&[&str]]) -> Pending<Vec<i32>> {
        let mut pending = Pending::new(terms, BOOST);
        let mut frame = 5;
        for word in words {
            for piece in *word {
                pending.push(Token {
                    id: caps_id(piece),
                    frame,
                    state: vec![],
                });
                frame += 1;
            }
            frame += 1;
        }
        pending
    }

    const ACRONYMS: &str = "ISBN\nMARC\nDNB\nRIS\n";

    /// Too short to match by sound, an acronym is close to another of
    /// capitals alone, of its length, a letter off: what the recogniser
    /// writes for letters it has heard one by one, or misheard.
    #[test]
    fn a_short_acronym_is_close_to_capitals_of_its_length_a_letter_off() {
        let t = caps_terms(ACRONYMS);
        let term = |name: &str| t.terms().iter().find(|t| t.text == name).unwrap();
        assert!(t.near(term("ISBN"), "ispn", true).is_some());
        assert!(t.near(term("DNB"), "dnp", true).is_some());
        assert!(t.near(term("MARC"), "mark", true).is_some());
        assert!(
            t.near(term("ISBN"), "ispn", false).is_none(),
            "not capitals"
        );
        assert!(t.near(term("MARC"), "mark", false).is_none(), "the word");
        assert!(t.near(term("RIS"), "his", false).is_none(), "the word");
        assert!(t.near(term("ISBN"), "ixpn", true).is_none(), "two off");
        assert!(t.near(term("ISBN"), "isb", true).is_none(), "shorter");
        assert!(t.near(term("RIS"), "riss", true).is_none(), "longer");
        // A longer name is no acronym, and matches by sound as before.
        let t = caps_terms("MARCS\n");
        assert!(t.near(&t.terms()[0], "marks", false).is_some());
        assert!(t.near(&t.terms()[0], "mar", true).is_none());
    }

    #[test]
    fn capitals_a_letter_off_an_acronym_are_scored_against_it() {
        let pending = caps_heard(caps_terms(ACRONYMS), &[&[" IS", "PN"], &[" the"]]);
        let found = pending.candidates(0, 2);
        assert_eq!(
            found.len(),
            1,
            "{:?}",
            found.iter().map(|f| f.1).collect::<Vec<_>>()
        );
        assert_eq!((found[0].0, found[0].1), (1, 0), "ISPN as ISBN");
        // Said letter by letter.
        let pending = caps_heard(
            caps_terms(ACRONYMS),
            &[&[" I"], &[" S"], &[" P"], &[" N"], &[" the"]],
        );
        let found = pending.candidates(0, 5);
        assert_eq!((found[0].0, found[0].1), (4, 0), "I S P N as ISBN");
        let pending = caps_heard(caps_terms(ACRONYMS), &[&[" DN", "P"], &[" MAR", "K"]]);
        assert_eq!(pending.candidates(0, 2)[0].1, 2, "DNP as DNB");
        assert_eq!(pending.candidates(1, 2)[0].1, 1, "MARK as MARC");
    }

    /// Ordinary short words are never an acronym's, in any case they are
    /// written in but capitals alone.
    #[test]
    fn ordinary_short_words_are_no_acronym_s() {
        for word in [
            &[" is"][..],
            &[" in"],
            &[" as"],
            &[" an"],
            &[" his"],
            &[" Mark"],
            &[" mark"],
            &[" I"],
            &[" IS"],
            &[" IX"],
        ] {
            let pending = caps_heard(caps_terms(ACRONYMS), &[word, &[" the"]]);
            assert!(pending.candidates(0, 2).is_empty(), "{word:?}");
        }
        // Nor a word beside the acronym it is close to.
        let pending = caps_heard(caps_terms(ACRONYMS), &[&[" the"], &[" IS", "PN"]]);
        assert!(pending.candidates(0, 2).is_empty());
    }

    #[test]
    fn an_acronym_replaces_capitals_a_letter_off_where_the_audio_says() {
        let heard = [(" IS", 5), ("PN", 6)];
        let term = [(" IS", 5), ("BN", 6)];
        for (p, want) in [(0.3, " ISBN the"), (1e-5, " ISPN the")] {
            let mut joint = fake_in(caps_id, &heard, &term, p, 20);
            let mut pending = caps_heard(caps_terms(ACRONYMS), &[&[" IS", "PN"], &[" the"]]);
            assert_eq!(pending.resolve(&mut joint, 14).unwrap(), want, "{p}");
        }
    }

    /// A term heard with an s after it is its plural, scored with the s
    /// and typed with it.
    #[test]
    fn a_plural_is_scored_as_the_term_s_plural() {
        let heard = [(" IS", 5), ("PN", 6), ("s", 7)];
        let term = [(" IS", 5), ("BN", 6)];
        for (p, want) in [(0.3, " ISBNs, the"), (1e-5, " ISPNs, the")] {
            let mut joint = fake_in(caps_id, &heard, &term, p, 20);
            let mut pending =
                caps_heard(caps_terms(ACRONYMS), &[&[" IS", "PN", "s", ","], &[" the"]]);
            assert_eq!(pending.resolve(&mut joint, 14).unwrap(), want, "{p}");
        }
        let t = caps_terms(ACRONYMS);
        assert_eq!(
            t.terms()[0].plural.as_deref(),
            Some(&[caps_id(" IS"), caps_id("BN"), caps_id("s")][..])
        );
        // Written already, a plural is the term's.
        let pending = caps_heard(caps_terms(ACRONYMS), &[&[" IS", "BN", "s"], &[" the"]]);
        assert!(pending.candidates(0, 2).is_empty());
    }

    /// Any term's plural, not an acronym's alone: "herders", a sound off
    /// Herdr with an s, is scored as Herdrs.
    #[test]
    fn a_name_s_plural_is_scored_as_its_plural() {
        let mut pending = Pending::new(terms("Herdr\n"), BOOST);
        for (piece, frame) in [(" her", 5), ("d", 6), ("er", 7), ("s", 8)] {
            pending.push(token(piece, frame));
        }
        pending.push(token(" the", 10));
        let found = pending.candidates(0, 2);
        assert_eq!(found.len(), 1);
        assert!(found[0].3, "as its plural");
    }
}
