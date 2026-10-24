//! The English reader the round trips score with (`common::numbers`),
//! tested once here rather than in each round trip that includes it.

mod common;

use common::numbers::english::normalize;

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
