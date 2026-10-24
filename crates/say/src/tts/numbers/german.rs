//! German numbers read as words: digits grouped by `.` or `,`, a decimal,
//! a percent sign, and the unit before the tens, as in einundzwanzig.
//! Pocket reads German through it (see `tts::pocket::text`), as its pack
//! says 12 as other words.

use super::Numbers;

const NUMBERS: Numbers = Numbers {
    cardinal,
    before: one_before,
    comma: "Komma",
    point: "Punkt",
    percent: "Prozent",
};

const UNITS: [&str; 20] = [
    "null",
    "eins",
    "zwei",
    "drei",
    "vier",
    "fünf",
    "sechs",
    "sieben",
    "acht",
    "neun",
    "zehn",
    "elf",
    "zwölf",
    "dreizehn",
    "vierzehn",
    "fünfzehn",
    "sechzehn",
    "siebzehn",
    "achtzehn",
    "neunzehn",
];
const TENS: [&str; 10] = [
    "", "", "zwanzig", "dreißig", "vierzig", "fünfzig", "sechzig", "siebzig", "achtzig", "neunzig",
];

/// `text` with its numbers written as German words.
pub fn read_numbers(text: &str) -> String {
    NUMBERS.read(text)
}

/// One before a noun is ein, the nearest a reader without the noun's
/// gender gets to ein Test and eine Datei alike.
fn one_before(words: &str, _noun: &str) -> String {
    if words == "eins" {
        "ein".into()
    } else {
        words.to_string()
    }
}

/// `n` in words.
fn cardinal(n: u64) -> String {
    if n == 0 { UNITS[0].into() } else { spelled(n) }
}

/// 1 and up: one word below a million, as German writes it, and the
/// millions and up nouns of their own.
fn spelled(n: u64) -> String {
    let mut parts = Vec::new();
    let mut rest = n;
    for (scale, one, many) in [
        (1_000_000_000_000_000, "Billiarde", "Billiarden"),
        (1_000_000_000_000, "Billion", "Billionen"),
        (1_000_000_000, "Milliarde", "Milliarden"),
        (1_000_000, "Million", "Millionen"),
    ] {
        match rest / scale {
            0 => {}
            1 => parts.push(format!("eine {one}")),
            q => parts.push(format!("{} {many}", before_scale(q))),
        }
        rest %= scale;
    }
    let mut word = match rest / 1000 {
        0 => String::new(),
        1 => "tausend".into(),
        q => format!("{}tausend", before_scale(q)),
    };
    if !rest.is_multiple_of(1000) {
        word.push_str(&below_thousand(rest % 1000));
    }
    if !word.is_empty() {
        parts.push(word);
    }
    parts.join(" ")
}

/// 1 to 999 before tausend or a million: ending in ein, not eins.
fn before_scale(n: u64) -> String {
    let words = below_thousand(n);
    match words.strip_suffix("eins") {
        Some(start) => format!("{start}ein"),
        None => words,
    }
}

/// 1 to 999, as one word: dreihundertzweiundvierzig.
fn below_thousand(n: u64) -> String {
    let (hundreds, rest) = (n / 100, n % 100);
    let mut out = match hundreds {
        0 => String::new(),
        1 => "hundert".into(),
        h => format!("{}hundert", UNITS[h as usize]),
    };
    if rest > 0 {
        out.push_str(&below_hundred(rest));
    }
    out
}

/// 1 to 99: the unit, und, then the tens; ein as a unit.
fn below_hundred(n: u64) -> String {
    let n = n as usize;
    let (tens, unit) = (n / 10, n % 10);
    match n {
        0..20 => UNITS[n].into(),
        _ if unit == 0 => TENS[tens].into(),
        _ => {
            let unit = if unit == 1 { "ein" } else { UNITS[unit] };
            format!("{unit}und{}", TENS[tens])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cardinals_are_read_as_german_words() {
        for (n, want) in [
            (0, "null"),
            (1, "eins"),
            (12, "zwölf"),
            (16, "sechzehn"),
            (17, "siebzehn"),
            (19, "neunzehn"),
            (20, "zwanzig"),
            (21, "einundzwanzig"),
            (30, "dreißig"),
            (42, "zweiundvierzig"),
            (88, "achtundachtzig"),
            (99, "neunundneunzig"),
            (100, "hundert"),
            (101, "hunderteins"),
            (112, "hundertzwölf"),
            (342, "dreihundertzweiundvierzig"),
            (1000, "tausend"),
            (1001, "tausendeins"),
            (1500, "tausendfünfhundert"),
            (2026, "zweitausendsechsundzwanzig"),
            (21_000, "einundzwanzigtausend"),
            (101_000, "hunderteintausend"),
            (1_000_000, "eine Million"),
            (2_500_000, "zwei Millionen fünfhunderttausend"),
            (1_000_000_000, "eine Milliarde"),
            (3_000_000_000_000, "drei Billionen"),
            (1_000_000_000_000_000, "eine Billiarde"),
        ] {
            assert_eq!(cardinal(n), want, "{n}");
        }
    }

    #[test]
    fn digits_in_text_become_words() {
        for (text, want) in [
            (
                "Das Skript läuft jetzt in 12 Sekunden.",
                "Das Skript läuft jetzt in zwölf Sekunden.",
            ),
            (
                "In den Protokollen stehen 42 Anfragen.",
                "In den Protokollen stehen zweiundvierzig Anfragen.",
            ),
            ("1.000 Benutzer", "tausend Benutzer"),
            ("3,5 Sekunden", "drei Komma fünf Sekunden"),
            ("Version 2.5", "Version zwei Punkt fünf"),
            ("bei 80% Last", "bei achtzig Prozent Last"),
            ("1 Test", "ein Test"),
            ("Es ist 1.", "Es ist eins."),
        ] {
            assert_eq!(read_numbers(text), want, "{text}");
        }
    }
}
