//! What the languages' mappings share: IPA in the symbols Kokoro reads,
//! Charsiu's and a user's, and a stress mark put before a sound.

use super::kokoro::Vocab;
use std::sync::LazyLock;

/// The combining tilde of a nasal vowel, which Kokoro reads.
pub const TILDE: char = '\u{0303}';
/// The tie bar over an affricate or a diphthong.
const TIE: char = '\u{0361}';
/// The precomposed nasal vowels Charsiu writes, and their vowels.
const NASALS: [(char, char); 5] = [('ã', 'a'), ('ẽ', 'e'), ('ĩ', 'i'), ('õ', 'o'), ('ũ', 'u')];
/// Symbols in Kokoro's vocab that it pauses at, so no part of a word.
const PAUSES: &str = "!\"(),.:;?—“”…";
/// The vowels among Kokoro's symbols.
const VOWELS: &str = "AIOQWYaeiouyæøœɐɑɒɔəɚɛɜɨɪɯɤʊʌᵊᵻ";

/// Kokoro's symbols, to check a user's phonemes against.
static VOCAB: LazyLock<Vocab> = LazyLock::new(|| Vocab::embedded().expect("kokoro-vocab.json"));

/// `ipa` with each tied affricate as the one symbol Kokoro reads.
fn affricates(ipa: &str) -> String {
    ipa.replace("t\u{0361}ʃ", "ʧ")
        .replace("d\u{0361}ʒ", "ʤ")
        .replace("t\u{0361}s", "ʦ")
        .replace("d\u{0361}z", "ʣ")
}

/// The vowel of a precomposed nasal vowel, which Kokoro lacks.
fn nasal(c: char) -> Option<char> {
    let &(_, vowel) = NASALS.iter().find(|(nasal, _)| *nasal == c)?;
    Some(vowel)
}

/// Charsiu's IPA in Kokoro's symbols: ASCII g is IPA ɡ, a tied affricate
/// is one symbol, a precomposed nasal vowel, which Kokoro lacks, is its
/// vowel and a tilde, and stress marks, syllable dots, which Kokoro would
/// read as full stops, tie bars and apostrophes go.
pub fn symbols(ipa: &str) -> String {
    let ipa = affricates(ipa);
    let mut out = String::with_capacity(ipa.len());
    for c in ipa.chars() {
        if let Some(vowel) = nasal(c) {
            out.push(vowel);
            out.push(TILDE);
            continue;
        }
        match c {
            'g' => out.push('ɡ'),
            'ˈ' | 'ˌ' | '.' | TIE | 'ʼ' => {}
            c => out.push(c),
        }
    }
    out
}

/// A word's IPA as a person or an agent writes it, in Kokoro's symbols,
/// its stress marks kept, each before its syllable's vowel: ASCII g and r
/// are ɡ and ɹ, a colon is the length mark, ɝ is ɜɹ, ɫ is l, and a tied
/// affricate and a precomposed nasal vowel are what `symbols` makes them.
/// Syllable dots, other tie bars and the joiner of the dictionary's joined
/// pairs go, and spaces are single. `Err` is the first symbol left that
/// Kokoro lacks or would pause at.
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
                None if VOCAB.has(c) && !PAUSES.contains(c) => out.push(c),
                None => return Err(c),
            },
        }
    }
    Ok(stress_on_vowels(out.trim_end()))
}

/// `ipa` with each stress mark moved from the start of its syllable, where
/// IPA writes it, to before the syllable's vowel, where Kokoro reads it,
/// as in every phoneme say gives it. A mark no vowel follows in its word
/// stays.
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

/// `ipa` with ˈ before the sound at `at`.
pub fn stress_at(ipa: &[char], at: usize) -> String {
    let mut out: String = ipa[..at].iter().collect();
    out.push('ˈ');
    out.extend(&ipa[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charsius_symbols_become_kokoros() {
        for (ipa, want) in [
            ("ɛgzekyte", "ɛɡzekyte"),
            ("print͡ʃipale", "prinʧipale"),
            ("add͡ʒorni", "adʤorni"),
            ("funt͡sjone", "funʦjone"),
            ("mɛd͡zo", "mɛʣo"),
            ("ma.ɲa.na", "maɲana"),
            ("ʼje", "je"),
            ("ˈkaza", "kaza"),
            ("ˌpaˈis", "pais"),
        ] {
            assert_eq!(symbols(ipa), want, "{ipa}");
        }
    }

    #[test]
    fn a_precomposed_nasal_vowel_is_its_vowel_and_a_tilde() {
        assert_eq!(symbols("pɾõtu"), "pɾo\u{303}tu");
        assert_eq!(symbols("ẽvjej"), "e\u{303}vjej");
        assert_eq!(symbols("ĩ ũ ã"), "i\u{303} u\u{303} a\u{303}");
        // Already decomposed, it is left as it is.
        assert_eq!(symbols("ɑ\u{303}"), "ɑ\u{303}");
    }

    #[test]
    fn ipa_as_it_is_written_becomes_kokoros() {
        for (ipa, want) in [
            // Already Kokoro's.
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
            // Where Kokoro reads it already.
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
    fn ipa_kokoro_cannot_say_is_refused() {
        for (ipa, lacks) in [
            ("ˈʑɪvɑ", 'ʑ'),
            ("mˈi☃z", '☃'),
            ("'miz", '\''),
            // Kokoro has these, and would pause at them.
            ("ˈfæm(ə)li", '('),
            ("mˈiz!", '!'),
            ("mˈi—z", '—'),
        ] {
            assert_eq!(spoken(ipa), Err(lacks), "{ipa}");
        }
    }

    #[test]
    fn what_is_spoken_is_all_in_kokoros_vocab() {
        let vocab = Vocab::embedded().unwrap();
        for ipa in ["ˌɛn.d͡ʒɪn.ˈɛks", "ˈgrɛp", "ˈwɝld", "bõ", "tə dˈuː"] {
            let ps = spoken(ipa).unwrap();
            assert_eq!(vocab.encode(&ps).len(), ps.chars().count(), "{ipa}: {ps}");
        }
    }

    #[test]
    fn stress_goes_before_the_sound_it_is_put_at() {
        let chars: Vec<char> = "kalkyl".chars().collect();
        assert_eq!(stress_at(&chars, 4), "kalkˈyl");
        assert_eq!(stress_at(&chars, 0), "ˈkalkyl");
    }
}
