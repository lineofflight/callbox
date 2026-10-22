//! Spanish for Charsiu: numbers read as words before phonemising, and
//! Charsiu's IPA written the way Kokoro's Spanish voices were trained to
//! hear it, which is espeak's. Charsiu read digits as other numbers ("3"
//! as "ocho"), and without these fixes Whisper misheard 8.2% of the
//! words Kokoro spoke, against 1.4% with them.

use regex::Regex;
use std::sync::LazyLock;

/// Digits, grouped by `.` or `,`, with any letter glued before them and a
/// percent sign after.
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\p{L})?([0-9]+(?:[.,][0-9]+)*)( ?%)?").unwrap());

const ONES: [&str; 30] = [
    "cero",
    "uno",
    "dos",
    "tres",
    "cuatro",
    "cinco",
    "seis",
    "siete",
    "ocho",
    "nueve",
    "diez",
    "once",
    "doce",
    "trece",
    "catorce",
    "quince",
    "dieciséis",
    "diecisiete",
    "dieciocho",
    "diecinueve",
    "veinte",
    "veintiuno",
    "veintidós",
    "veintitrés",
    "veinticuatro",
    "veinticinco",
    "veintiséis",
    "veintisiete",
    "veintiocho",
    "veintinueve",
];
const TENS: [&str; 10] = [
    "",
    "",
    "",
    "treinta",
    "cuarenta",
    "cincuenta",
    "sesenta",
    "setenta",
    "ochenta",
    "noventa",
];
const HUNDREDS: [&str; 10] = [
    "",
    "ciento",
    "doscientos",
    "trescientos",
    "cuatrocientos",
    "quinientos",
    "seiscientos",
    "setecientos",
    "ochocientos",
    "novecientos",
];
/// Numbers from here up are read digit by digit.
const TOO_BIG: u64 = 1_000_000_000_000_000;

/// Nouns ending in -a that take un, not una.
const MASCULINE: [&str; 9] = [
    "día", "mapa", "problema", "sistema", "programa", "tema", "esquema", "idioma", "clima",
];

/// `n` in words, as Spanish reads it on its own: uno, veintiuno.
fn cardinal(n: u64) -> String {
    if n == 0 {
        return ONES[0].into();
    }
    let mut parts = Vec::new();
    let mut rest = n;
    for (scale, one, many) in [
        (1_000_000_000_000, "un billón", "billones"),
        (1_000_000, "un millón", "millones"),
    ] {
        match rest / scale {
            0 => {}
            1 => parts.push(one.to_string()),
            q => parts.push(format!("{} {many}", apocope(&below_million(q)))),
        }
        rest %= scale;
    }
    if rest > 0 {
        parts.push(below_million(rest));
    }
    parts.join(" ")
}

/// 1 to 999,999.
fn below_million(n: u64) -> String {
    let mut parts = Vec::new();
    match n / 1000 {
        0 => {}
        1 => parts.push("mil".to_string()),
        q => parts.push(format!("{} mil", apocope(&below_thousand(q)))),
    }
    if !n.is_multiple_of(1000) {
        parts.push(below_thousand(n % 1000));
    }
    parts.join(" ")
}

/// 1 to 999.
fn below_thousand(n: u64) -> String {
    if n == 100 {
        return "cien".into();
    }
    let (hundreds, rest) = ((n / 100) as usize, (n % 100) as usize);
    let rest = match rest {
        0 => None,
        1..30 => Some(ONES[rest].to_string()),
        _ if rest.is_multiple_of(10) => Some(TENS[rest / 10].to_string()),
        _ => Some(format!("{} y {}", TENS[rest / 10], ONES[rest % 10])),
    };
    let hundreds = (hundreds > 0).then(|| HUNDREDS[hundreds].to_string());
    [hundreds, rest]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `words` ending in one, as said before a masculine noun or a scale:
/// uno is un, veintiuno veintiún.
fn apocope(words: &str) -> String {
    ending_in_one(words, "un", "veintiún")
}

/// `words` with a closing uno or veintiuno replaced.
fn ending_in_one(words: &str, one: &str, twenty_one: &str) -> String {
    if let Some(stem) = words.strip_suffix("veintiuno") {
        return format!("{stem}{twenty_one}");
    }
    match words.strip_suffix("uno") {
        Some(stem) if stem.is_empty() || stem.ends_with(' ') => format!("{stem}{one}"),
        _ => words.to_string(),
    }
}

/// Whether `noun` is likely feminine, by its ending.
fn feminine(noun: &str) -> bool {
    let noun = noun.to_lowercase();
    let singular = noun.strip_suffix('s').unwrap_or(&noun);
    if MASCULINE.contains(&singular) {
        return false;
    }
    ["a", "ción", "cione", "sión", "sione", "dad", "tad", "tud"]
        .iter()
        .any(|ending| singular.ends_with(ending))
}

/// `digits` one by one: 007 is cero cero siete.
fn digit_by_digit(digits: &str) -> String {
    let words: Vec<&str> = digits.bytes().map(|b| ONES[(b - b'0') as usize]).collect();
    words.join(" ")
}

/// A whole number, agreeing with `noun` when one comes after it.
fn integer(digits: &str, noun: Option<&str>) -> String {
    let leading_zero = digits.len() > 1 && digits.starts_with('0');
    let n = match digits.parse::<u64>() {
        Ok(n) if n < TOO_BIG && !leading_zero => n,
        _ => return digit_by_digit(digits),
    };
    let words = cardinal(n);
    match noun {
        Some(noun) if feminine(noun) => ending_in_one(&words, "una", "veintiuna"),
        Some(_) => apocope(&words),
        None => words,
    }
}

/// The digits after a decimal separator: as a number, unless they lead
/// with a zero or run past two.
fn fraction(digits: &str) -> String {
    if digits.starts_with('0') || digits.len() > 2 {
        digit_by_digit(digits)
    } else {
        integer(digits, None)
    }
}

fn separator(c: char) -> &'static str {
    if c == ',' { "coma" } else { "punto" }
}

/// A run of digits and separators. Groups of three after one to three
/// digits are thousands, as in 1.000 or 1,500,000; a last separator of
/// the other kind, or a lone one, is the decimal point.
fn number(token: &str, noun: Option<&str>) -> String {
    let groups: Vec<&str> = token.split(['.', ',']).collect();
    let seps: Vec<char> = token.chars().filter(|c| matches!(c, '.' | ',')).collect();
    let thousands =
        |groups: &[&str]| groups[0].len() <= 3 && groups[1..].iter().all(|g| g.len() == 3);
    let Some((&last, init)) = seps.split_last() else {
        return integer(token, noun);
    };
    if seps.iter().all(|&s| s == last) && thousands(&groups) {
        return integer(&groups.concat(), noun);
    }
    let (whole, frac) = groups.split_at(groups.len() - 1);
    if init.iter().all(|&s| s != last && s == init[0]) && thousands(whole) {
        return format!(
            "{} {} {}",
            integer(&whole.concat(), None),
            separator(last),
            fraction(frac[0])
        );
    }
    // A version such as 1.2.3.
    let parts: Vec<String> = groups.iter().map(|g| integer(g, None)).collect();
    parts.join(&format!(" {} ", separator(last)))
}

/// The word `rest` opens with, after a space.
fn next_word(rest: &str) -> Option<&str> {
    let rest = rest.strip_prefix(' ')?;
    let end = rest
        .find(|c: char| !c.is_alphabetic())
        .unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// `text` with its numbers written as Spanish words.
pub fn read_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for c in NUMBER.captures_iter(text) {
        let whole = c.get(0).expect("a match");
        out.push_str(&text[last..whole.start()]);
        if let Some(letter) = c.get(1) {
            out.push_str(letter.as_str());
            out.push(' ');
        }
        let rest = &text[whole.end()..];
        let percent = c.get(3).is_some();
        out.push_str(&number(&c[2], next_word(rest).filter(|_| !percent)));
        if percent {
            out.push_str(" por ciento");
        }
        if rest.starts_with(char::is_alphabetic) {
            out.push(' ');
        }
        last = whole.end();
    }
    out.push_str(&text[last..]);
    out
}

/// Vowels in Charsiu's Spanish IPA: the sounds a stress mark goes before.
const IPA_VOWELS: &str = "aeiouɛɔ";
/// Its vowels and the glides written for an unstressed i or u, each the
/// sound of one vowel letter.
const IPA_VOCALIC: &str = "aeiouɛɔjw";
const STRONG: &str = "aeoáéó";
const ACUTE: &str = "áéíóú";

/// Words Spanish leaves unstressed: articles, clitics, most prepositions
/// and conjunctions.
const UNSTRESSED: [&str; 31] = [
    "el", "la", "lo", "los", "las", "de", "del", "en", "a", "al", "y", "e", "que", "con", "por",
    "se", "me", "te", "le", "les", "nos", "o", "u", "su", "sus", "mi", "mis", "tu", "tus", "ni",
    "pero",
];

/// Charsiu's symbols as Kokoro's: ASCII g is IPA ɡ, the affricates are one
/// symbol each, v is b (Spanish says them alike), h is silent, r is
/// trilled, never uvular, and syllable dots, which Kokoro would read as
/// full stops, are gone.
fn convert(ipa: &str) -> String {
    ipa.replace("tʃ", "ʧ")
        .replace("dʒ", "ʤ")
        .chars()
        .filter_map(|c| match c {
            'g' => Some('ɡ'),
            'ʁ' => Some('r'),
            'v' => Some('b'),
            'h' | '.' => None,
            c => Some(c),
        })
        .collect()
}

/// Charsiu marks stress where the syllable starts, espeak before its
/// vowel: ˈkoðiɣo is kˈoðiɣo.
fn stress_before_vowel(ipa: &str) -> String {
    let mut out = String::with_capacity(ipa.len());
    let mut pending = None;
    for c in ipa.chars() {
        if matches!(c, 'ˈ' | 'ˌ') {
            pending = Some(c);
            continue;
        }
        if IPA_VOWELS.contains(c)
            && let Some(mark) = pending.take()
        {
            out.push(mark);
        }
        out.push(c);
    }
    out
}

fn is_vowel_letter(c: char) -> bool {
    "aeiouáéíóúü".contains(c)
}

/// Where the vowel letters `word` sounds are. The u of que and gui is
/// silent; y is a vowel unless one follows it, as in hay but not yo.
fn vowel_letters(word: &[char]) -> Vec<usize> {
    (0..word.len())
        .filter(|&i| match word[i] {
            'u' => {
                !(i > 0
                    && matches!(word[i - 1], 'q' | 'g')
                    && word.get(i + 1).is_some_and(|c| "eiéí".contains(*c)))
            }
            'y' => !word.get(i + 1).is_some_and(|&c| is_vowel_letter(c)),
            c => is_vowel_letter(c),
        })
        .collect()
}

/// The vowel letters grouped into syllables: neighbours share one, h
/// between them or not, unless both are strong or one is an accented i or
/// u, as in pa-ís.
fn syllables(word: &[char], letters: &[usize]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for &i in letters {
        if let Some(group) = groups.last_mut() {
            let j = *group.last().expect("never empty");
            let (a, b) = (word[j], word[i]);
            let adjacent = word[j + 1..i].iter().all(|&c| c == 'h');
            let hiatus =
                (STRONG.contains(a) && STRONG.contains(b)) || "íú".contains(a) || "íú".contains(b);
            if adjacent && !hiatus {
                group.push(i);
                continue;
            }
        }
        groups.push(vec![i]);
    }
    groups
}

/// Whether Spanish stresses the next to last syllable of a word with no
/// written accent: after a final vowel, n or s.
fn stresses_penult(word: &str) -> bool {
    word.ends_with(|c: char| "aeiouns".contains(c))
}

/// The vowel letter Spanish spelling stresses: the one with a written
/// accent, else the next to last syllable's or the last's, by the rule.
/// Within a syllable it is the strong vowel, else the second, as in muy.
fn stressed_letter(word: &[char], letters: &[usize]) -> Option<usize> {
    if let Some(&i) = letters.iter().find(|&&i| ACUTE.contains(word[i])) {
        return Some(i);
    }
    let groups = syllables(word, letters);
    let penult = stresses_penult(&word.iter().collect::<String>()) && groups.len() >= 2;
    let group = if penult {
        &groups[groups.len() - 2]
    } else {
        groups.last()?
    };
    group
        .iter()
        .find(|&&i| STRONG.contains(word[i]))
        .or(group.last())
        .copied()
}

/// `ipa` with ˈ before the sound at `at`, a glide there made a vowel.
fn stress_at(ipa: &[char], at: usize) -> String {
    let mut out: String = ipa[..at].iter().collect();
    out.push('ˈ');
    out.push(match ipa[at] {
        'j' => 'i',
        'w' => 'u',
        c => c,
    });
    out.extend(&ipa[at + 1..]);
    out
}

/// Where spelling puts the stress in `ipa`, when each vowel letter of
/// `word` has its own sound there.
fn spelled_stress(word: &str, ipa: &[char]) -> Option<usize> {
    let word: Vec<char> = word.chars().collect();
    let letters = vowel_letters(&word);
    let sounds: Vec<usize> = (0..ipa.len())
        .filter(|&i| IPA_VOCALIC.contains(ipa[i]))
        .collect();
    if letters.len() != sounds.len() {
        return None;
    }
    let stressed = stressed_letter(&word, &letters)?;
    let k = letters.iter().position(|&i| i == stressed)?;
    Some(sounds[k])
}

/// `ipa` stressed by the rule alone, counting its vowels.
fn ruled_stress(word: &str, ipa: &[char]) -> String {
    let vowels: Vec<usize> = (0..ipa.len())
        .filter(|&i| IPA_VOWELS.contains(ipa[i]))
        .collect();
    let at = match vowels.len() {
        0 => return ipa.iter().collect(),
        n if n >= 2 && stresses_penult(word) => vowels[n - 2],
        n => vowels[n - 1],
    };
    stress_at(ipa, at)
}

/// Charsiu's IPA for the lowercase `word`, in Kokoro's phonemes with the
/// stress espeak would give it. Spanish spelling says where the stress
/// goes, and Charsiu often leaves it out, so spelling decides; when the
/// letters and the IPA don't pair up, as in an English name, Charsiu's
/// own mark stands, else the rule is applied to the IPA's vowels.
pub fn map(word: &str, ipa: &str) -> String {
    let marked = stress_before_vowel(&convert(ipa));
    let bare: Vec<char> = marked.chars().filter(|c| !matches!(c, 'ˈ' | 'ˌ')).collect();
    if UNSTRESSED.contains(&word) {
        return bare.iter().collect();
    }
    if let Some(at) = spelled_stress(word, &bare) {
        return stress_at(&bare, at);
    }
    if marked.contains('ˈ') {
        return marked.replace('ˌ', "");
    }
    ruled_stress(word, &bare)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::kokoro::Vocab;

    #[test]
    fn cardinals_are_read_as_spanish_words() {
        for (n, want) in [
            (0, "cero"),
            (1, "uno"),
            (7, "siete"),
            (15, "quince"),
            (16, "dieciséis"),
            (21, "veintiuno"),
            (22, "veintidós"),
            (26, "veintiséis"),
            (30, "treinta"),
            (31, "treinta y uno"),
            (99, "noventa y nueve"),
            (100, "cien"),
            (101, "ciento uno"),
            (115, "ciento quince"),
            (200, "doscientos"),
            (500, "quinientos"),
            (777, "setecientos setenta y siete"),
            (1000, "mil"),
            (1001, "mil uno"),
            (2026, "dos mil veintiséis"),
            (21_000, "veintiún mil"),
            (100_000, "cien mil"),
            (101_000, "ciento un mil"),
            (1_000_000, "un millón"),
            (2_500_000, "dos millones quinientos mil"),
            (21_000_000, "veintiún millones"),
            (1_000_000_000, "mil millones"),
            (1_000_000_000_000, "un billón"),
        ] {
            assert_eq!(cardinal(n), want, "{n}");
        }
    }

    #[test]
    fn digits_in_text_become_words() {
        for (text, want) in [
            (
                "Hay 3 pruebas fallidas en el módulo de pagos.",
                "Hay tres pruebas fallidas en el módulo de pagos.",
            ),
            ("En 2026 y 15 más", "En dos mil veintiséis y quince más"),
            ("Tarda 10 minutos", "Tarda diez minutos"),
            ("versión v2", "versión v dos"),
            ("un 50% menos", "un cincuenta por ciento menos"),
            ("1.000 usuarios", "mil usuarios"),
            ("1,500,000 usuarios", "un millón quinientos mil usuarios"),
            ("3,5 segundos", "tres coma cinco segundos"),
            ("versión 2.5", "versión dos punto cinco"),
            ("3,05 euros", "tres coma cero cinco euros"),
            ("sin números", "sin números"),
        ] {
            assert_eq!(read_numbers(text), want, "{text}");
        }
    }

    #[test]
    fn one_agrees_with_the_noun_after_it() {
        for (text, want) in [
            ("Hay 1 error.", "Hay un error."),
            ("Queda 1 prueba.", "Queda una prueba."),
            ("Falta 1 función", "Falta una función"),
            ("Hay 1 problema", "Hay un problema"),
            ("Son 21 pruebas", "Son veintiuna pruebas"),
            ("Son 21 errores", "Son veintiún errores"),
            ("En 31 días", "En treinta y un días"),
            ("Van 101 archivos", "Van ciento un archivos"),
            ("Solo 1.", "Solo uno."),
            ("página 1", "página uno"),
        ] {
            assert_eq!(read_numbers(text), want, "{text}");
        }
    }

    #[test]
    fn a_number_past_the_billions_is_read_digit_by_digit() {
        assert_eq!(
            read_numbers("12345678901234567"),
            "uno dos tres cuatro cinco seis siete ocho nueve cero uno dos tres cuatro cinco seis siete"
        );
    }

    #[test]
    fn stress_goes_before_the_vowel_of_the_syllable_spanish_spelling_stresses() {
        for (word, ipa, want) in [
            // Charsiu marked it, at the syllable's start.
            ("código", "ˈkoðiɣo", "kˈoðiɣo"),
            ("después", "deˈspwes", "despwˈes"),
            ("también", "taˈmbjen", "tambjˈen"),
            ("configuración", "komfiɣuɾaˈsjon", "komfiɣuɾasjˈon"),
            ("país", "paˈis", "paˈis"),
            // A written accent Charsiu left unmarked.
            ("rápido", "ʁapiðo", "rˈapiðo"),
            ("árbol", "aɾβol", "ˈaɾβol"),
            ("nación", "nasjon", "nasjˈon"),
            ("más", "mas", "mˈas"),
            ("día", "dia", "dˈia"),
            // No accent: the next to last syllable after a vowel, n or s,
            // else the last.
            ("examen", "eksamen", "eksˈamen"),
            ("registros", "rexistɾos", "rexˈistɾos"),
            ("ciudad", "sjuðað", "sjuðˈað"),
            ("servidor", "seɾβiðoɾ", "seɾβiðˈoɾ"),
            ("pingüino", "piŋgwino", "piŋɡwˈino"),
            ("muy", "mwi", "mwˈi"),
            ("yo", "ʝo", "ʝˈo"),
        ] {
            assert_eq!(map(word, ipa), want, "{word}");
        }
    }

    #[test]
    fn unstressed_little_words_stay_unstressed() {
        for (word, ipa) in [
            ("de", "de"),
            ("la", "la"),
            ("que", "ke"),
            ("y", "i"),
            ("con", "ˈkon"),
        ] {
            assert_eq!(map(word, ipa), ipa.replace('ˈ', ""), "{word}");
        }
        assert_eq!(map("un", "un"), "ˈun");
    }

    #[test]
    fn charsius_conventions_become_kokoros() {
        for (word, ipa, want) in [
            // ASCII g, which Kokoro lacks, is IPA ɡ.
            ("guerra", "gera", "ɡˈera"),
            // The affricate is one symbol.
            ("chocolate", "tʃokolate", "ʧokolˈate"),
            ("échale", "ˈetʃale", "ˈeʧale"),
            // b and v are one sound.
            ("vivir", "viβiɾ", "biβˈiɾ"),
            ("voy", "ˈvoj", "bˈoj"),
            // h is silent.
            ("hay", "ˈhaj", "ˈaj"),
            ("ahora", "ahoɾa", "aˈoɾa"),
            // A trilled r, never the French one.
            ("reúne", "ʁeˈune", "reˈune"),
            // Syllable dots would be read as full stops.
            ("mañana", "ma.ɲa.na", "maɲˈana"),
        ] {
            assert_eq!(map(word, ipa), want, "{word}");
        }
    }

    #[test]
    fn a_word_spelling_cannot_align_keeps_charsius_stress_or_takes_the_rule() {
        // English names: the letters and the IPA's vowels don't pair up.
        assert_eq!(map("show", "ˈʃow"), "ʃˈow");
        assert_eq!(map("william", "wiʎjam"), "wiʎjˈam");
        assert_eq!(map("washington", "waʃiŋgton"), "waʃˈiŋɡton");
    }

    #[test]
    fn every_phoneme_mapped_is_one_kokoro_has() {
        let vocab = Vocab::embedded().unwrap();
        for (word, ipa) in [
            ("staging", "staxiŋg"),
            ("llamar", "ʎamaɾ"),
            ("joven", "xoβen"),
            ("ciudad", "sjuðað"),
            ("chocolate", "tʃokolate"),
            ("gyoza", "dʒoθa"),
            ("rápido", "ʁapiðo"),
            ("hijo", "ixo"),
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
