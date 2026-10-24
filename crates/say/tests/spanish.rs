//! Spanish through Pocket's `lola`, heard back by listen's Parakeet v3.
//! The sentences are the spike's.

mod common;

use common::{Held, assert_held, round_trip, wer};
use say::language::Language;
use say::tts::numbers::spanish::read_numbers;

const SENTENCES: [&str; 5] = [
    "Listo, he corregido la prueba y subido el cambio a la rama de staging.",
    "He revisado el código y encontré un error en la función que calcula los impuestos.",
    "Las pruebas pasan ahora, pero el despliegue tarda más de lo habitual.",
    "¿Quieres que actualice las dependencias antes de abrir la solicitud de cambios?",
    "No he podido conectar con la base de datos, así que voy a reintentarlo en un minuto.",
];

/// The spike's harder set: tech words, and a digit.
const HARD: [&str; 5] = [
    "Mañana revisaré los registros del servidor y te enviaré un resumen.",
    "Hay 3 pruebas fallidas en el módulo de pagos; las arreglo enseguida.",
    "Ejecuté el comando y el contenedor de Docker se reinició sin problemas.",
    "La llamada a la API devuelve un JSON vacío cuando el usuario no tiene permisos.",
    "He dejado los cambios en el archivo de configuración; échale un vistazo cuando puedas.",
];

/// The rates measured through Core ML on Kyutai's 6-layer model, and
/// through ONNX on Linux, the mean of two runs each, its digits read as
/// words first (see `tts::pocket::text`). Missed: API and JSON, in both
/// runs; through ONNX also staging.
const MAIN: Held = Held {
    coreml: 0.0,
    onnx: 0.014285714285714285,
};
const HARD_NOW: Held = Held {
    coreml: 0.026666666666666665,
    onnx: 0.026666666666666665,
};

#[test]
fn word_error_rate_counts_edits_per_word_said() {
    let wer = |said, heard| wer(said, heard, read_numbers);
    assert_eq!(wer("Hay tres pruebas.", "hay tres pruebas"), 0.0);
    assert_eq!(wer("Hay 3 pruebas", "Hay tres pruebas"), 0.0);
    assert_eq!(wer("a b c d", "a x c d"), 0.25);
    assert_eq!(wer("a b c d", "a c d"), 0.25);
    assert_eq!(wer("a b", "a b c d"), 1.0);
    assert_eq!(wer("rama de staging", "rama de stagging"), 1.0 / 3.0);
    assert_eq!(wer("código", "codigo"), 1.0, "accents count");
}

#[test]
#[ignore = "needs the Pocket packs and listen's model"]
fn spanish_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::Spanish, "es", &SENTENCES, read_numbers);
    let hard = round_trip(Language::Spanish, "es_hard", &HARD, read_numbers);
    assert_held(Language::Spanish, main, MAIN);
    assert_held(Language::Spanish, hard, HARD_NOW);
}
