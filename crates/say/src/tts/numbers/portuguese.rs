//! Brazilian Portuguese numbers read as words: digits grouped by `.` or
//! `,`, a decimal, a percent sign, and um and dois agreeing with the noun
//! after them. Pocket reads Portuguese digits through it (see
//! `tts::pocket::text`), as its pack stumbles over them.

use super::Numbers;

const NUMBERS: Numbers = Numbers {
    cardinal,
    before: agree,
    comma: "vírgula",
    point: "ponto",
    percent: "por cento",
};

const ONES: [&str; 20] = [
    "zero",
    "um",
    "dois",
    "três",
    "quatro",
    "cinco",
    "seis",
    "sete",
    "oito",
    "nove",
    "dez",
    "onze",
    "doze",
    "treze",
    "catorze",
    "quinze",
    "dezesseis",
    "dezessete",
    "dezoito",
    "dezenove",
];
const TENS: [&str; 10] = [
    "",
    "",
    "vinte",
    "trinta",
    "quarenta",
    "cinquenta",
    "sessenta",
    "setenta",
    "oitenta",
    "noventa",
];
const HUNDREDS: [&str; 10] = [
    "",
    "cento",
    "duzentos",
    "trezentos",
    "quatrocentos",
    "quinhentos",
    "seiscentos",
    "setecentos",
    "oitocentos",
    "novecentos",
];

/// Nouns ending in -a that are masculine.
const MASCULINE: [&str; 9] = [
    "dia", "mapa", "problema", "sistema", "programa", "tema", "esquema", "idioma", "clima",
];

/// `text` with its numbers written as Portuguese words.
pub fn read_numbers(text: &str) -> String {
    NUMBERS.read(text)
}

/// Whether `noun` is likely feminine, by its ending.
fn feminine(noun: &str) -> bool {
    let noun = noun.to_lowercase();
    let singular = noun.strip_suffix('s').unwrap_or(&noun);
    if MASCULINE.contains(&singular) {
        return false;
    }
    ["a", "ção", "çõe", "dade", "gem", "gen", "vez", "veze"]
        .iter()
        .any(|ending| singular.ends_with(ending))
}

/// `words` ending in um or dois said before `noun`: uma and duas before
/// a feminine one.
fn agree(words: &str, noun: &str) -> String {
    if !feminine(noun) {
        return words.into();
    }
    let (stem, last) = words.rsplit_once(' ').unwrap_or(("", words));
    let last = match last {
        "um" => "uma",
        "dois" => "duas",
        _ => return words.into(),
    };
    if stem.is_empty() {
        last.into()
    } else {
        format!("{stem} {last}")
    }
}

/// `n` in words, e joining a last part below a hundred or of whole
/// hundreds: mil e duzentos, mil duzentos e trinta.
fn cardinal(n: u64) -> String {
    if n == 0 {
        return ONES[0].into();
    }
    // Each part's words and its count.
    let mut parts: Vec<(String, u64)> = Vec::new();
    let mut rest = n;
    for (scale, one, many) in [
        (1_000_000_000_000, "um trilhão", "trilhões"),
        (1_000_000_000, "um bilhão", "bilhões"),
        (1_000_000, "um milhão", "milhões"),
    ] {
        match rest / scale {
            0 => {}
            1 => parts.push((one.into(), 1)),
            q => parts.push((format!("{} {many}", below_thousand(q)), q)),
        }
        rest %= scale;
    }
    match rest / 1000 {
        0 => {}
        1 => parts.push(("mil".into(), 1)),
        q => parts.push((format!("{} mil", below_thousand(q)), q)),
    }
    if !rest.is_multiple_of(1000) {
        parts.push((below_thousand(rest % 1000), rest % 1000));
    }
    let mut out = String::new();
    for (i, (words, count)) in parts.iter().enumerate() {
        if i > 0 {
            let round = *count < 100 || count.is_multiple_of(100);
            out.push_str(if round { " e " } else { " " });
        }
        out.push_str(words);
    }
    out
}

/// 1 to 999.
fn below_thousand(n: u64) -> String {
    if n == 100 {
        return "cem".into();
    }
    let (hundreds, rest) = ((n / 100) as usize, (n % 100) as usize);
    let (tens, unit) = (rest / 10, rest % 10);
    let rest = match rest {
        0 => None,
        1..20 => Some(ONES[rest].to_string()),
        _ if unit == 0 => Some(TENS[tens].to_string()),
        _ => Some(format!("{} e {}", TENS[tens], ONES[unit])),
    };
    let hundreds = (hundreds > 0).then(|| HUNDREDS[hundreds].to_string());
    [hundreds, rest]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" e ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cardinals_are_read_as_brazilian_words() {
        for (n, want) in [
            (0, "zero"),
            (1, "um"),
            (3, "três"),
            (14, "catorze"),
            (16, "dezesseis"),
            (19, "dezenove"),
            (21, "vinte e um"),
            (42, "quarenta e dois"),
            (100, "cem"),
            (101, "cento e um"),
            (123, "cento e vinte e três"),
            (200, "duzentos"),
            (500, "quinhentos"),
            (1000, "mil"),
            (1001, "mil e um"),
            (1200, "mil e duzentos"),
            (1234, "mil duzentos e trinta e quatro"),
            (2026, "dois mil e vinte e seis"),
            (100_000, "cem mil"),
            (1_000_000, "um milhão"),
            (2_500_000, "dois milhões e quinhentos mil"),
            (1_000_000_000, "um bilhão"),
            (3_000_000_000_000, "três trilhões"),
        ] {
            assert_eq!(cardinal(n), want, "{n}");
        }
    }

    #[test]
    fn digits_in_text_become_words() {
        for (text, want) in [
            ("Há 3 testes falhando.", "Há três testes falhando."),
            ("1.000 usuários", "mil usuários"),
            ("3,5 segundos", "três vírgula cinco segundos"),
            ("versão 2.5", "versão dois ponto cinco"),
            ("50% mais rápido", "cinquenta por cento mais rápido"),
        ] {
            assert_eq!(read_numbers(text), want, "{text}");
        }
    }

    #[test]
    fn one_and_two_agree_with_the_noun_after_them() {
        for (text, want) in [
            ("Há 1 erro.", "Há um erro."),
            ("Falta 1 falha.", "Falta uma falha."),
            ("2 alterações", "duas alterações"),
            ("42 requisições", "quarenta e duas requisições"),
            ("21 funções", "vinte e uma funções"),
            ("2 dias", "dois dias"),
            ("2 problemas", "dois problemas"),
            ("2 vezes", "duas vezes"),
            ("Só 1.", "Só um."),
        ] {
            assert_eq!(read_numbers(text), want, "{text}");
        }
    }
}
