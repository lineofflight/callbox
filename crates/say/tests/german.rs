//! German through Pocket's `juergen`, heard back by listen's Parakeet v3.

mod common;

use common::{Held, as_is, assert_no_worse, round_trip};
use say::language::Language;

/// As an agent speaks, the bake-off's sentence first; numbers in words, as
/// German has no reader of its own.
const SENTENCES: [&str; 5] = [
    "Ich habe den Fehler gefunden, und die Tests laufen wieder durch.",
    "Die neue Version ist fertig, aber ich möchte zuerst die Dokumentation aktualisieren.",
    "Das Skript läuft jetzt in zwölf Sekunden statt in fast einer ganzen Minute.",
    "Der Fehler war ein Wettlauf zwischen zwei Threads, nicht der Parser.",
    "Soll ich die Änderungen in den Hauptzweig übernehmen, oder willst du sie zuerst selbst ansehen?",
];

/// Tech words, long compounds and numbers.
const HARD: [&str; 5] = [
    "Ich habe den Docker-Container neu gestartet, und der Server antwortet wieder.",
    "Der API-Aufruf liefert ein leeres JSON, wenn der Benutzer keine Rechte hat.",
    "In den Protokollen stehen zweiundvierzig fehlgeschlagene Anfragen seit gestern Abend.",
    "Die Konfigurationsdatei liegt im Hauptverzeichnis, neben dem Startskript.",
    "Drei Tests im Zahlungsmodul schlagen fehl; ich kümmere mich sofort darum.",
];

/// The rates first measured through Core ML, the mean of two runs; Task 8
/// fills in ONNX. Most of what is missed is the first sentence of each set
/// in the first run, which the pack says as 11 s of hum and never ends;
/// then JSON and a word dropped at a sentence's start.
const MAIN: Held = Held {
    coreml: 0.1290909090909091,
    onnx: f64::NAN,
};
const HARD_NOW: Held = Held {
    coreml: 0.1959265734265734,
    onnx: f64::NAN,
};

#[test]
#[ignore = "needs the Pocket packs and listen's model"]
fn german_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::German, "de", &SENTENCES, as_is);
    let hard = round_trip(Language::German, "de_hard", &HARD, as_is);
    assert_no_worse(main, MAIN);
    assert_no_worse(hard, HARD_NOW);
}
