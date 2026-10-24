//! Spanish numbers read as words: digits grouped by `.` or `,`, a
//! decimal, a percent sign, and uno agreeing with the noun after it. For
//! the round trips to score what the ear writes: Pocket reads Spanish
//! digits itself.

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

#[cfg(test)]
mod tests {
    use super::*;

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
}
