//! Brazilian Portuguese through Pocket's `rafael`, heard back by listen's
//! Parakeet v3.

mod common;

use common::{Held, assert_held, round_trip, wer};
use say::language::Language;
use say::tts::numbers::portuguese::read_numbers;

const SENTENCES: [&str; 5] = [
    "Pronto, corrigi o teste e enviei a alteração para o ramo principal.",
    "Revisei o código e encontrei um erro na função que calcula os impostos.",
    "Os testes passam agora, mas a implantação está demorando mais do que o normal.",
    "Você quer que eu atualize as dependências antes de abrir o pedido de mudança?",
    "Não consegui me conectar ao banco de dados, então vou tentar de novo em um minuto.",
];

/// Numbers, tech words, and nasal vowels: requisições, permissões.
const HARD: [&str; 5] = [
    "Há 3 testes falhando no módulo de pagamentos; vou corrigir isso agora mesmo.",
    "Executei o comando e o contêiner do Docker reiniciou sem problemas.",
    "A chamada para a API retorna um JSON vazio quando o usuário não tem permissões.",
    "Os registros mostram que 42 requisições falharam desde ontem à noite.",
    "Deixei as alterações no arquivo de configuração; dê uma olhada quando puder.",
];

/// The rates measured in rafael on Kyutai's 6-layer model, through Core
/// ML and through ONNX on Linux, the mean of two runs each, its digits
/// read as words first (see `tts::pocket::text`): under charles's, who
/// measured it before him, 3.57% and 16.42% through Core ML, and through
/// ONNX 2.44% and 14.61% against his 2.32% and 19.80%. Missed: testes
/// heard as textes in both runs, the três of 3 testes, Docker, and API
/// and JSON heard as other words in both runs.
const MAIN: Held = Held {
    coreml: 0.014285714285714285,
    onnx: 0.024358974358974356,
};
const HARD_NOW: Held = Held {
    coreml: 0.12853146853146852,
    onnx: 0.1461072261072261,
};

#[test]
fn numbers_count_as_the_speech_said_them() {
    let wer = |said, heard| wer(said, heard, read_numbers);
    assert_eq!(wer("Há 3 testes", "Há três testes"), 0.0);
    assert_eq!(wer("42 requisições", "quarenta e duas requisições"), 0.0);
    assert_eq!(wer("42 requisições", "40 e 2 requisições"), 0.0);
    assert_eq!(wer("42 requisições", "42 requisição"), 0.25);
}

#[test]
#[ignore = "needs the Pocket packs and listen's model"]
fn portuguese_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::Portuguese, "pt", &SENTENCES, read_numbers);
    let hard = round_trip(Language::Portuguese, "pt_hard", &HARD, read_numbers);
    assert_held(Language::Portuguese, main, MAIN);
    assert_held(Language::Portuguese, hard, HARD_NOW);
}
