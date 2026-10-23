//! A user's phonemes, as the vocabulary file gives them between slashes:
//! IPA brought to the symbols say wrote phonemes in when it spoke through
//! Kokoro, and checked against them. Pocket reads text alone, so nothing
//! speaks them for now (see `tts::pocket`).

/// The combining tilde of a nasal vowel.
const TILDE: char = '\u{0303}';
/// The tie bar over an affricate or a diphthong.
const TIE: char = '\u{0361}';
/// The precomposed nasal vowels, and their vowels.
const NASALS: [(char, char); 5] = [('ã', 'a'), ('ẽ', 'e'), ('ĩ', 'i'), ('õ', 'o'), ('ũ', 'u')];
/// The symbols a user's phonemes may hold, as Kokoro's vocab had them.
const SYMBOLS: &str = ";:,.!?—…\"()“” \u{0303}ʣʥʦʨᵝꭧAIOQSTWYᵊabcdefhijklmnopqrstuvwxyzɑɐɒæβɔɕçɖðʤəɚɛɜɟɡɥɨɪʝɯɰŋɳɲɴøɸθœɹɾɻʁɽʂʃʈʧʊʋʌɣɤχʎʒʔˈˌːʰʲ↓→↗↘ᵻ";
/// Symbols among them that are pauses, so no part of a word.
const PAUSES: &str = "!\"(),.:;?—“”…";
/// The vowels among them.
const VOWELS: &str = "AIOQWYaeiouyæøœɐɑɒɔəɚɛɜɨɪɯɤʊʌᵊᵻ";

/// `ipa` with each tied affricate as one symbol.
fn affricates(ipa: &str) -> String {
    ipa.replace("t\u{0361}ʃ", "ʧ")
        .replace("d\u{0361}ʒ", "ʤ")
        .replace("t\u{0361}s", "ʦ")
        .replace("d\u{0361}z", "ʣ")
}

/// The vowel of a precomposed nasal vowel, which the symbols lack.
fn nasal(c: char) -> Option<char> {
    let &(_, vowel) = NASALS.iter().find(|(nasal, _)| *nasal == c)?;
    Some(vowel)
}

/// A word's IPA as a person or an agent writes it, in `SYMBOLS`, its
/// stress marks kept, each before its syllable's vowel: ASCII g and r are
/// ɡ and ɹ, a colon is the length mark, ɝ is ɜɹ, ɫ is l, a tied affricate
/// is one symbol, and a precomposed nasal vowel is its vowel and a tilde.
/// Syllable dots, other tie bars and the joiner of a joined pair go, and
/// spaces are single. `Err` is the first symbol left that is not one of
/// them, or is a pause.
pub fn spoken(ipa: &str) -> Result<String, char> {
    let mut out = String::with_capacity(ipa.len());
    for c in affricates(ipa).chars() {
        match c {
            'g' => out.push('ɡ'),
            'r' => out.push('ɹ'),
            ':' => out.push('ː'),
            'ɫ' => out.push('l'),
            'ɝ' => out.push_str("ɜɹ"),
            '.' | TIE | '\u{200D}' => {}
            c if c.is_whitespace() => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c => match nasal(c) {
                Some(vowel) => out.extend([vowel, TILDE]),
                None if SYMBOLS.contains(c) && !PAUSES.contains(c) => out.push(c),
                None => return Err(c),
            },
        }
    }
    Ok(stress_on_vowels(out.trim_end()))
}

/// `ipa` with each stress mark moved from the start of its syllable, where
/// IPA writes it, to before the syllable's vowel, where say's phonemes
/// have it. A mark no vowel follows in its word stays.
fn stress_on_vowels(ipa: &str) -> String {
    let mut out = String::with_capacity(ipa.len());
    // A mark not yet placed, and where it was written.
    let mut held: Option<(char, usize)> = None;
    for c in ipa.chars() {
        let mark = matches!(c, 'ˈ' | 'ˌ');
        if VOWELS.contains(c) {
            out.extend(held.take().map(|(mark, _)| mark));
        } else if (mark || c == ' ')
            && let Some((mark, at)) = held.take()
        {
            out.insert(at, mark);
        }
        if mark {
            held = Some((c, out.len()));
        } else {
            out.push(c);
        }
    }
    if let Some((mark, at)) = held {
        out.insert(at, mark);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipa_as_it_is_written_is_brought_to_the_symbols() {
        for (ipa, want) in [
            // Already in them.
            ("ˌɛnʤɪnˈɛks", "ˌɛnʤɪnˈɛks"),
            ("gˈɪthʌb", "ɡˈɪthʌb"),
            ("rˈʌst", "ɹˈʌst"),
            ("ˌɛn.dʒɪn.ˈɛks", "ˌɛndʒɪnˈɛks"),
            ("t͡ʃˈæt", "ʧˈæt"),
            ("ˌɛnd͡ʒɪnˈɛks", "ˌɛnʤɪnˈɛks"),
            ("ˈa͡ɪ", "ˈaɪ"),
            ("mˈi:z", "mˈiːz"),
            ("wˈɝld", "wˈɜɹld"),
            ("mˈɪɫk", "mˈɪlk"),
            ("bõ", "bo\u{303}"),
            // A pair joined as say's own dictionary writes it.
            ("bˈe\u{200d}ɪs", "bˈeɪs"),
            ("  tə  dˈuː ", "tə dˈuː"),
        ] {
            assert_eq!(spoken(ipa).as_deref(), Ok(want), "{ipa}");
        }
    }

    #[test]
    fn a_stress_mark_before_its_syllable_goes_before_the_vowel() {
        for (ipa, want) in [
            ("ˈsuːpəbeɪs", "sˈuːpəbeɪs"),
            ("ˌmaɪ.kɹə.ˈsɒft", "mˌaɪkɹəsˈɒft"),
            ("ˈstɹiːt", "stɹˈiːt"),
            ("tə ˈduː", "tə dˈuː"),
            // Where it goes already.
            ("ˌɛnʤɪnˈɛks", "ˌɛnʤɪnˈɛks"),
            ("ʤˈAsᵊn", "ʤˈAsᵊn"),
            // No vowel follows in the word: it stays.
            ("ˈm", "ˈm"),
            ("ˈʃ ə", "ˈʃ ə"),
            ("pˈst", "pˈst"),
        ] {
            assert_eq!(spoken(ipa).as_deref(), Ok(want), "{ipa}");
        }
    }

    #[test]
    fn ipa_outside_the_symbols_is_refused() {
        for (ipa, lacks) in [
            ("ˈʑɪvɑ", 'ʑ'),
            ("mˈi☃z", '☃'),
            ("'miz", '\''),
            // Pauses, though among the symbols.
            ("ˈfæm(ə)li", '('),
            ("mˈiz!", '!'),
            ("mˈi—z", '—'),
        ] {
            assert_eq!(spoken(ipa), Err(lacks), "{ipa}");
        }
    }
}
