//! Pocket's tokenizer: a SentencePiece unigram model, its `.model` file
//! read with the little of protobuf it needs and text segmented by
//! Viterbi, as FluidAudio's `SentencePieceTokenizer.swift` does, rather
//! than through a crate. The packs' models normalise nothing: spaces become
//! `▁`, one is put in front, and a character no piece covers is spelled in
//! its UTF-8 bytes.

use anyhow::{Result, bail, ensure};
use std::collections::HashMap;

/// SentencePiece's word boundary, standing for a space.
const SPACE: char = '\u{2581}';
/// What a character no piece covers costs beyond the least likely piece:
/// SentencePiece's `kUnkPenalty`.
const UNKNOWN_PENALTY: f32 = 10.0;

/// A piece's type, as `sentencepiece_model.proto` numbers them.
const NORMAL: u64 = 1;
const USER_DEFINED: u64 = 4;
const BYTE: u64 = 6;

struct Piece {
    text: String,
    score: f32,
    kind: u64,
}

pub struct Tokenizer {
    pieces: Vec<Piece>,
    /// The pieces text can be matched to, normal and user-defined ones.
    ids: HashMap<String, u32>,
    /// The longest of them, in characters.
    longest: usize,
    /// The byte pieces, `<0x00>` to `<0xFF>`, by byte.
    bytes: [Option<u32>; 256],
    unknown: f32,
}

impl Tokenizer {
    /// The tokenizer in a SentencePiece `.model` file's bytes.
    pub fn from_model(bytes: &[u8]) -> Result<Tokenizer> {
        let mut pieces = Vec::new();
        let mut reader = Reader { bytes, at: 0 };
        while let Some((number, value)) = reader.field()? {
            if let (1, Value::Bytes(message)) = (number, value) {
                pieces.push(piece(message)?);
            }
        }
        ensure!(!pieces.is_empty(), "a tokenizer model with no pieces");
        let mut ids = HashMap::new();
        let mut bytes = [None; 256];
        let mut longest = 0;
        let mut least = 0.0f32;
        for (id, piece) in pieces.iter().enumerate() {
            let id = id as u32;
            least = least.min(piece.score);
            match piece.kind {
                NORMAL | USER_DEFINED => {
                    longest = longest.max(piece.text.chars().count());
                    ids.entry(piece.text.clone()).or_insert(id);
                }
                BYTE => {
                    if let Some(byte) = byte(&piece.text) {
                        bytes[byte as usize] = Some(id);
                    }
                }
                _ => {}
            }
        }
        Ok(Tokenizer {
            pieces,
            ids,
            longest,
            bytes,
            unknown: least - UNKNOWN_PENALTY,
        })
    }

    /// `text`'s token ids: the most likely segmentation of it, a `▁` in
    /// front and for each space, into the model's pieces.
    pub fn encode(&self, text: &str) -> Vec<u32> {
        if text.is_empty() {
            return Vec::new();
        }
        let chars: Vec<char> = std::iter::once(SPACE)
            .chain(text.chars().map(|c| if c == ' ' { SPACE } else { c }))
            .collect();
        let n = chars.len();
        // The best score of the text up to each character, and the piece
        // that ends there on the way: None for a character no piece covers.
        let mut best = vec![f32::NEG_INFINITY; n + 1];
        let mut back: Vec<(Option<u32>, usize)> = vec![(None, 0); n + 1];
        best[0] = 0.0;
        let mut candidate = String::new();
        for i in 0..n {
            if best[i] == f32::NEG_INFINITY {
                continue;
            }
            let mut single = false;
            candidate.clear();
            for (length, &c) in chars[i..].iter().take(self.longest).enumerate() {
                candidate.push(c);
                let Some(&id) = self.ids.get(&candidate) else {
                    continue;
                };
                single |= length == 0;
                let score = best[i] + self.pieces[id as usize].score;
                let end = i + length + 1;
                if score > best[end] {
                    best[end] = score;
                    back[end] = (Some(id), i);
                }
            }
            // A way past a character nothing covers, so it costs only
            // itself and the text after it still segments.
            if !single && best[i] + self.unknown > best[i + 1] {
                best[i + 1] = best[i] + self.unknown;
                back[i + 1] = (None, i);
            }
        }
        let mut ids = Vec::new();
        let mut at = n;
        while at > 0 {
            let (id, start) = back[at];
            match id {
                Some(id) => ids.push(id),
                None => ids.extend(self.spelled(chars[start]).into_iter().rev()),
            }
            at = start;
        }
        ids.reverse();
        ids
    }

    /// The byte pieces of `c`'s UTF-8, or none when the model lacks one.
    fn spelled(&self, c: char) -> Vec<u32> {
        let mut buf = [0; 4];
        c.encode_utf8(&mut buf)
            .bytes()
            .map(|b| self.bytes[b as usize])
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default()
    }

    /// How many pieces it has: every id it gives is below this.
    pub fn size(&self) -> usize {
        self.pieces.len()
    }

    /// The text `ids` stand for, the space in front taken off.
    pub fn decode(&self, ids: &[u32]) -> String {
        let mut bytes = Vec::new();
        for &id in ids {
            let Some(piece) = self.pieces.get(id as usize) else {
                continue;
            };
            match piece.kind {
                NORMAL | USER_DEFINED => bytes.extend_from_slice(piece.text.as_bytes()),
                BYTE => bytes.extend(byte(&piece.text)),
                _ => {}
            }
        }
        let text = String::from_utf8_lossy(&bytes).replace(SPACE, " ");
        text.strip_prefix(' ').unwrap_or(&text).to_string()
    }
}

/// The byte a byte piece, `<0x41>` say, stands for.
fn byte(text: &str) -> Option<u8> {
    let hex = text.strip_prefix("<0x")?.strip_suffix('>')?;
    u8::from_str_radix(hex, 16).ok()
}

/// A `SentencePiece` message: its piece, score and type.
fn piece(message: &[u8]) -> Result<Piece> {
    let mut piece = Piece {
        text: String::new(),
        score: 0.0,
        kind: NORMAL,
    };
    let mut reader = Reader {
        bytes: message,
        at: 0,
    };
    while let Some((number, value)) = reader.field()? {
        match (number, value) {
            (1, Value::Bytes(text)) => piece.text = String::from_utf8(text.to_vec())?,
            (2, Value::Fixed32(bits)) => piece.score = f32::from_bits(bits),
            (3, Value::Varint(kind)) => piece.kind = kind,
            _ => {}
        }
    }
    Ok(piece)
}

enum Value<'a> {
    Varint(u64),
    Fixed64,
    Bytes(&'a [u8]),
    Fixed32(u32),
}

/// Protobuf's wire format, a field at a time.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn varint(&mut self) -> Result<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let Some(&byte) = self.bytes.get(self.at) else {
                bail!("a tokenizer model cut short");
            };
            self.at += 1;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        bail!("a tokenizer model with a varint past 64 bits")
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&end| end <= self.bytes.len());
        let Some(end) = end else {
            bail!("a tokenizer model cut short");
        };
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    /// The next field's number and value, or None at the end.
    fn field(&mut self) -> Result<Option<(u64, Value<'a>)>> {
        if self.at == self.bytes.len() {
            return Ok(None);
        }
        let tag = self.varint()?;
        let value = match tag & 7 {
            0 => Value::Varint(self.varint()?),
            1 => {
                self.take(8)?;
                Value::Fixed64
            }
            2 => {
                let n = self.varint()?;
                Value::Bytes(self.take(usize::try_from(n)?)?)
            }
            5 => {
                let bytes = self.take(4)?;
                Value::Fixed32(u32::from_le_bytes(bytes.try_into()?))
            }
            kind => bail!("a tokenizer model with a field of wire type {kind}"),
        };
        Ok(Some((tag >> 3, value)))
    }
}

/// SentencePiece models made by hand, for tests.
#[cfg(test)]
pub(crate) mod fake {
    /// A protobuf varint.
    fn varint(mut n: u64, out: &mut Vec<u8>) {
        while n >= 0x80 {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    }

    /// A length-delimited field.
    fn field(number: u64, bytes: &[u8], out: &mut Vec<u8>) {
        varint(number << 3 | 2, out);
        varint(bytes.len() as u64, out);
        out.extend_from_slice(bytes);
    }

    /// A SentencePiece model of `pieces`, each `(piece, score, type)`,
    /// after a trainer spec a reader must skip.
    pub fn model(pieces: &[(&str, f32, u64)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut trainer = Vec::new();
        varint(3 << 3, &mut trainer);
        varint(1, &mut trainer);
        field(2, &trainer, &mut out);
        for &(piece, score, kind) in pieces {
            let mut message = Vec::new();
            field(1, piece.as_bytes(), &mut message);
            varint(2 << 3 | 5, &mut message);
            message.extend_from_slice(&score.to_le_bytes());
            varint(3 << 3, &mut message);
            varint(kind, &mut message);
            field(1, &message, &mut out);
        }
        out
    }

    /// A tokenizer that reads each of `words` as one token, and `.`, `,`
    /// and a lone space as one each.
    pub fn words(words: &[&str]) -> super::Tokenizer {
        let pieces: Vec<String> = words.iter().map(|w| format!("\u{2581}{w}")).collect();
        let mut all: Vec<(&str, f32, u64)> =
            vec![(".", -1.0, 1), (",", -1.0, 1), ("\u{2581}", -5.0, 1)];
        all.extend(pieces.iter().map(|p| (p.as_str(), -1.0, 1)));
        super::Tokenizer::from_model(&model(&all)).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::fake::model;
    use super::*;

    #[test]
    fn a_tiny_model_segments_by_score_and_falls_back_to_bytes() {
        let t = Tokenizer::from_model(&model(&[
            ("<unk>", 0.0, 2),
            ("▁a", -1.0, 1),
            ("b", -2.0, 1),
            ("▁", -3.0, 1),
            ("<0x63>", 0.0, 6),
            ("c", 0.0, 3),
        ]))
        .unwrap();
        // "c" is a control piece, never matched: it is spelled in bytes.
        assert_eq!(t.encode("a b c"), [1, 3, 2, 3, 4]);
        assert_eq!(t.decode(&[1, 3, 2, 3, 4]), "a b c");
        assert_eq!(t.encode(""), Vec::<u32>::new());
        // No piece and no byte for "d": it is left out, and the rest kept.
        assert_eq!(t.encode("ad"), [1]);
    }

    #[test]
    fn a_model_cut_short_is_refused() {
        let bytes = model(&[("▁a", -1.0, 1)]);
        assert!(Tokenizer::from_model(&bytes[..bytes.len() - 2]).is_err());
    }

    /// `language`'s tokenizer, from the pack say speaks it from.
    fn of(language: crate::language::Language) -> Tokenizer {
        use crate::tts::pocket::packs;
        let cache = crate::tts::pocket::clips::linked();
        crate::tts::pocket::clips::whole(cache.path(), language);
        let dir = packs::dir(cache.path(), language).unwrap();
        let path = dir.join(packs::HERE.tokenizer());
        Tokenizer::from_model(&std::fs::read(path).unwrap()).unwrap()
    }

    /// The ids SentencePiece itself gives, from the bake-off's venv.
    #[test]
    #[ignore = "needs the Pocket packs"]
    fn encodes_as_sentencepiece_does() {
        let t = of(crate::language::Language::English);
        assert_eq!(
            t.encode("Done. The tests pass."),
            [1201, 336, 263, 364, 1115, 261, 823, 263]
        );
        assert_eq!(
            t.encode("README is reed me, 42%."),
            [
                769, 1019, 637, 797, 864, 1019, 277, 338, 278, 308, 262, 260, 487, 365, 885, 263
            ]
        );
        assert_eq!(t.encode("naïve café"), [913, 199, 179, 314, 331, 2250, 745]);
        assert_eq!(
            t.encode("        Done, the tests pass."),
            [
                260, 260, 260, 260, 260, 260, 260, 260, 1201, 336, 262, 265, 1115, 261, 823, 263
            ]
        );
        assert_eq!(
            t.encode("€5 → ok"),
            [260, 230, 134, 176, 437, 260, 230, 138, 150, 676, 518]
        );
        assert_eq!(t.decode(&t.encode("naïve café")), "naïve café");
        assert_eq!(t.decode(&t.encode("€5 → ok")), "€5 → ok");
    }

    /// As above, for the 6-layer German's tokenizer, from SentencePiece in
    /// `target/pocket-packs/env-onnx`.
    #[test]
    #[ignore = "needs the Pocket packs"]
    fn german_encodes_as_sentencepiece_does() {
        let t = of(crate::language::Language::German);
        assert_eq!(
            t.encode("Ich habe den Fehler gefunden, und die Tests laufen wieder durch."),
            [
                337, 408, 275, 260, 3204, 278, 1243, 261, 264, 266, 432, 1042, 265, 260, 1627, 260,
                356, 338, 269
            ]
        );
        assert_eq!(
            t.encode("Größe über Äpfel"),
            [3188, 318, 260, 199, 136, 2443]
        );
    }
}
