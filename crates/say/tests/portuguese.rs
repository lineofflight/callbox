//! Brazilian Portuguese through Charsiu and Kokoro's `pf_dora`, heard
//! back by Whisper set to Portuguese.

mod common;

use common::{Held, assert_no_worse, round_trip, wer};
use say::language::Language;
use say::tts::portuguese::read_numbers;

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

/// The rates measured with Portuguese's mapping, espeak's own. Two words
/// missed in the harder set: contêiner, written container, of the
/// second sentence's 11, and JSON, heard as GSON, of the third's 15.
/// Through Core ML one more, in the main set: os, heard as OSH, of the
/// second sentence's 13.
const MAIN: Held = Held {
    onnx: 0.0,
    coreml: 1.0 / 13.0 / 5.0,
};
const HARD_NOW: Held = Held::same((1.0 / 11.0 + 1.0 / 15.0) / 5.0);

#[test]
fn numbers_count_as_the_speech_said_them() {
    let wer = |said, heard| wer(said, heard, read_numbers);
    assert_eq!(wer("Há 3 testes", "Há três testes"), 0.0);
    assert_eq!(wer("42 requisições", "quarenta e duas requisições"), 0.0);
    assert_eq!(wer("42 requisições", "40 e 2 requisições"), 0.0);
    assert_eq!(wer("42 requisições", "42 requisição"), 0.25);
}

#[test]
#[ignore = "needs the Kokoro and Whisper models and the pf_dora voice"]
fn portuguese_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::Portuguese, "pt", &SENTENCES, read_numbers);
    let hard = round_trip(Language::Portuguese, "pt_hard", &HARD, read_numbers);
    assert_no_worse(main, MAIN);
    assert_no_worse(hard, HARD_NOW);
}
