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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_with_and_without_cents() {
        assert_eq!(normalize("$5.99"), "five dollars and ninety nine cents");
        assert_eq!(normalize("$1"), "one dollar");
        assert_eq!(
            normalize("$1,200.01"),
            "one thousand two hundred dollars and one cent"
        );
    }

    #[test]
    fn decimal_money_and_percent() {
        assert_eq!(normalize("$19.5"), "nineteen dollars and fifty cents");
        assert_eq!(normalize("$5.9"), "five dollars and ninety cents");
        assert_eq!(normalize("$0.50"), "zero dollars and fifty cents");
        assert_eq!(normalize("97.5%"), "ninety seven point five percent");
    }

    #[test]
    fn percent_and_decimals() {
        assert_eq!(normalize("50%"), "fifty percent");
        assert_eq!(normalize("3.14"), "three point one four");
        assert_eq!(normalize("0.5"), "zero point five");
    }

    #[test]
    fn integers_with_separators() {
        assert_eq!(normalize("1,234"), "one thousand two hundred thirty four");
        assert_eq!(normalize("100"), "one hundred");
        assert_eq!(normalize("2026"), "two thousand twenty six");
        assert_eq!(normalize("1000000"), "one million");
    }

    /// Asserts each text is normalised to the words beside it.
    fn check(cases: &[(&str, &str)]) {
        for &(text, want) in cases {
            assert_eq!(normalize(text), want, "{text}");
        }
    }

    #[test]
    fn an_ordinal_is_read_as_one() {
        check(&[
            ("the 2nd test", "the second test"),
            ("1st", "first"),
            ("3rd", "third"),
            ("4th", "fourth"),
            ("5th", "fifth"),
            ("8th", "eighth"),
            ("9th", "ninth"),
            ("10th", "tenth"),
            ("11th", "eleventh"),
            ("12th", "twelfth"),
            ("13th", "thirteenth"),
            ("20th", "twentieth"),
            ("21st", "twenty first"),
            ("22nd", "twenty second"),
            ("23rd", "twenty third"),
            ("40th", "fortieth"),
            ("100th", "one hundredth"),
            ("101st", "one hundred first"),
            ("112th", "one hundred twelfth"),
            ("1,000th", "one thousandth"),
            ("the 1ST and the 2ND.", "the first and the second."),
        ]);
        // Letters that only begin a word end no ordinal.
        assert!(!normalize("1stuff").contains("first"));
    }

    #[test]
    fn a_minus_sign_before_a_number_is_read() {
        check(&[
            ("exit code -1", "exit code minus one"),
            ("-1", "minus one"),
            ("(-40)", "(minus forty)"),
            ("−3", "minus three"),
            ("-0.5", "minus zero point five"),
            ("down to -12.75", "down to minus twelve point seven five"),
            ("-5%", "minus five percent"),
            ("-$5", "minus five dollars"),
            // A hyphen inside a word, between numbers or alone is no sign.
            ("large-v3-turbo", "large-v three-turbo"),
            ("2026-10-08", "two thousand twenty six-ten-eight"),
            ("3-5", "three-five"),
            ("- 5", "- five"),
        ]);
    }

    #[test]
    fn commas_group_thousands_before_a_decimal_point_too() {
        check(&[
            ("1,234.5", "one thousand two hundred thirty four point five"),
            (
                "12,345.67",
                "twelve thousand three hundred forty five point six seven",
            ),
            (
                "1,234,567.89",
                "one million two hundred thirty four thousand five hundred sixty seven point eight nine",
            ),
            (
                "1,234,567",
                "one million two hundred thirty four thousand five hundred sixty seven",
            ),
            ("12,345", "twelve thousand three hundred forty five"),
            (
                "-1,234.5",
                "minus one thousand two hundred thirty four point five",
            ),
            (
                "1,234.5%",
                "one thousand two hundred thirty four point five percent",
            ),
        ]);
    }

    #[test]
    fn lakhs_and_crores_are_one_number_too() {
        check(&[
            ("1,00,000", "one hundred thousand"),
            (
                "12,34,567",
                "one million two hundred thirty four thousand five hundred sixty seven",
            ),
            ("1,00,000.5", "one hundred thousand point five"),
        ]);
    }

    #[test]
    fn a_comma_after_a_number_in_a_list_stays() {
        check(&[
            (
                "ports 80, 443 and 8080",
                "ports eighty, four hundred forty three and eight thousand eighty",
            ),
            ("1, 2, 3", "one, two, three"),
            ("In 2026, we", "In two thousand twenty six, we"),
            ("1.5, 2.5", "one point five, two point five"),
            ("$5, please", "five dollars, please"),
            // Commas that group nothing in thousands list numbers too.
            ("rows 1,2 and 5", "rows one, two and five"),
            (
                "2025,2026",
                "two thousand twenty five, two thousand twenty six",
            ),
            ("1,2345", "one, two thousand three hundred forty five"),
        ]);
    }

    #[test]
    fn digits_inside_words_and_plain_text() {
        assert_eq!(normalize("large-v3-turbo"), "large-v three-turbo");
        assert_eq!(normalize("no numbers here"), "no numbers here");
        assert_eq!(normalize(""), "");
    }

    #[test]
    fn huge_numbers_are_left_alone() {
        let big = "12345678901234567890";
        assert_eq!(normalize(big), big);
    }
}
