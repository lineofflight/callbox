//! German through Pocket's `juergen`, heard back by listen's Parakeet v3.

mod common;

use common::{Held, assert_held, round_trip, wer};
use say::language::Language;
use say::tts::numbers::german::read_numbers;

/// As an agent speaks, the bake-off's sentence first, one with a number.
const SENTENCES: [&str; 5] = [
    "Ich habe den Fehler gefunden, und die Tests laufen wieder durch.",
    "Die neue Version ist fertig, aber ich möchte zuerst die Dokumentation aktualisieren.",
    "Das Skript läuft jetzt in 12 Sekunden statt in fast einer ganzen Minute.",
    "Der Fehler war ein Wettlauf zwischen zwei Threads, nicht der Parser.",
    "Soll ich die Änderungen in den Hauptzweig übernehmen, oder willst du sie zuerst selbst ansehen?",
];

/// Tech words, long compounds and numbers.
const HARD: [&str; 5] = [
    "Ich habe den Docker-Container neu gestartet, und der Server antwortet wieder.",
    "Der API-Aufruf liefert ein leeres JSON, wenn der Benutzer keine Rechte hat.",
    "In den Protokollen stehen 42 fehlgeschlagene Anfragen seit gestern Abend.",
    "Die Konfigurationsdatei liegt im Hauptverzeichnis, neben dem Startskript.",
    "3 Tests im Zahlungsmodul schlagen fehl; ich kümmere mich sofort darum.",
];

/// The rates measured through Core ML on Kyutai's 6-layer model, and
/// through ONNX on Linux, the mean of two runs each, its digits read as
/// words first (see `tts::pocket::text`). Missed: Threads and JSON, and
/// Docker-Container, which the ear writes as one word; through ONNX, whose
/// hard rate is three times Core ML's, also API, Startskript heard as
/// Staatskript, and once 42 said twice.
const MAIN: Held = Held {
    coreml: 0.01818181818181818,
    onnx: 0.01818181818181818,
};
const HARD_NOW: Held = Held {
    coreml: 0.03205128205128205,
    onnx: 0.09671911421911422,
};

#[test]
fn numbers_count_as_the_speech_says_them() {
    let wer = |said, heard| wer(said, heard, read_numbers);
    assert_eq!(wer("in 12 Sekunden", "in zwölf Sekunden"), 0.0);
    assert_eq!(
        wer("42 fehlgeschlagene", "zweiundvierzig fehlgeschlagene"),
        0.0
    );
    assert_eq!(wer("42 fehlgeschlagene", "42 fehlgeschlagene"), 0.0);
    assert_eq!(wer("in 12 Sekunden", "in einer Sekunde"), 2.0 / 3.0);
}

#[test]
#[ignore = "needs the Pocket packs and listen's model"]
fn german_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::German, "de", &SENTENCES, read_numbers);
    let hard = round_trip(Language::German, "de_hard", &HARD, read_numbers);
    assert_held(Language::German, main, MAIN);
    assert_held(Language::German, hard, HARD_NOW);
}
