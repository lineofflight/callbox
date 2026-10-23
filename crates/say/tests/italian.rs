//! Italian through Charsiu and Kokoro's `if_sara`, heard back by Whisper
//! set to Italian.

mod common;

use common::{Held, assert_no_worse, round_trip};
use say::language::Language;
use say::tts::italian::read_numbers;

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

/// The rates measured with Italian's mapping, against espeak's 1.7% and
/// 1.3%: no word missed through ONNX Runtime. Through Core ML, one in the
/// first sentence's 12: ho, heard as o.
const MAIN: Held = Held {
    onnx: 0.0,
    coreml: 1.0 / 12.0 / 5.0,
};
const HARD_NOW: Held = Held::same(0.0);

#[test]
#[ignore = "needs the Kokoro and Whisper models and the if_sara voice"]
fn italian_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::Italian, "it", &SENTENCES, read_numbers);
    let hard = round_trip(Language::Italian, "it_hard", &HARD, read_numbers);
    assert_no_worse(main, MAIN);
    assert_no_worse(hard, HARD_NOW);
}
