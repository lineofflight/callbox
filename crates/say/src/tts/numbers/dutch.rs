//! Dutch numbers read as words: digits grouped by `.` or `,`, a decimal,
//! a percent sign, and the unit before the tens, as in eenentwintig.
//! Pocket reads Dutch through it (see `tts::pocket::text`), as its pack
//! says 12 as other words.

use super::Numbers;

const NUMBERS: Numbers = Numbers {
    cardinal,
    before: as_said,
    comma: "komma",
    point: "punt",
    percent: "procent",
};

const UNITS: [&str; 20] = [
    "nul",
    "een",
    "twee",
    "drie",
    "vier",
    "vijf",
    "zes",
    "zeven",
    "acht",
    "negen",
    "tien",
    "elf",
    "twaalf",
    "dertien",
    "veertien",
    "vijftien",
    "zestien",
    "zeventien",
    "achttien",
    "negentien",
];
const TENS: [&str; 10] = [
    "", "", "twintig", "dertig", "veertig", "vijftig", "zestig", "zeventig", "tachtig", "negentig",
];

/// `text` with its numbers written as Dutch words.
pub fn read_numbers(text: &str) -> String {
    NUMBERS.read(text)
}

/// A number agrees with no noun in Dutch.
fn as_said(words: &str, _noun: &str) -> String {
    words.to_string()
}

/// `n` in words: één alone, een in a longer number.
fn cardinal(n: u64) -> String {
    match n {
        0 => UNITS[0].into(),
        1 => "één".into(),
        _ => spelled(n),
    }
}

/// 1 and up. Below a thousand a number is one word, and so are its
/// thousands; a space follows duizend and the millions.
fn spelled(n: u64) -> String {
    let mut parts = Vec::new();
    let mut rest = n;
    for (scale, name) in [
        (1_000_000_000_000, "biljoen"),
        (1_000_000_000, "miljard"),
        (1_000_000, "miljoen"),
    ] {
        if rest >= scale {
            parts.push(format!("{} {name}", below_thousand(rest / scale)));
        }
        rest %= scale;
    }
    match rest / 1000 {
        0 => {}
        1 => parts.push("duizend".into()),
        q => parts.push(format!("{}duizend", below_thousand(q))),
    }
    if !rest.is_multiple_of(1000) {
        parts.push(below_thousand(rest % 1000));
    }
    parts.join(" ")
}

/// 1 to 999, as one word: driehonderdtweeënveertig.
fn below_thousand(n: u64) -> String {
    let (hundreds, rest) = (n / 100, n % 100);
    let mut out = match hundreds {
        0 => String::new(),
        1 => "honderd".into(),
        h => format!("{}honderd", UNITS[h as usize]),
    };
    if rest > 0 {
        out.push_str(&below_hundred(rest));
    }
    out
}

/// 1 to 99: the unit, en, then the tens; ën after a unit ending in e.
fn below_hundred(n: u64) -> String {
    let n = n as usize;
    let (tens, unit) = (n / 10, n % 10);
    match n {
        0..20 => UNITS[n].into(),
        _ if unit == 0 => TENS[tens].into(),
        _ => {
            let and = if UNITS[unit].ends_with('e') {
                "ën"
            } else {
                "en"
            };
            format!("{}{and}{}", UNITS[unit], TENS[tens])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cardinals_are_read_as_dutch_words() {
        for (n, want) in [
            (0, "nul"),
            (1, "één"),
            (12, "twaalf"),
            (19, "negentien"),
            (20, "twintig"),
            (21, "eenentwintig"),
            (22, "tweeëntwintig"),
            (23, "drieëntwintig"),
            (42, "tweeënveertig"),
            (88, "achtentachtig"),
            (99, "negenennegentig"),
            (100, "honderd"),
            (101, "honderdeen"),
            (112, "honderdtwaalf"),
            (342, "driehonderdtweeënveertig"),
            (1000, "duizend"),
            (1001, "duizend een"),
            (1500, "duizend vijfhonderd"),
            (2026, "tweeduizend zesentwintig"),
            (21_000, "eenentwintigduizend"),
            (1_000_000, "een miljoen"),
            (2_500_000, "twee miljoen vijfhonderdduizend"),
            (1_000_000_000, "een miljard"),
            (3_000_000_000_000, "drie biljoen"),
        ] {
            assert_eq!(cardinal(n), want, "{n}");
        }
    }

    #[test]
    fn digits_in_text_become_words() {
        for (text, want) in [
            (
                "Het script draait nu in 12 seconden.",
                "Het script draait nu in twaalf seconden.",
            ),
            ("Er zijn 3 tests mislukt.", "Er zijn drie tests mislukt."),
            ("42 verzoeken", "tweeënveertig verzoeken"),
            ("1.000 gebruikers", "duizend gebruikers"),
            ("3,5 seconden", "drie komma vijf seconden"),
            ("versie 2.5", "versie twee punt vijf"),
            ("een winst van 50%", "een winst van vijftig procent"),
            ("1 test", "één test"),
        ] {
            assert_eq!(read_numbers(text), want, "{text}");
        }
    }
}
