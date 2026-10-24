//! Dutch through Pocket's `daan`, heard back by listen's Parakeet v3.

mod common;

use common::{Held, assert_held, round_trip, wer};
use say::language::Language;
use say::tts::numbers::dutch::read_numbers;

/// As an agent speaks, the bake-off's sentence first, one with a number.
const SENTENCES: [&str; 5] = [
    "Ik heb de bug gevonden en de tests slagen weer.",
    "De nieuwe versie staat klaar, maar ik wil eerst de documentatie nog even bijwerken.",
    "Het script draait nu in 12 seconden in plaats van bijna een volle minuut.",
    "Er zat een fout in de configuratie, waardoor de server bij het opstarten steeds vastliep.",
    "Zal ik de wijzigingen samenvoegen met de hoofdtak, of wil je ze eerst zelf bekijken?",
];

/// Numbers, tech words and long compounds.
const HARD: [&str; 5] = [
    "Er zijn 3 tests mislukt in de betalingsmodule; ik los ze meteen op.",
    "Ik heb de opdracht uitgevoerd en de Docker-container is zonder problemen opnieuw opgestart.",
    "De API geeft een lege JSON terug als de gebruiker geen rechten heeft.",
    "De logbestanden laten zien dat 42 verzoeken sinds gisteravond zijn mislukt.",
    "Het configuratiebestand staat in de hoofdmap, naast het opstartscript.",
];

/// The rates first measured through Core ML, and through ONNX on Linux,
/// the mean of two runs each, its digits read as words first (see
/// `tts::pocket::text`). Most of what is missed is the ear's: a compound
/// heard as two words or two as one, and JSON; through ONNX also tests
/// heard as test.
const MAIN: Held = Held {
    coreml: 0.01,
    onnx: 0.026666666666666672,
};
const HARD_NOW: Held = Held {
    coreml: 0.10378510378510378,
    onnx: 0.07387057387057386,
};

#[test]
fn numbers_count_as_the_speech_says_them() {
    let wer = |said, heard| wer(said, heard, read_numbers);
    assert_eq!(wer("in 12 seconden", "in twaalf seconden"), 0.0);
    assert_eq!(wer("42 verzoeken", "tweeënveertig verzoeken"), 0.0);
    assert_eq!(wer("42 verzoeken", "42 verzoeken"), 0.0);
    assert_eq!(wer("in 12 seconden", "in een seconde"), 2.0 / 3.0);
}

#[test]
#[ignore = "needs the Pocket packs and listen's model"]
fn dutch_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::Dutch, "nl", &SENTENCES, read_numbers);
    let hard = round_trip(Language::Dutch, "nl_hard", &HARD, read_numbers);
    assert_held(Language::Dutch, main, MAIN);
    assert_held(Language::Dutch, hard, HARD_NOW);
}
