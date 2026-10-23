//! Spanish through Charsiu and Kokoro's `ef_dora`, heard back by Whisper
//! set to Spanish. The sentences are the spike's.

mod common;

use common::{Held, assert_no_worse, round_trip, wer};
use say::language::Language;
use say::tts::spanish::read_numbers;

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

/// The spike's rates with its fixes, the same through Core ML. One word
/// missed in the first sentence's 14: staging, heard as stagging.
const SPIKE: Held = Held::same(1.0 / 14.0 / 5.0);
/// The harder set as the Rust path first measured it, better than the
/// spike's 3%: only JSON, heard as son, of the fourth sentence's 15.
/// Through Core ML, no word missed.
const HARD_NOW: Held = Held {
    onnx: 1.0 / 15.0 / 5.0,
    coreml: 0.0,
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
#[ignore = "needs the Kokoro and Whisper models and the ef_dora voice"]
fn spanish_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::Spanish, "es", &SENTENCES, read_numbers);
    let hard = round_trip(Language::Spanish, "es_hard", &HARD, read_numbers);
    assert_no_worse(main, SPIKE);
    assert_no_worse(hard, HARD_NOW);
}
