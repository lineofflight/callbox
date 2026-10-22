//! Italian for Charsiu: numbers read as words before phonemising, and
//! Charsiu's IPA in the symbols Kokoro's `if_sara` was trained on, less
//! its slips: che said with a palatal c, the silent h of ho sounded, a
//! word's first r heard as z and d or g as j. No stress is added: Italian
//! spelling doesn't show it, and marking every word's next to last
//! syllable misled Whisper more than it helped. Without these fixes
//! Whisper misheard 9.7% of the words Kokoro spoke, against none with
//! them.

use super::ipa;
use super::numbers::Numbers;

const NUMBERS: Numbers = Numbers {
    cardinal,
    before: one_before,
    comma: "virgola",
    point: "punto",
    percent: "per cento",
};

const ONES: [&str; 20] = [
    "zero",
    "uno",
    "due",
    "tre",
    "quattro",
    "cinque",
    "sei",
    "sette",
    "otto",
    "nove",
    "dieci",
    "undici",
    "dodici",
    "tredici",
    "quattordici",
    "quindici",
    "sedici",
    "diciassette",
    "diciotto",
    "diciannove",
];
const TENS: [&str; 10] = [
    "",
    "",
    "venti",
    "trenta",
    "quaranta",
    "cinquanta",
    "sessanta",
    "settanta",
    "ottanta",
    "novanta",
];

/// `text` with its numbers written as Italian words.
pub fn read_numbers(text: &str) -> String {
    NUMBERS.read(text)
}

/// Masculine nouns with a feminine ending: Greek ones in -a, and English
/// ones in -e, the same in the plural.
const MASCULINE: [&str; 18] = [
    "problema",
    "sistema",
    "programma",
    "tema",
    "schema",
    "diagramma",
    "clima",
    "database",
    "device",
    "file",
    "firmware",
    "frame",
    "hardware",
    "middleware",
    "package",
    "software",
    "template",
    "update",
];
/// Feminine nouns in -e a coding agent says: Italian ones, plural -i,
/// and English ones, the same in the plural. Others, such as notte or
/// mente, still read as masculine in the singular and in the plural.
const FEMININE: [&str; 15] = [
    "base",
    "cache",
    "chiave",
    "classe",
    "costante",
    "fase",
    "feature",
    "fonte",
    "immagine",
    "issue",
    "parte",
    "pipeline",
    "release",
    "rete",
    "variabile",
];

/// Whether `noun` is likely feminine: one listed, or by its ending, -a,
/// -zione, -sione, -tà or -tù, or, in the plural, -e, as in case.
fn feminine(noun: &str, plural: bool) -> bool {
    let noun = noun.to_lowercase();
    if MASCULINE.contains(&noun.as_str()) {
        return false;
    }
    // Chiavi is the plural of chiave.
    let singular = noun.strip_suffix('i').map(|stem| format!("{stem}e"));
    if FEMININE.contains(&noun.as_str()) || singular.is_some_and(|s| FEMININE.contains(&s.as_str()))
    {
        return true;
    }
    let endings = ["a", "zione", "sione", "zioni", "sioni", "tà", "tù"];
    endings.iter().any(|e| noun.ends_with(e)) || (plural && noun.ends_with('e'))
}

/// Whether `noun` opens as uno keeps its o before it does: s and a
/// consonant, z, gn, ps or x, as in uno script.
fn keeps_uno(noun: &str) -> bool {
    let noun = noun.to_lowercase();
    let mut chars = noun.chars();
    match (chars.next(), chars.next()) {
        (Some('s'), Some(c)) => !"aeiouàèéìòù".contains(c),
        (Some('z' | 'x'), _) => true,
        _ => noun.starts_with("gn") || noun.starts_with("ps"),
    }
}

/// `words` ending in uno said before `noun`: una before a feminine one,
/// ventuna case; else un, ventun anni, but uno script.
fn one_before(words: &str, noun: &str) -> String {
    let Some(stem) = words.strip_suffix("uno") else {
        return words.into();
    };
    if feminine(noun, !stem.is_empty()) {
        format!("{stem}una")
    } else if stem.is_empty() && keeps_uno(noun) {
        words.into()
    } else {
        format!("{stem}un")
    }
}

/// `n` in words, a scale's count ending in uno cut to un: ventunmila.
fn cardinal(n: u64) -> String {
    if n == 0 {
        return ONES[0].into();
    }
    let cut = |words: String| match words.strip_suffix("uno") {
        Some(stem) => format!("{stem}un"),
        None => words,
    };
    let mut parts = Vec::new();
    let mut rest = n;
    for (scale, one, many) in [
        (1_000_000_000_000, "un bilione", "bilioni"),
        (1_000_000_000, "un miliardo", "miliardi"),
        (1_000_000, "un milione", "milioni"),
    ] {
        match rest / scale {
            0 => {}
            1 => parts.push(one.to_string()),
            q => parts.push(format!("{} {many}", cut(below_thousand(q)))),
        }
        rest %= scale;
    }
    match rest / 1000 {
        0 => {}
        1 => parts.push("mille".into()),
        q => parts.push(format!("{}mila", cut(below_thousand(q)))),
    }
    if !rest.is_multiple_of(1000) {
        parts.push(below_thousand(rest % 1000));
    }
    parts.join(" ")
}

/// 1 to 999, as one word: centotré.
fn below_thousand(n: u64) -> String {
    let (hundreds, rest) = ((n / 100) as usize, (n % 100) as usize);
    let mut words = match hundreds {
        0 => String::new(),
        1 => "cento".into(),
        h => format!("{}cento", ONES[h]),
    };
    words.push_str(&below_hundred(rest));
    match words.strip_suffix("tre") {
        Some(stem) if !stem.is_empty() => format!("{stem}tré"),
        _ => words,
    }
}

/// 0 to 99, a ten losing its vowel before uno and otto: ventuno.
fn below_hundred(n: usize) -> String {
    let (tens, unit) = (n / 10, n % 10);
    match n {
        0 => String::new(),
        1..20 => ONES[n].into(),
        _ if unit == 0 => TENS[tens].into(),
        _ if unit == 1 || unit == 8 => {
            format!("{}{}", &TENS[tens][..TENS[tens].len() - 1], ONES[unit])
        }
        _ => format!("{}{}", TENS[tens], ONES[unit]),
    }
}

/// Charsiu's IPA for the lowercase `word` in Kokoro's phonemes: che's
/// palatal c is k, h is silent, e is and rather than è, and a first r
/// heard as z, or d or g as j, is put back: ramo, da, già.
pub fn map(word: &str, ipa: &str) -> String {
    if word == "e" {
        return "e".into();
    }
    let mut phonemes: Vec<char> = ipa::symbols(ipa)
        .chars()
        .filter(|&c| c != 'h')
        .map(|c| if c == 'c' { 'k' } else { c })
        .collect();
    match (word.chars().next(), phonemes.first()) {
        (Some('r'), Some('z')) => phonemes[0] = 'r',
        (Some('d'), Some('j')) => phonemes[0] = 'd',
        (Some('g'), Some('j')) => phonemes[0] = 'ʤ',
        _ => {}
    }
    phonemes.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::kokoro::Vocab;

    #[test]
    fn cardinals_are_read_as_italian_words() {
        for (n, want) in [
            (0, "zero"),
            (1, "uno"),
            (3, "tre"),
            (16, "sedici"),
            (21, "ventuno"),
            (23, "ventitré"),
            (28, "ventotto"),
            (30, "trenta"),
            (42, "quarantadue"),
            (99, "novantanove"),
            (100, "cento"),
            (101, "centouno"),
            (103, "centotré"),
            (200, "duecento"),
            (1000, "mille"),
            (1001, "mille uno"),
            (2026, "duemila ventisei"),
            (21_000, "ventunmila"),
            (100_000, "centomila"),
            (1_000_000, "un milione"),
            (2_500_000, "due milioni cinquecentomila"),
            (21_000_000, "ventun milioni"),
            (1_000_000_000, "un miliardo"),
            (3_000_000_000_000, "tre bilioni"),
        ] {
            assert_eq!(cardinal(n), want, "{n}");
        }
    }

    #[test]
    fn digits_in_text_become_words() {
        for (text, want) in [
            ("Ci sono 3 test falliti.", "Ci sono tre test falliti."),
            ("42 richieste", "quarantadue richieste"),
            ("1.000 utenti", "mille utenti"),
            ("3,5 secondi", "tre virgola cinque secondi"),
            ("versione 2.5", "versione due punto cinque"),
            ("il 50% in meno", "il cinquanta per cento in meno"),
        ] {
            assert_eq!(read_numbers(text), want, "{text}");
        }
    }

    #[test]
    fn one_agrees_with_the_noun_after_it() {
        for (text, want) in [
            ("Ho trovato 1 errore.", "Ho trovato un errore."),
            ("Manca 1 richiesta.", "Manca una richiesta."),
            ("1 funzione", "una funzione"),
            ("1 versione", "una versione"),
            ("1 problema", "un problema"),
            ("1 script", "uno script"),
            ("1 zaino", "uno zaino"),
            ("Solo 1.", "Solo uno."),
            ("pagina 1", "pagina uno"),
            // And a number ending in one.
            ("21 case", "ventuna case"),
            ("31 richieste", "trentuna richieste"),
            ("101 righe", "centouna righe"),
            ("21 funzioni", "ventuna funzioni"),
            ("21 anni", "ventun anni"),
            ("21 test", "ventun test"),
            ("41 errori", "quarantun errori"),
            ("21 file", "ventun file"),
            // English nouns the same in the plural: masculine in -e...
            ("21 software", "ventun software"),
            ("21 hardware", "ventun hardware"),
            ("21 firmware", "ventun firmware"),
            ("21 middleware", "ventun middleware"),
            ("21 update", "ventun update"),
            ("21 database", "ventun database"),
            ("1 software", "un software"),
            ("1 update", "un update"),
            // ...but la cache, la release, la feature.
            ("1 cache", "una cache"),
            ("21 cache", "ventuna cache"),
            ("1 release", "una release"),
            ("1 feature", "una feature"),
            // Feminine nouns in -e, plural -i, that a coding agent says.
            ("1 chiave", "una chiave"),
            ("21 chiavi", "ventuna chiavi"),
            ("1 classe", "una classe"),
            ("21 classi", "ventuna classi"),
            ("1 variabile", "una variabile"),
            ("21 immagini", "ventuna immagini"),
            ("1 rete", "una rete"),
            ("pagina 21", "pagina ventuno"),
        ] {
            assert_eq!(read_numbers(text), want, "{text}");
        }
    }

    #[test]
    fn charsius_conventions_become_kokoros() {
        for (word, ipa, want) in [
            // The affricates are one symbol each.
            ("principale", "print͡ʃipale", "prinʧipale"),
            ("aggiorni", "add͡ʒorni", "adʤorni"),
            ("funzione", "funt͡sjone", "funʦjone"),
            // Che and chi are said with a k.
            ("che", "ce", "ke"),
            ("chi", "ci", "ki"),
            // H is silent.
            ("ho", "hɔ", "ɔ"),
            ("hanno", "hanno", "anno"),
            // And, not is.
            ("e", "ɛ", "e"),
            ("è", "ɛ", "ɛ"),
            ("pagamenti", "paɡamenti", "paɡamenti"),
        ] {
            assert_eq!(map(word, ipa), want, "{word}");
        }
    }

    #[test]
    fn a_first_r_heard_as_z_or_d_or_g_as_j_is_put_back() {
        for (word, ipa, want) in [
            ("ramo", "zamo", "ramo"),
            ("rete", "zete", "rete"),
            ("da", "ja", "da"),
            ("dai", "jaj", "daj"),
            ("già", "ja", "ʤa"),
            ("giù", "ju", "ʤu"),
            // Where the spelling agrees, nothing changes.
            ("zero", "dzɛro", "dzɛro"),
            ("json", "jɛson", "jɛson"),
            ("ieri", "jɛri", "jɛri"),
        ] {
            assert_eq!(map(word, ipa), want, "{word}");
        }
    }

    #[test]
    fn every_phoneme_mapped_is_one_kokoro_has() {
        let vocab = Vocab::embedded().unwrap();
        for (word, ipa) in [
            ("principale", "print͡ʃipale"),
            ("che", "ce"),
            ("dagli", "daʎʎi"),
            ("configurazione", "konfiɡuratt͡sjone"),
            ("ho", "hɔ"),
            ("rilascio", "rilaʃʃo"),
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
