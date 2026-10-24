//! Italian through Pocket's `giovanni`, heard back by listen's Parakeet v3.

mod common;

use common::{Held, assert_held, round_trip};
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

/// The rates measured through Core ML on Kyutai's 6-layer model, and
/// through ONNX on Linux, the mean of two runs each, its digits read as
/// words first (see `tts::pocket::text`). Missed: JSON, 3 test heard as
/// one word, file, and a word dropped at a sentence's start; through ONNX
/// also database, heard as data in both runs, and a word dropped
/// mid-sentence.
const MAIN: Held = Held {
    coreml: 0.008333333333333333,
    onnx: 0.03833333333333333,
};
const HARD_NOW: Held = Held {
    coreml: 0.10590409590409591,
    onnx: 0.07725940725940725,
};

#[test]
#[ignore = "needs the Pocket packs and listen's model"]
fn italian_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::Italian, "it", &SENTENCES, read_numbers);
    let hard = round_trip(Language::Italian, "it_hard", &HARD, read_numbers);
    assert_held(Language::Italian, main, MAIN);
    assert_held(Language::Italian, hard, HARD_NOW);
}
