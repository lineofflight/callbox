//! Part-of-speech tags from spaCy's small English pipeline,
//! en_core_web_sm 3.8.0 (MIT, Explosion), the tagger Python misaki uses.
//! misaki reads a word's sound from its tag where the word has two: "read"
//! now or before, "record" the noun or the verb.
//!
//! spaCy's tagger is a thinc network, rebuilt here from the weights
//! `scripts/export-spacy-tagger.py` exports, and embedded in the binary.
//! Each word is embedded by hashing six of its attributes into as many
//! tables, four convolutional layers mix in the words either side, and a
//! linear layer scores each tag. The attributes and their hashes are
//! computed as spaCy computes them, so the tags are spaCy's:
//! `tests/tagger.rs` holds the port to that.

use regex::Regex;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

const WEIGHTS: &[u8] = include_bytes!("../../assets/tagger/weights.bin");
const MODEL: &str = include_str!("../../assets/tagger/model.json");

/// The attributes spaCy embeds, in its order.
const ATTRS: [&str; 6] = ["NORM", "PREFIX", "SUFFIX", "SHAPE", "SPACY", "IS_SPACE"];

/// Maxout pieces in every layer, and the words either side a layer sees.
const PIECES: usize = 3;
const WINDOW: usize = 1;

/// `assets/tagger/model.json`.
#[derive(Deserialize)]
struct Meta {
    width: usize,
    depth: usize,
    attrs: Vec<Attr>,
    labels: Vec<String>,
    tensors: Vec<(String, Vec<usize>)>,
    symbols: HashMap<String, u64>,
    norms: Vec<(u64, String)>,
    base_norms: HashMap<String, String>,
}

#[derive(Deserialize)]
struct Attr {
    name: String,
    rows: usize,
    seed: u32,
}

/// A hash-embedding table: each id picks four of its rows, summed.
struct Table {
    rows: Vec<f32>,
    len: usize,
    seed: u32,
}

/// Maxout, then layer normalisation.
struct Maxout {
    w: Vec<f32>,
    b: Vec<f32>,
    g: Vec<f32>,
    beta: Vec<f32>,
    inputs: usize,
}

impl Maxout {
    fn forward(&self, x: &[f32], out: &mut [f32]) {
        debug_assert_eq!(x.len(), self.inputs);
        for (o, y) in out.iter_mut().enumerate() {
            let mut best = f32::NEG_INFINITY;
            for p in o * PIECES..(o + 1) * PIECES {
                let v = dot(&self.w[p * self.inputs..(p + 1) * self.inputs], x) + self.b[p];
                if v > best {
                    best = v;
                }
            }
            *y = best;
        }
        // thinc's LayerNorm, with its epsilon.
        let n = out.len() as f64;
        let mean = out.iter().map(|&v| f64::from(v)).sum::<f64>() / n;
        let var = out
            .iter()
            .map(|&v| (f64::from(v) - mean).powi(2))
            .sum::<f64>()
            / n;
        let (mean, scale) = (mean as f32, (var as f32 + 1e-8).powf(-0.5));
        for ((y, g), b) in out.iter_mut().zip(&self.g).zip(&self.beta) {
            *y = (*y - mean) * scale * g + b;
        }
    }
}

/// spaCy's tagger for English.
pub struct Spacy {
    width: usize,
    tables: Vec<Table>,
    embed: Maxout,
    encode: Vec<Maxout>,
    tag_w: Vec<f32>,
    tag_b: Vec<f32>,
    labels: Vec<String>,
    symbols: HashMap<String, u64>,
    norms: HashMap<u64, String>,
    base_norms: HashMap<String, String>,
}

/// The tagger, loaded on first use and shared.
pub fn shared() -> &'static Spacy {
    static SPACY: OnceLock<Spacy> = OnceLock::new();
    SPACY.get_or_init(Spacy::embedded)
}

impl Spacy {
    /// The tagger embedded in the binary.
    pub fn embedded() -> Self {
        let meta: Meta = serde_json::from_str(MODEL).expect("tagger model.json");
        let names: Vec<&str> = meta.attrs.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ATTRS, "tagger attributes");
        let (words, rest) = WEIGHTS.as_chunks::<4>();
        assert!(rest.is_empty(), "tagger weights.bin is not f32s");
        let mut floats = words.iter().map(|&b| f32::from_le_bytes(b));
        let mut tensors: HashMap<String, (Vec<usize>, Vec<f32>)> = HashMap::new();
        for (name, shape) in meta.tensors {
            let data: Vec<f32> = floats.by_ref().take(shape.iter().product()).collect();
            assert_eq!(data.len(), shape.iter().product::<usize>(), "{name}");
            tensors.insert(name, (shape, data));
        }
        assert!(floats.next().is_none(), "tagger weights.bin is too long");
        let mut take = |name: &str| tensors.remove(name).unwrap_or_else(|| panic!("{name}"));
        let width = meta.width;
        let tables = meta
            .attrs
            .iter()
            .map(|attr| {
                let (shape, rows) = take(&format!("embed.{}", attr.name));
                assert_eq!(shape, [attr.rows, width], "{}", attr.name);
                Table {
                    rows,
                    len: attr.rows,
                    seed: attr.seed,
                }
            })
            .collect();
        let mut maxout = |name: &str, inputs: usize| {
            let (shape, w) = take(&format!("{name}.W"));
            assert_eq!(shape, [width, PIECES, inputs], "{name}");
            Maxout {
                w,
                b: take(&format!("{name}.b")).1,
                g: take(&format!("{name}.G")).1,
                beta: take(&format!("{name}.beta")).1,
                inputs,
            }
        };
        let embed = maxout("embed", ATTRS.len() * width);
        let encode = (0..meta.depth)
            .map(|i| maxout(&format!("encode.{i}"), (2 * WINDOW + 1) * width))
            .collect();
        let (shape, tag_w) = take("tag.W");
        assert_eq!(shape, [meta.labels.len(), width], "tag.W");
        Self {
            width,
            tables,
            embed,
            encode,
            tag_w,
            tag_b: take("tag.b").1,
            labels: meta.labels,
            symbols: meta.symbols,
            norms: meta.norms.into_iter().collect(),
            base_norms: meta.base_norms,
        }
    }

    /// Each word's Penn Treebank tag, as spaCy tags them split this way,
    /// each followed by a space.
    pub fn tag(&self, words: &[&str]) -> Vec<&str> {
        if words.is_empty() {
            return Vec::new();
        }
        let w = self.width;
        // thinc puts as many zero rows either side of the sentence as there
        // are layers, and the layers update them like any other row.
        let pad = self.encode.len();
        let rows = words.len() + 2 * pad;
        let mut x = vec![0.0; rows * w];
        let mut embedded = vec![0.0; self.tables.len() * w];
        for (i, word) in words.iter().enumerate() {
            embedded.fill(0.0);
            for ((id, table), out) in self
                .features(word)
                .into_iter()
                .zip(&self.tables)
                .zip(embedded.chunks_exact_mut(w))
            {
                for key in murmur3(id, table.seed) {
                    let row = key as usize % table.len;
                    for (o, v) in out.iter_mut().zip(&table.rows[row * w..(row + 1) * w]) {
                        *o += v;
                    }
                }
            }
            let at = (pad + i) * w;
            self.embed.forward(&embedded, &mut x[at..at + w]);
        }
        let mut next = vec![0.0; rows * w];
        let mut window = vec![0.0; (2 * WINDOW + 1) * w];
        for layer in &self.encode {
            for r in 0..rows {
                window.fill(0.0);
                for (k, part) in window.chunks_exact_mut(w).enumerate() {
                    if let Some(src) = (r + k).checked_sub(WINDOW).filter(|&s| s < rows) {
                        part.copy_from_slice(&x[src * w..(src + 1) * w]);
                    }
                }
                let out = &mut next[r * w..(r + 1) * w];
                layer.forward(&window, out);
                for (o, v) in out.iter_mut().zip(&x[r * w..(r + 1) * w]) {
                    *o += v;
                }
            }
            std::mem::swap(&mut x, &mut next);
        }
        (pad..pad + words.len())
            .map(|r| {
                let v = &x[r * w..(r + 1) * w];
                let mut best = (0, f32::NEG_INFINITY);
                for (label, b) in self.tag_b.iter().enumerate() {
                    let score = dot(&self.tag_w[label * w..(label + 1) * w], v) + b;
                    if score > best.1 {
                        best = (label, score);
                    }
                }
                self.labels[best.0].as_str()
            })
            .collect()
    }

    /// The ids of `word`'s attributes, as spaCy's FeatureExtractor gives
    /// them for a word followed by a space.
    fn features(&self, word: &str) -> [u64; 6] {
        let norm = match self.norms.get(&self.id(word)) {
            Some(norm) => norm.clone(),
            None => match self.base_norms.get(word) {
                Some(norm) => norm.clone(),
                None => word.to_lowercase(),
            },
        };
        let chars: Vec<char> = word.chars().collect();
        let prefix: String = chars.iter().take(1).collect();
        let suffix: String = chars[chars.len().saturating_sub(3)..].iter().collect();
        let space = !word.is_empty() && word.chars().all(char::is_whitespace);
        [
            self.id(&norm),
            self.id(&prefix),
            self.id(&suffix),
            self.id(&shape(&chars)),
            1,
            u64::from(space),
        ]
    }

    /// spaCy's id for `s`: a reserved symbol's number, or the string's
    /// hash.
    fn id(&self, s: &str) -> u64 {
        if s.is_empty() {
            return 0;
        }
        match self.symbols.get(s) {
            Some(&id) => id,
            None => murmur64a(s.as_bytes(), 1),
        }
    }
}

impl misaki_rs::Tagger for &'static Spacy {
    /// Tags misaki's words as spaCy tags the text it splits itself, with
    /// contractions and possessives split off, as it was trained: misaki
    /// keeps "I'll" whole, and after it spaCy takes "read" for the past.
    /// Each word gets its stem's tag.
    fn tag(&self, words: &[&str]) -> Vec<String> {
        let mut pieces = Vec::with_capacity(words.len());
        let mut stems = Vec::with_capacity(words.len());
        for word in words {
            stems.push(pieces.len());
            let (stem, rest) = contraction(word);
            pieces.push(stem);
            pieces.extend(rest);
        }
        let tags = Spacy::tag(self, &pieces);
        let mut tags: Vec<String> = stems.into_iter().map(|i| tags[i].to_string()).collect();
        live_after_a_participle(words, &mut tags);
        tags
    }
}

/// spaCy takes "live" in "committed and live." for a verb, after a
/// participle or adjective and a conjunction. Ending the clause there, it
/// is the adjective, said "lyve"; "studied and live abroad" stays a verb.
fn live_after_a_participle(words: &[&str], tags: &mut [String]) {
    for i in 2..words.len() {
        let ends = words
            .get(i + 1)
            .is_none_or(|next| matches!(*next, "." | "," | "!" | "?" | ";" | ":"));
        if words[i].eq_ignore_ascii_case("live")
            && matches!(tags[i].as_str(), "VB" | "VBP")
            && tags[i - 1] == "CC"
            && matches!(tags[i - 2].as_str(), "JJ" | "VBN" | "VBD")
            && ends
        {
            tags[i] = "JJ".into();
        }
    }
}

/// `word` split where spaCy's tokeniser splits it: a contraction or a
/// possessive from its stem, as in I'll, don't and Claude's.
fn contraction(word: &str) -> (&str, Option<&str>) {
    const ENDINGS: [&str; 14] = [
        "n't", "'ll", "'ve", "'re", "'s", "'m", "'d", "n’t", "’ll", "’ve", "’re", "’s", "’m", "’d",
    ];
    for ending in ENDINGS {
        let Some(at) = word.len().checked_sub(ending.len()) else {
            continue;
        };
        let (stem, rest) = (word.get(..at), word.get(at..));
        if let (Some(stem), Some(rest)) = (stem, rest)
            && rest.eq_ignore_ascii_case(ending)
            && stem.chars().next_back().is_some_and(char::is_alphabetic)
        {
            return (stem, Some(rest));
        }
    }
    (word, None)
}

/// spaCy's word shape: "Xxxx" for "Hello", "dd.d" for "12.5", runs of
/// more than four the same cut to four.
fn shape(chars: &[char]) -> String {
    if chars.len() >= 100 {
        return "LONG".to_string();
    }
    let (mut out, mut last, mut run) = (String::new(), None, 0);
    for &c in chars {
        let s = if alpha(c) {
            if c.is_uppercase() { 'X' } else { 'x' }
        } else if digit(c) {
            'd'
        } else {
            c
        };
        if last == Some(s) {
            run += 1;
        } else {
            (last, run) = (Some(s), 0);
        }
        if run < 4 {
            out.push(s);
        }
    }
    out
}

/// Python's `str.isalpha` for one character: a letter. Rust's alphabetic
/// also takes Roman numerals, vowel signs such as Hindi's and circled
/// letters.
fn alpha(c: char) -> bool {
    static LETTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{L}$").unwrap());
    c.is_ascii_alphabetic() || !c.is_ascii() && LETTER.is_match(c.encode_utf8(&mut [0; 4]))
}

/// Python's `str.isdigit` for one character: a digit in any script, a
/// superscript or a circled one, but not a fraction.
fn digit(c: char) -> bool {
    c.is_numeric()
        && !c.is_alphabetic()
        && !matches!(c, '\u{bc}'..='\u{be}' | '\u{2150}'..='\u{215f}' | '\u{2189}')
}

/// A dot product, in eight lanes the compiler can vectorise.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let ((a8, a_tail), (b8, b_tail)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let mut lanes = [0.0f32; 8];
    for (x, y) in a8.iter().zip(b8) {
        for i in 0..8 {
            lanes[i] += x[i] * y[i];
        }
    }
    let tail: f32 = a_tail.iter().zip(b_tail).map(|(x, y)| x * y).sum();
    lanes.iter().sum::<f32>() + tail
}

/// MurmurHash64A, spaCy's string hash.
fn murmur64a(data: &[u8], seed: u64) -> u64 {
    const M: u64 = 0xc6a4_a793_5bd1_e995;
    let mut h = seed ^ (data.len() as u64).wrapping_mul(M);
    let (blocks, tail) = data.as_chunks::<8>();
    for &block in blocks {
        let mut k = u64::from_le_bytes(block);
        k = k.wrapping_mul(M);
        k ^= k >> 47;
        k = k.wrapping_mul(M);
        h ^= k;
        h = h.wrapping_mul(M);
    }
    if !tail.is_empty() {
        for (i, &b) in tail.iter().enumerate() {
            h ^= u64::from(b) << (8 * i);
        }
        h = h.wrapping_mul(M);
    }
    h ^= h >> 47;
    h = h.wrapping_mul(M);
    h ^ (h >> 47)
}

/// thinc's hash of one id into four row keys: MurmurHash3's x64 128-bit
/// mix over the id's eight bytes.
fn murmur3(key: u64, seed: u32) -> [u32; 4] {
    fn fmix(mut k: u64) -> u64 {
        k ^= k >> 33;
        k = k.wrapping_mul(0xff51_afd7_ed55_8ccd);
        k ^= k >> 33;
        k = k.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        k ^ (k >> 33)
    }
    let seed = u64::from(seed);
    let mut h1 = key.wrapping_mul(0x87c3_7b91_1142_53d5);
    h1 = h1.rotate_left(31).wrapping_mul(0x4cf5_ad43_2745_937f);
    h1 ^= seed ^ 8;
    let mut h2 = seed ^ 8;
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    h1 = fmix(h1);
    h2 = fmix(h2);
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    [h1 as u32, (h1 >> 32) as u32, h2 as u32, (h2 >> 32) as u32]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_strings_as_spacy_does() {
        // spacy.strings.hash_string
        for (s, want) in [
            ("hello", 5983625672228268878),
            ("don't", 8627107437989221290),
            ("abcdefghijk", 5522910178018213070),
        ] {
            assert_eq!(murmur64a(s.as_bytes(), 1), want, "{s}");
        }
    }

    #[test]
    fn hashes_ids_as_thinc_does() {
        // thinc.api.NumpyOps().hash(numpy.array([id], dtype="uint64"), seed)
        assert_eq!(
            murmur3(12345678901234567, 8),
            [1519880696, 3764588297, 132337396, 3499398798]
        );
    }

    #[test]
    fn shapes_words_as_spacy_does() {
        for (word, want) in [
            ("Hello", "Xxxxx"),
            ("hellooooo", "xxxx"),
            ("12,000", "dd,ddd"),
            ("C3PO", "XdXX"),
            ("naïve", "xxxx"),
            ("Ⅻ", "Ⅻ"),
            ("½", "½"),
            ("x²", "xd"),
            ("कंप्यूटर", "xंx्xूxx"),
            ("मैं", "xैं"),
            ("Ⓐ", "Ⓐ"),
        ] {
            let chars: Vec<char> = word.chars().collect();
            assert_eq!(shape(&chars), want, "{word}");
        }
        assert_eq!(shape(&['a'; 100]), "LONG");
    }

    #[test]
    fn a_reserved_symbol_keeps_its_number() {
        let tagger = shared();
        assert_eq!(tagger.id(""), 0);
        assert_eq!(tagger.id("X"), tagger.symbols["X"]);
        assert_eq!(tagger.id("aux"), tagger.symbols["aux"]);
        assert_eq!(tagger.id("hello"), 5983625672228268878);
    }

    #[test]
    fn tags_commands_as_verbs_and_names_as_proper_nouns() {
        let tagger = shared();
        assert_eq!(
            tagger.tag(&["Record", "the", "session", "."]),
            ["VB", "DT", "NN", "."]
        );
        assert_eq!(
            tagger.tag(&["Ask", "Michele", "about", "it", "."]),
            ["VB", "NNP", "IN", "PRP", "."]
        );
        assert!(tagger.tag(&[]).is_empty());
    }

    fn for_misaki(words: &[&str]) -> Vec<String> {
        misaki_rs::Tagger::tag(&shared(), words)
    }

    #[test]
    fn splits_contractions_and_possessives_off_as_spacy_would() {
        for (word, want) in [
            ("I'll", ("I", Some("'ll"))),
            ("don't", ("do", Some("n't"))),
            ("can't", ("ca", Some("n't"))),
            ("It's", ("It", Some("'s"))),
            ("we've", ("we", Some("'ve"))),
            ("they’re", ("they", Some("’re"))),
            ("I'M", ("I", Some("'M"))),
            ("Claude's", ("Claude", Some("'s"))),
            ("read", ("read", None)),
            ("'s", ("'s", None)),
            ("n't", ("n't", None)),
            ("y'all", ("y'all", None)),
            ("o'clock", ("o'clock", None)),
        ] {
            assert_eq!(contraction(word), want, "{word}");
        }
    }

    #[test]
    fn a_contraction_leaves_the_next_word_tagged_as_after_spacys_split() {
        for (words, at, want) in [
            (&["I'll", "read", "the", "logs", "."][..], 1, "VB"),
            (&["I've", "read", "the", "spec", "."][..], 1, "VBN"),
            (&["Let's", "record", "it", "."][..], 1, "VB"),
            (&["I", "can't", "read", "it", "."][..], 2, "VB"),
        ] {
            let tags = for_misaki(words);
            assert_eq!(tags.len(), words.len(), "{words:?}");
            assert_eq!(tags[at], want, "{words:?}: {tags:?}");
        }
        assert_eq!(for_misaki(&["Claude's", "record", "."]), ["NNP", "NN", "."]);
    }
}
