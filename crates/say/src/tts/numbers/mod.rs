//! Numbers read as words, a reader a language. Pocket reads French,
//! German, Spanish, Portuguese, Italian and Dutch digits through theirs, as
//! their packs stumble over digits (see `tts::pocket::text`), and the round
//! trips score what the ear hears with them; English reads its own, and
//! the round trips' reader of it is in the tests. `Numbers` is the reader
//! all but Spanish share: digits grouped in thousands by `.` or `,`, or in
//! lakhs as 1,00,000, a decimal separator, a version such as 1.2.3, a
//! letter glued before them and a percent sign after. Spanish has its own.

pub mod dutch;
pub mod french;
pub mod german;
pub mod italian;
pub mod portuguese;
pub mod spanish;

use regex::Regex;
use std::sync::LazyLock;

/// Digits, grouped by `.` or `,`, with any letter glued before them and a
/// percent sign after.
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\p{L})?([0-9]+(?:[.,][0-9]+)*)( ?%)?").unwrap());

/// Numbers from here up are read digit by digit.
pub const TOO_BIG: u64 = 1_000_000_000_000_000;

/// How a language says numbers.
pub struct Numbers {
    /// `n`, below `TOO_BIG`, in words.
    pub cardinal: fn(u64) -> String,
    /// A whole number's words as said before `noun`, agreeing with it.
    pub before: fn(&str, &str) -> String,
    /// What `,` and `.` are called between two numbers.
    pub comma: &'static str,
    pub point: &'static str,
    /// Said after a number with a percent sign.
    pub percent: &'static str,
}

impl Numbers {
    /// `text` with its numbers written as words.
    pub fn read(&self, text: &str) -> String {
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
            out.push_str(&self.number(&c[2], next_word(rest).filter(|_| !percent)));
            if percent {
                out.push(' ');
                out.push_str(self.percent);
            }
            if rest.starts_with(char::is_alphabetic) {
                out.push(' ');
            }
            last = whole.end();
        }
        out.push_str(&text[last..]);
        out
    }

    /// `digits` one by one: 007 is zero, zero, seven.
    fn digit_by_digit(&self, digits: &str) -> String {
        let words: Vec<String> = digits
            .bytes()
            .map(|b| (self.cardinal)(u64::from(b - b'0')))
            .collect();
        words.join(" ")
    }

    /// A whole number, agreeing with `noun` when one comes after it.
    fn integer(&self, digits: &str, noun: Option<&str>) -> String {
        let leading_zero = digits.len() > 1 && digits.starts_with('0');
        let n = match digits.parse::<u64>() {
            Ok(n) if n < TOO_BIG && !leading_zero => n,
            _ => return self.digit_by_digit(digits),
        };
        let words = (self.cardinal)(n);
        match noun {
            Some(noun) => (self.before)(&words, noun),
            None => words,
        }
    }

    /// The digits after a decimal separator: as a number, unless they lead
    /// with a zero or run past two.
    fn fraction(&self, digits: &str) -> String {
        if digits.starts_with('0') || digits.len() > 2 {
            self.digit_by_digit(digits)
        } else {
            self.integer(digits, None)
        }
    }

    fn separator(&self, c: char) -> &'static str {
        if c == ',' { self.comma } else { self.point }
    }

    /// A run of digits and separators. Groups of three after one to three
    /// digits, or of two before a last three, are thousands, as in 1.000,
    /// 1,500,000 or 1,00,000; a last separator of the other kind, or a
    /// lone one, is the decimal point.
    fn number(&self, token: &str, noun: Option<&str>) -> String {
        let groups: Vec<&str> = token.split(['.', ',']).collect();
        let seps: Vec<char> = token.chars().filter(|c| matches!(c, '.' | ',')).collect();
        let Some((&last, init)) = seps.split_last() else {
            return self.integer(token, noun);
        };
        if seps.iter().all(|&s| s == last) && thousands(&groups) {
            return self.integer(&groups.concat(), noun);
        }
        let (whole, frac) = groups.split_at(groups.len() - 1);
        if init.iter().all(|&s| s != last && s == init[0]) && thousands(whole) {
            return format!(
                "{} {} {}",
                self.integer(&whole.concat(), None),
                self.separator(last),
                self.fraction(frac[0])
            );
        }
        // A version such as 1.2.3.
        let parts: Vec<String> = groups.iter().map(|g| self.integer(g, None)).collect();
        parts.join(&format!(" {} ", self.separator(last)))
    }
}

/// Whether `groups` of digits are one number grouped in thousands, or in
/// the lakhs and crores of 1,00,00,000. Thousands never lead with a zero.
pub fn thousands(groups: &[&str]) -> bool {
    let (first, rest) = (groups[0], &groups[1..]);
    if first.starts_with('0') {
        return rest.is_empty();
    }
    let western = first.len() <= 3 && rest.iter().all(|g| g.len() == 3);
    let indian = rest.len() >= 2
        && first.len() <= 2
        && rest.last().is_some_and(|g| g.len() == 3)
        && rest[..rest.len() - 1].iter().all(|g| g.len() == 2);
    western || indian
}

/// The word `rest` opens with, after a space.
fn next_word(rest: &str) -> Option<&str> {
    let rest = rest.strip_prefix(' ')?;
    let end = rest
        .find(|c: char| !c.is_alphabetic())
        .unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn angled(n: u64) -> String {
        format!("<{n}>")
    }

    fn tagged(words: &str, noun: &str) -> String {
        format!("{words}+{noun}")
    }

    fn plain(words: &str, _: &str) -> String {
        words.to_string()
    }

    const TOY: Numbers = Numbers {
        cardinal: angled,
        before: plain,
        comma: "comma",
        point: "point",
        percent: "percent",
    };

    #[test]
    fn digits_in_text_become_the_languages_words() {
        for (text, want) in [
            ("Il y a 3 tests.", "Il y a <3> tests."),
            ("En 2026 y 15", "En <2026> y <15>"),
            ("sans chiffres", "sans chiffres"),
            ("versione v2", "versione v <2>"),
            ("x2y", "x <2> y"),
            ("un 50% en moins", "un <50> percent en moins"),
            ("50 %", "<50> percent"),
        ] {
            assert_eq!(TOY.read(text), want, "{text}");
        }
    }

    #[test]
    fn groups_of_three_are_thousands_and_a_last_other_separator_a_decimal_point() {
        for (text, want) in [
            ("1.000", "<1000>"),
            ("1,500,000", "<1500000>"),
            ("1.500.000,25", "<1500000> comma <25>"),
            ("3,5", "<3> comma <5>"),
            ("2.5", "<2> point <5>"),
            ("3,05", "<3> comma <0> <5>"),
            // Thousands never lead with a zero.
            ("0,125", "<0> comma <1> <2> <5>"),
            ("1.2.3", "<1> point <2> point <3>"),
        ] {
            assert_eq!(TOY.read(text), want, "{text}");
        }
    }

    #[test]
    fn lakhs_and_crores_are_grouped_by_two() {
        assert_eq!(TOY.read("1,00,000"), "<100000>");
        assert_eq!(TOY.read("12,34,56,789"), "<123456789>");
    }

    #[test]
    fn a_leading_zero_or_a_number_past_the_billions_is_read_digit_by_digit() {
        assert_eq!(TOY.read("007"), "<0> <0> <7>");
        assert_eq!(
            TOY.read("1234567890123456"),
            "<1> <2> <3> <4> <5> <6> <7> <8> <9> <0> <1> <2> <3> <4> <5> <6>"
        );
    }

    #[test]
    fn a_whole_number_agrees_with_the_word_after_it() {
        let numbers = Numbers {
            before: tagged,
            ..TOY
        };
        assert_eq!(numbers.read("1 erro"), "<1>+erro erro");
        assert_eq!(numbers.read("1."), "<1>.");
        assert_eq!(numbers.read("2,5 horas"), "<2> comma <5> horas");
        assert_eq!(numbers.read("50% casi"), "<50> percent casi");
    }
}
