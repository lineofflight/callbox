//! English numbers read as words, for the round trips to score what the
//! ear writes: Pocket reads English digits itself, dates and versions
//! better than this does. Order matters: a minus sign is
//! read first, and commas that list numbers are told from those that
//! group one in thousands; then money owns the `$` and decimal, then
//! percent, then bare decimals, then remaining integers and ordinals.

use regex::{Captures, Regex};
use say::tts::numbers::thousands;
use std::sync::LazyLock;

// A hyphen or minus sign that begins a word, before a number or its `$`.
static SIGN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(^|[\s(\[{"'“‘])[-−](\$?[0-9])"#).unwrap());
// Digits with commas between them: one number, or several in a list.
static COMMAS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]+(?:,[0-9]+)+").unwrap());
// From here a number takes commas only between its digits, where by now
// they group it in thousands or lakhs: a comma after it stays, the pause
// it is.
static MONEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$([0-9]+(?:,[0-9]+)*)(?:\.([0-9]{1,2}))?").unwrap());
static PERCENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([0-9]+(?:,[0-9]+)*(?:\.[0-9]+)?)%").unwrap());
static DECIMAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([0-9]+(?:,[0-9]+)*)\.([0-9]+)").unwrap());
// A letter glued to the digits gets a space so "v3" is spoken "v three".
// An ordinal's ending after them, as in 2nd, makes the number one.
static INTEGER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"([A-Za-z])?([0-9]+(?:,[0-9]+)*)(?:((?i:st|nd|rd|th))\b)?").unwrap()
});

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
const SCALES: [(u64, &str); 4] = [
    (1_000_000_000_000, "trillion"),
    (1_000_000_000, "billion"),
    (1_000_000, "million"),
    (1_000, "thousand"),
];

/// Convert fractional digits to words, one digit per word.
fn fraction_words(digits: &str) -> String {
    let words: Vec<&str> = digits.bytes().map(|b| ONES[(b - b'0') as usize]).collect();
    words.join(" ")
}

pub fn normalize(text: &str) -> String {
    let s = SIGN.replace_all(text, "${1}minus ${2}");
    let s = COMMAS.replace_all(&s, |c: &Captures| {
        let groups: Vec<&str> = c[0].split(',').collect();
        if thousands(&groups) {
            c[0].to_string()
        } else {
            groups.join(", ")
        }
    });
    let s = MONEY.replace_all(&s, |c: &Captures| {
        let Some(dollars) = int_of(&c[1]) else {
            return c[0].to_string();
        };
        let cents = c
            .get(2)
            .map(|m| m.as_str())
            .and_then(|s| {
                if s.len() == 1 {
                    int_of(s).map(|n| n * 10)
                } else {
                    int_of(s)
                }
            })
            .unwrap_or(0);
        let mut out = format!(
            "{} dollar{}",
            cardinal(dollars),
            if dollars == 1 { "" } else { "s" }
        );
        if cents > 0 {
            out.push_str(&format!(
                " and {} cent{}",
                cardinal(cents),
                if cents == 1 { "" } else { "s" }
            ));
        }
        out
    });
    let s = PERCENT.replace_all(&s, |c: &Captures| {
        let percent_str = &c[1];
        if let Some(dot_pos) = percent_str.find('.') {
            let whole_part = &percent_str[..dot_pos];
            let frac_part = &percent_str[dot_pos + 1..];
            match int_of(whole_part) {
                Some(whole) => {
                    format!(
                        "{} point {} percent",
                        cardinal(whole),
                        fraction_words(frac_part)
                    )
                }
                None => c[0].to_string(),
            }
        } else {
            match int_of(percent_str) {
                Some(n) => format!("{} percent", cardinal(n)),
                None => c[0].to_string(),
            }
        }
    });
    let s = DECIMAL.replace_all(&s, |c: &Captures| match int_of(&c[1]) {
        Some(whole) => {
            format!("{} point {}", cardinal(whole), fraction_words(&c[2]))
        }
        None => c[0].to_string(),
    });
    INTEGER
        .replace_all(&s, |c: &Captures| {
            let Some(n) = int_of(&c[2]) else {
                return c[0].to_string();
            };
            let words = if c.get(3).is_some() {
                ordinal(n)
            } else {
                cardinal(n)
            };
            match c.get(1) {
                Some(letter) => format!("{} {words}", letter.as_str()),
                None => words,
            }
        })
        .into_owned()
}

/// Parse digits with optional thousands separators. `None` above u64 range
/// or above 999 trillion, which stays as digits.
fn int_of(digits: &str) -> Option<u64> {
    let n: u64 = digits.replace(',', "").parse().ok()?;
    (n < 1_000_000_000_000_000).then_some(n)
}

/// `n` as an ordinal: its cardinal with the last word made ordinal, as in
/// twenty first.
fn ordinal(n: u64) -> String {
    let words = cardinal(n);
    let (head, last) = words.split_at(words.rfind(' ').map_or(0, |at| at + 1));
    let last = match last {
        "one" => "first".to_string(),
        "two" => "second".to_string(),
        "three" => "third".to_string(),
        "five" => "fifth".to_string(),
        "eight" => "eighth".to_string(),
        "nine" => "ninth".to_string(),
        "twelve" => "twelfth".to_string(),
        _ => match last.strip_suffix('y') {
            Some(tens) => format!("{tens}ieth"),
            None => format!("{last}th"),
        },
    };
    format!("{head}{last}")
}

fn cardinal(n: u64) -> String {
    if n < 20 {
        return ONES[n as usize].to_string();
    }
    if n < 100 {
        let (t, o) = (n / 10, n % 10);
        return if o == 0 {
            TENS[t as usize].to_string()
        } else {
            format!("{} {}", TENS[t as usize], ONES[o as usize])
        };
    }
    if n < 1000 {
        let (h, rest) = (n / 100, n % 100);
        return if rest == 0 {
            format!("{} hundred", ONES[h as usize])
        } else {
            format!("{} hundred {}", ONES[h as usize], cardinal(rest))
        };
    }
    for (scale, name) in SCALES {
        if n >= scale {
            let (head, rest) = (n / scale, n % scale);
            return if rest == 0 {
                format!("{} {}", cardinal(head), name)
            } else {
                format!("{} {} {}", cardinal(head), name, cardinal(rest))
            };
        }
    }
    unreachable!("all u64 below the int_of cap are covered")
}
