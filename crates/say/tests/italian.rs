//! Italian through Pocket's `giovanni`, heard back by listen's Parakeet v3.

mod common;

use common::{Held, assert_no_worse, round_trip};
use say::language::Language;
use say::tts::numbers::italian::read_numbers;

const SENTENCES: [&str; 5] = [
    "Fatto, ho corretto il test e caricato la modifica sul ramo principale.",
    "Ho controllato il codice e ho trovato un errore nella funzione che calcola le tasse.",
    "I test ora passano, ma il rilascio richiede più tempo del solito.",
    "Vuoi che aggiorni le dipendenze prima di aprire la richiesta di modifica?",
    "Non sono riuscito a connettermi al database, quindi riprovo tra un minuto.",
];

/// Numbers, tech words, and stress spelling doesn't show: pagine,
/// caricano.
const HARD: [&str; 5] = [
    "Ci sono 3 test falliti nel modulo dei pagamenti; li sistemo subito.",
    "Ho eseguito il comando e il container Docker si è riavviato senza problemi.",
    "La chiamata all'API restituisce un JSON vuoto quando l'utente non ha i permessi.",
    "I log mostrano che 42 richieste sono fallite da ieri sera.",
    "Le pagine si caricano lentamente; dagli un'occhiata al file di configurazione quando puoi.",
];

/// The rates first measured through Core ML, the mean of two runs; Task 8
/// fills in ONNX. Missed: 42, said as quanta due, JSON, and a word or two
/// dropped at a sentence's start.
const MAIN: Held = Held {
    coreml: 0.058333333333333334,
    onnx: f64::NAN,
};
const HARD_NOW: Held = Held {
    coreml: 0.18136363636363634,
    onnx: f64::NAN,
};

#[test]
#[ignore = "needs the Pocket packs and listen's model"]
fn italian_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::Italian, "it", &SENTENCES, read_numbers);
    let hard = round_trip(Language::Italian, "it_hard", &HARD, read_numbers);
    assert_no_worse(main, MAIN);
    assert_no_worse(hard, HARD_NOW);
}
