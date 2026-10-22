//! Hindi for Charsiu: numbers read as words before phonemising, and
//! Charsiu's IPA in the symbols Kokoro's `hf_alpha` was trained on, which
//! are espeak's: its a with a diaeresis, which Kokoro would drop, is a,
//! ch and j are palatal stops, a vowel is nasal only where the spelling
//! says, and a word's heaviest syllable is stressed, its schwa then ʌ.
//! Without these fixes Whisper misheard 56% of the words Kokoro spoke,
//! against 8% with them and 10% with espeak's own phonemes. Of 28 common
//! words beyond those sentences, 24 are mapped as espeak maps them.

use super::ipa::{self, TILDE};
use super::numbers::Numbers;

const NUMBERS: Numbers = Numbers {
    cardinal,
    before: |words, _| words.to_string(),
    comma: "दशमलव",
    point: "दशमलव",
    percent: "प्रतिशत",
};

/// 0 to 99, each its own word.
const BELOW_HUNDRED: [&str; 100] = [
    "शून्य",
    "एक",
    "दो",
    "तीन",
    "चार",
    "पाँच",
    "छह",
    "सात",
    "आठ",
    "नौ",
    "दस",
    "ग्यारह",
    "बारह",
    "तेरह",
    "चौदह",
    "पंद्रह",
    "सोलह",
    "सत्रह",
    "अठारह",
    "उन्नीस",
    "बीस",
    "इक्कीस",
    "बाईस",
    "तेईस",
    "चौबीस",
    "पच्चीस",
    "छब्बीस",
    "सत्ताईस",
    "अट्ठाईस",
    "उनतीस",
    "तीस",
    "इकतीस",
    "बत्तीस",
    "तैंतीस",
    "चौंतीस",
    "पैंतीस",
    "छत्तीस",
    "सैंतीस",
    "अड\u{93C}तीस",
    "उनतालीस",
    "चालीस",
    "इकतालीस",
    "बयालीस",
    "तैंतालीस",
    "चवालीस",
    "पैंतालीस",
    "छियालीस",
    "सैंतालीस",
    "अड\u{93C}तालीस",
    "उनचास",
    "पचास",
    "इक्यावन",
    "बावन",
    "तिरपन",
    "चौवन",
    "पचपन",
    "छप्पन",
    "सत्तावन",
    "अट्ठावन",
    "उनसठ",
    "साठ",
    "इकसठ",
    "बासठ",
    "तिरसठ",
    "चौंसठ",
    "पैंसठ",
    "छियासठ",
    "सड\u{93C}सठ",
    "अड\u{93C}सठ",
    "उनहत्तर",
    "सत्तर",
    "इकहत्तर",
    "बहत्तर",
    "तिहत्तर",
    "चौहत्तर",
    "पचहत्तर",
    "छिहत्तर",
    "सतहत्तर",
    "अठहत्तर",
    "उन्यासी",
    "अस्सी",
    "इक्यासी",
    "बयासी",
    "तिरासी",
    "चौरासी",
    "पचासी",
    "छियासी",
    "सत्तासी",
    "अट्ठासी",
    "नवासी",
    "नब्बे",
    "इक्यानबे",
    "बानबे",
    "तिरानबे",
    "चौरानबे",
    "पंचानबे",
    "छियानबे",
    "सत्तानबे",
    "अट्ठानबे",
    "निन्यानबे",
];
/// From the largest: a hundred billion, a billion, ten million, a
/// hundred thousand, a thousand, a hundred.
const SCALES: [(u64, &str); 6] = [
    (100_000_000_000, "खरब"),
    (1_000_000_000, "अरब"),
    (10_000_000, "करोड\u{93C}"),
    (100_000, "लाख"),
    (1000, "हज\u{93C}ार"),
    (100, "सौ"),
];

/// Vowels in Charsiu's Hindi IPA, and those long with or without a
/// length mark.
const VOWELS: &str = "aeiouɛɔəɪʊ";
const LONG: &str = "eoɛɔ";
const NASALS: &str = "nmɳŋɲ";
/// Devanagari's long vowels, as signs and as letters.
const LONG_SPELT: &str = "ाीूेैोौॉआईऊएऐओऔऑ";
/// The mark Charsiu puts on the first half of a doubled consonant.
const UNRELEASED: char = '\u{031A}';

/// Words Hindi leaves unstressed: postpositions, the copula, and, and
/// I.
const UNSTRESSED: [&str; 13] = [
    "है",
    "हैं",
    "हो",
    "और",
    "की",
    "के",
    "का",
    "को",
    "ने",
    "से",
    "तक",
    "में",
    "मैं",
];

/// `text` with its numbers, in either script's digits, written as Hindi
/// words.
pub fn read_numbers(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| match c {
            '०'..='९' => char::from(b'0' + (c as u32 - '०' as u32) as u8),
            c => c,
        })
        .collect();
    NUMBERS.read(&text)
}

/// `n` in words: a count of the largest scale it reaches, then the rest.
fn cardinal(n: u64) -> String {
    let Some(&(scale, word)) = SCALES.iter().find(|(scale, _)| n >= *scale) else {
        return BELOW_HUNDRED[n as usize].into();
    };
    let head = format!("{} {word}", cardinal(n / scale));
    match n % scale {
        0 => head,
        rest => format!("{head} {}", cardinal(rest)),
    }
}

/// The weight of the syllable whose vowel is at `at` in `ipa`: 1, 1 more
/// if the vowel is long or opens a diphthong, and 1 for each consonant
/// closing it. Before the `next` vowel, the last consonant opens its
/// syllable instead, or the last two if the second is j, as in कंप्यूटर.
fn weight(ipa: &[char], at: usize, next: Option<usize>) -> usize {
    let after = &ipa[at + 1..next.unwrap_or(ipa.len())];
    let marks = after
        .iter()
        .take_while(|&&c| matches!(c, 'ː' | TILDE | 'ɪ' | 'ʊ'))
        .count();
    let long = LONG.contains(ipa[at]) || after[..marks].iter().any(|&c| c != TILDE);
    let consonants: Vec<char> = after[marks..]
        .iter()
        .copied()
        .filter(|&c| c != 'ʰ')
        .collect();
    let opening = match (next, consonants.as_slice()) {
        (None, _) | (Some(_), []) => 0,
        (Some(_), [.., _, 'j']) => 2,
        (Some(_), _) => 1,
    };
    1 + usize::from(long) + consonants.len() - opening
}

/// Charsiu's symbols as espeak's: its a with a diaeresis is a, ɦ is h, ʱ
/// is ʰ, dentals are unmarked, ch and j are palatal stops, and the first
/// half of a doubled consonant, which it writes as an unreleased stop, is
/// the consonant again: t̚cʰ in अच्छा is cʰcʰ.
fn symbols(ipa: &str) -> Vec<char> {
    let ipa = ipa.replace("t\u{0361}ʃ", "c").replace("d\u{0361}ʒ", "ɟ");
    let chars: Vec<char> = ipa::symbols(&ipa)
        .chars()
        .filter_map(|c| match c {
            'ä' => Some('a'),
            'ɦ' => Some('h'),
            'ʱ' => Some('ʰ'),
            'ᵊ' => Some('ə'),
            '\u{0308}' | '\u{032A}' => None,
            c => Some(c),
        })
        .collect();
    let mut out = Vec::with_capacity(chars.len());
    for (i, &c) in chars.iter().enumerate() {
        match (chars.get(i + 1), chars.get(i + 2)) {
            _ if c == UNRELEASED => {}
            (Some(&UNRELEASED), Some(&next)) if !VOWELS.contains(next) => {
                out.push(next);
                if chars.get(i + 3) == Some(&'ʰ') {
                    out.push('ʰ');
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// For each long vowel `word` spells, whether an anusvara or chandrabindu
/// follows it, as one follows ै in मैंने.
fn nasal_long_vowels(word: &str) -> Vec<bool> {
    let chars: Vec<char> = word.chars().collect();
    (0..chars.len())
        .filter(|&i| LONG_SPELT.contains(chars[i]))
        .map(|i| matches!(chars.get(i + 1), Some('\u{0901}' | '\u{0902}')))
        .collect()
}

/// `phonemes` less the nasal Charsiu puts on a vowel before a nasal
/// consonant where espeak has none: on any short vowel, as in दिन or the
/// anusvara of चंदन, which the consonant alone says, and on a long vowel
/// the spelling doesn't follow with an anusvara or chandrabindu, as in
/// रंगीन. Long vowels, unlike schwas, are never dropped, so they pair up
/// with the spelling's; where they don't, a long vowel keeps its nasal if
/// the word spells one anywhere.
fn denasalise(word: &str, phonemes: &[char]) -> Vec<char> {
    let is_long = |i: usize| {
        LONG.contains(phonemes[i])
            || phonemes[i + 1..]
                .iter()
                .take_while(|&&c| c == 'ː' || c == TILDE)
                .any(|&c| c == 'ː')
    };
    let long: Vec<usize> = (0..phonemes.len())
        .filter(|&i| VOWELS.contains(phonemes[i]) && is_long(i))
        .collect();
    let spelt = nasal_long_vowels(word);
    let anywhere = word.contains(['\u{0901}', '\u{0902}']);
    let keeps = |vowel: usize| match long.iter().position(|&i| i == vowel) {
        None => false,
        Some(k) if spelt.len() == long.len() => spelt[k],
        Some(_) => anywhere,
    };
    let before_nasal = |i: usize| {
        phonemes[i + 1..]
            .iter()
            .find(|&&c| c != 'ː')
            .is_some_and(|&c| NASALS.contains(c))
    };
    (0..phonemes.len())
        .filter(|&i| !(phonemes[i] == TILDE && i > 0 && before_nasal(i) && !keeps(i - 1)))
        .map(|i| phonemes[i])
        .collect()
}

/// Charsiu's IPA for `word` in Kokoro's phonemes, with the stress espeak
/// would give it: on the heaviest syllable, the last of equals, but on a
/// final one only when it is heavier than a long vowel.
pub fn map(word: &str, ipa: &str) -> String {
    let mut phonemes = symbols(ipa);
    // A final anusvara or chandrabindu Charsiu writes as a nasal vowel and
    // an m.
    let anusvara = word.ends_with(['\u{0901}', '\u{0902}'])
        && phonemes.last() == Some(&'m')
        && phonemes.iter().rev().skip(1).find(|&&c| c != 'ː') == Some(&TILDE);
    if anusvara {
        phonemes.pop();
    }
    let mut phonemes = denasalise(word, &phonemes);
    // An ɪ or ʊ straight after a vowel shares its syllable: aːɪ in मोबाइल.
    let mut vowels: Vec<usize> = Vec::new();
    for (i, &c) in phonemes.iter().enumerate() {
        let glide = "ɪʊ".contains(c)
            && vowels
                .last()
                .is_some_and(|&v| phonemes[v + 1..i].iter().all(|&m| m == 'ː' || m == TILDE));
        if VOWELS.contains(c) && !glide {
            vowels.push(i);
        }
    }
    if UNSTRESSED.contains(&word) || vowels.is_empty() {
        return phonemes.into_iter().collect();
    }
    let weights: Vec<usize> = (0..vowels.len())
        .map(|k| weight(&phonemes, vowels[k], vowels.get(k + 1).copied()))
        .collect();
    let last = vowels.len() - 1;
    let k = (0..vowels.len())
        .filter(|&k| k < last || last == 0 || weights[k] >= 3)
        .max_by_key(|&k| (weights[k], k))
        .expect("a syllable");
    let at = vowels[k];
    if phonemes[at] == 'ə' {
        phonemes[at] = 'ʌ';
    }
    ipa::stress_at(&phonemes, at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::kokoro::Vocab;

    #[test]
    fn cardinals_are_read_as_hindi_words() {
        for (n, want) in [
            (0, "शून्य"),
            (1, "एक"),
            (3, "तीन"),
            (15, "पंद्रह"),
            (42, "बयालीस"),
            (99, "निन्यानबे"),
            (100, "एक सौ"),
            (101, "एक सौ एक"),
            (250, "दो सौ पचास"),
            (1000, "एक हज\u{93C}ार"),
            (2026, "दो हज\u{93C}ार छब्बीस"),
            (100_000, "एक लाख"),
            (150_000, "एक लाख पचास हज\u{93C}ार"),
            (10_000_000, "एक करोड\u{93C}"),
            (1_000_000_000, "एक अरब"),
            (100_000_000_000, "एक खरब"),
        ] {
            assert_eq!(cardinal(n), want, "{n}");
        }
    }

    #[test]
    fn digits_in_either_script_become_words() {
        for (text, want) in [
            ("3 टेस्ट फ़ेल हैं", "तीन टेस्ट फ़ेल हैं"),
            ("३ टेस्ट", "तीन टेस्ट"),
            ("४२ अनुरोध", "बयालीस अनुरोध"),
            ("1,00,000 लोग", "एक लाख लोग"),
            ("2.5 सेकंड", "दो दशमलव पाँच सेकंड"),
            ("50% तेज़", "पचास प्रतिशत तेज़"),
        ] {
            assert_eq!(read_numbers(text), want, "{text}");
        }
    }

    #[test]
    fn charsius_symbols_become_espeaks() {
        for (word, ipa, want) in [
            // Its a with a diaeresis is a, ɦ is h and ʱ is ʰ.
            ("गया", "ɡəjäː", "ɡˈʌjaː"),
            ("भेज", "bʱeːd͡ʒ", "bʰˈeːɟ"),
            // Dentals are unmarked, and ch and j are palatal stops.
            ("दिया", "d̪ijäː", "dˈijaː"),
            ("जाँच", "d͡ʒä̃ːt͡ʃ", "ɟˈa\u{303}ːc"),
            ("मुख्य", "mʊkʰjᵊ", "mˈʊkʰjə"),
            // The anusvara of हैं and मैं is a nasal vowel, with no m.
            ("हैं", "ɦɛ̃ːm", "hɛ\u{303}ː"),
            ("मैं", "mɛ̃ːm", "mɛ\u{303}ː"),
            // But a written म is said.
            ("हम", "ɦə̃m", "hˈʌm"),
            ("काम", "kä̃ːm", "kˈaːm"),
        ] {
            assert_eq!(map(word, ipa), want, "{word}");
        }
    }

    #[test]
    fn the_heaviest_syllable_is_stressed() {
        for (word, ipa, want) in [
            ("ठीक", "ʈʰiːk", "ʈʰˈiːk"),
            // A final syllable only when it is heavier still.
            ("बदलाव", "bəd̪l̪äːʋ", "bədlˈaːʋ"),
            ("मिनट", "mɪn̪əʈ", "mˈɪnəʈ"),
            ("नहीं", "n̪əɦĩː", "nˈʌhi\u{303}ː"),
            // The last of equals.
            ("कंटेनर", "kə̃ɳʈeːn̪əɾ", "kəɳʈˈeːnəɾ"),
            ("चलाई", "t͡ʃəl̪äːiː", "cəlˈaːiː"),
        ] {
            assert_eq!(map(word, ipa), want, "{word}");
        }
    }

    #[test]
    fn little_words_stay_unstressed() {
        for (word, ipa, want) in [
            ("है", "ɦɛː", "hɛː"),
            ("की", "kiː", "kiː"),
            ("से", "s̪eː", "seː"),
            ("और", "ɔːɾ", "ɔːɾ"),
            ("तक", "t̪ək", "tək"),
        ] {
            assert_eq!(map(word, ipa), want, "{word}");
        }
    }

    /// Common words beyond the round trip's sentences: verbs, nouns,
    /// adjectives, postpositions and English words. Charsiu's IPA for
    /// each, and the phonemes espeak gives it, secondary stress aside.
    const COMMON: [(&str, &str, &str); 24] = [
        ("करना", "kəɾn̪äː", "kˈʌɾnaː"),
        ("जाना", "d͡ʒäːn̪äː", "ɟˈaːnaː"),
        ("आना", "äːn̪äː", "ˈaːnaː"),
        ("देखना", "d̪eːkʰn̪äː", "dˈeːkʰnaː"),
        ("बोलना", "boːl̪n̪äː", "bˈoːlnaː"),
        ("लिखना", "l̪ɪkʰn̪äː", "lˈɪkʰnaː"),
        ("बनाना", "bən̪äːn̪äː", "bənˈaːnaː"),
        ("घर", "ɡʱəɾ", "ɡʰˈʌɾ"),
        ("दिन", "d̪ɪ̃n̪", "dˈɪn"),
        ("बात", "bäːt̪", "bˈaːt"),
        ("लोग", "l̪oːɡ", "lˈoːɡ"),
        ("सवाल", "s̪əʋäːl̪", "səʋˈaːl"),
        ("जवाब", "d͡ʒəʋäːb", "ɟəʋˈaːb"),
        ("अच्छा", "ət̚t͡ʃʰäː", "ˈʌcʰcʰaː"),
        ("नया", "n̪əjäː", "nˈʌjaː"),
        ("पुराना", "pʊɾäːn̪äː", "pʊɾˈaːnaː"),
        ("छोटा", "t͡ʃʰoːʈäː", "cʰˈoːʈaː"),
        ("लिए", "l̪ɪeː", "lˈɪeː"),
        ("साथ", "s̪äːt̪ʰ", "sˈaːtʰ"),
        ("बाद", "bäːd̪", "bˈaːd"),
        ("तक", "t̪ək", "tək"),
        ("मोबाइल", "moːbäːɪl̪", "moːbˈaːɪl"),
        ("वेबसाइट", "ʋeːbs̪äːɪʈ", "ʋeːbsˈaːɪʈ"),
        ("ब्राउज़र", "bɾäːʊzəɾ", "bɾˈaːʊzəɾ"),
    ];

    #[test]
    fn common_words_are_mapped_as_espeak_maps_them() {
        for (word, ipa, espeak) in COMMON {
            assert_eq!(map(word, ipa), espeak, "{word}");
        }
    }

    #[test]
    fn where_espeak_differs_it_is_in_a_length_a_nasal_or_a_schwa() {
        // espeak shortens a final long i, pˈaːni, which here misled Whisper
        // more than it helped. It says kəmpːjˈuːʈəɾ, ĩʈəɾnˈeːʈ and
        // sɔfʈəʋˈeːjəɾ.
        for (word, ipa, want) in [
            ("पानी", "päːn̪iː", "pˈaːniː"),
            ("कंप्यूटर", "kə̃mpjuːʈəɾ", "kəmpjˈuːʈəɾ"),
            ("इंटरनेट", "ɪ̃ɳʈəɾn̪eːʈ", "ɪɳʈəɾnˈeːʈ"),
            ("सॉफ़्टवेयर", "s̪ɔfʈweːjəɾ", "sˈɔfʈweːjəɾ"),
        ] {
            assert_eq!(map(word, ipa), want, "{word}");
        }
    }

    #[test]
    fn a_vowel_before_a_nasal_is_nasal_only_where_spelt_so() {
        for (word, ipa, want) in [
            ("लेकिन", "l̪eːkɪ̃n̪", "lˈeːkɪn"),
            ("जेसन", "d͡ʒeːs̪ə̃n̪", "ɟˈeːsən"),
            // A long vowel an anusvara or chandrabindu follows keeps it...
            ("मैंने", "mɛ̃ːn̪n̪eː", "mˈɛ\u{303}ːnneː"),
            ("करूँगा", "kəɾũːŋɡäː", "kəɾˈu\u{303}ːŋɡaː"),
            ("डिपेंडेंसी", "ɖɪpẽːɳɖẽːn̪s̪iː", "ɖɪpe\u{303}ːɳɖˈe\u{303}ːnsiː"),
            // ...but not another vowel in the word, and a short one says
            // the anusvara as its nasal alone, as espeak does.
            ("रंगीन", "ɾə̃ŋɡĩːn̪", "ɾəŋɡˈiːn"),
            ("चंदन", "t͡ʃə̃n̪d̪ə̃n̪", "cˈʌndən"),
            ("अंतिम", "ə̃n̪t̪ɪ̃m", "ˈʌntɪm"),
            ("संपादन", "s̪ə̃mpäːd̪ə̃n̪", "səmpˈaːdən"),
            ("कंगन", "kə̃ŋɡə̃n̪", "kˈʌŋɡən"),
            ("नंबर", "n̪ə̃mbəɾ", "nˈʌmbəɾ"),
            ("इंसान", "ɪ̃n̪s̪ä̃ːn̪", "ɪnsˈaːn"),
            ("संगमरमर", "s̪ə̃ŋɡməɾməɾ", "sˈʌŋɡməɾməɾ"),
        ] {
            assert_eq!(map(word, ipa), want, "{word}");
        }
    }

    #[test]
    fn every_phoneme_mapped_is_one_kokoro_has() {
        let vocab = Vocab::embedded().unwrap();
        for (word, ipa) in [
            ("गया", "ɡəjäː"),
            ("भेज", "bʱeːd͡ʒ"),
            ("मुख्य", "mʊkʰjᵊ"),
            ("ब्रांच", "bɾä̃ːn̪t͡ʃ"),
            ("नहीं", "n̪əɦĩː"),
            ("छोड़", "t͡ʃʰoːɽ"),
            ("अनुरोध", "ən̪ʊɾoːd̪ʱ"),
            ("में", "mẽː"),
            ("अच्छा", "ət̚t͡ʃʰäː"),
        ] {
            let ps = map(word, ipa);
            assert_eq!(
                vocab.encode(&ps).len(),
                ps.chars().count(),
                "{word}: {ps} has phonemes Kokoro lacks"
            );
        }
    }
}
