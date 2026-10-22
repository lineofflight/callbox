//! Brazilian Portuguese for Charsiu: numbers read as words before
//! phonemising, and Charsiu's IPA in Kokoro's symbols, stressed where
//! the spelling says, as espeak stresses it for Kokoro's `pf_dora`.
//! Charsiu writes nasal vowels as precomposed letters Kokoro lacks, so
//! pronto was spoken prtu until they were split. Without these fixes
//! Whisper misheard 22% of the words Kokoro spoke, against none with
//! them.

use super::ipa;
use super::numbers::Numbers;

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

/// Vowels in Charsiu's Portuguese IPA: the sounds a stress mark goes
/// before.
const VOWELS: &str = "aeiouɛɔɐ";
/// Vowel letters, and those with a written accent.
const LETTERS: &str = "aeiouáéíóúâêôãõàü";
const ACUTE: &str = "áéíóúâêô";

/// Words Portuguese leaves unstressed: articles, clitics, most
/// prepositions and conjunctions.
const UNSTRESSED: [&str; 31] = [
    "o", "os", "a", "as", "e", "de", "do", "dos", "da", "das", "no", "nos", "na", "nas", "um",
    "uma", "uns", "umas", "que", "me", "te", "se", "lhe", "ao", "aos", "à", "às", "mas", "ou",
    "com", "por",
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

/// The vowel letters of `word` grouped into syllables: a vowel and an i
/// or u after it, or the o or e of ão and õe, are one, and the u of qu
/// and gu before a vowel is none.
fn syllables(word: &[char]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut after_vowel = false;
    for (i, &c) in word.iter().enumerate() {
        if !LETTERS.contains(c) {
            after_vowel = false;
            continue;
        }
        let silent = matches!(c, 'u' | 'ü')
            && i > 0
            && matches!(word[i - 1], 'q' | 'g')
            && word.get(i + 1).is_some_and(|&c| LETTERS.contains(c));
        if silent {
            continue;
        }
        let glide = after_vowel
            && (matches!(c, 'i' | 'u') || (matches!(c, 'o' | 'e') && "ãõ".contains(word[i - 1])));
        match groups.last_mut() {
            Some(group) if glide => group.push(i),
            _ => groups.push(vec![i]),
        }
        after_vowel = true;
    }
    groups
}

/// The syllable Portuguese spelling stresses, counted from the start
/// for a written accent, else from the end: one with a tilde, else the
/// next to last after a, e, o, am, em or ens, with any s, else the last.
fn stressed(word: &str) -> Option<(usize, bool)> {
    let chars: Vec<char> = word.chars().collect();
    let groups = syllables(&chars);
    let has = |group: &[usize], set: &str| group.iter().any(|&i| set.contains(chars[i]));
    if let Some(k) = groups.iter().position(|g| has(g, ACUTE)) {
        return Some((k, true));
    }
    if let Some(k) = groups.iter().position(|g| has(g, "ãõ")) {
        return Some((groups.len() - 1 - k, false));
    }
    let penult = ["a", "e", "o", "as", "es", "os", "am", "em", "ens"]
        .iter()
        .any(|ending| word.ends_with(ending));
    match groups.len() {
        0 => None,
        1 => Some((0, false)),
        _ => Some((usize::from(penult), false)),
    }
}

/// Charsiu's IPA for the lowercase `word`, in Kokoro's phonemes with the
/// stress its spelling gives it. H is silent, and a first d Charsiu
/// hears as j is put back: dia is ʤiɐ, not jiɐ.
pub fn map(word: &str, ipa: &str) -> String {
    let mut phonemes: Vec<char> = ipa::symbols(ipa).chars().filter(|&c| c != 'h').collect();
    if word.starts_with('d') && phonemes.first() == Some(&'j') {
        phonemes[0] = if phonemes.get(1) == Some(&'i') {
            'ʤ'
        } else {
            'd'
        };
    }
    if UNSTRESSED.contains(&word) {
        return phonemes.into_iter().collect();
    }
    let vowels: Vec<usize> = (0..phonemes.len())
        .filter(|&i| VOWELS.contains(phonemes[i]))
        .collect();
    let at = match stressed(word) {
        Some((k, true)) => vowels.get(k),
        Some((k, false)) => vowels.len().checked_sub(k + 1).and_then(|k| vowels.get(k)),
        None => None,
    };
    match at {
        Some(&at) => ipa::stress_at(&phonemes, at),
        None => phonemes.into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::kokoro::Vocab;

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

    #[test]
    fn a_nasal_vowel_is_its_vowel_and_a_tilde() {
        assert_eq!(map("pronto", "pɾõtu"), "pɾˈo\u{303}tu");
        assert_eq!(map("um", "ũ"), "u\u{303}");
    }

    #[test]
    fn stress_goes_where_the_spelling_puts_it() {
        for (word, ipa, want) in [
            // A written accent.
            ("código", "kɔd͡ʒiɡu", "kˈɔʤiɡu"),
            ("usuário", "uzuaɾju", "uzuˈaɾju"),
            ("você", "vɔse", "vɔsˈe"),
            ("contêiner", "kõtejneʁ", "ko\u{303}tˈejneʁ"),
            ("dependências", "depẽdẽsjɐs", "depe\u{303}dˈe\u{303}sjɐs"),
            // A tilde.
            ("função", "fũsɐ̃w̃", "fu\u{303}sˈɐ\u{303}w\u{303}"),
            ("alterações", "awteɾasõj̃s", "awteɾasˈo\u{303}j\u{303}s"),
            // The next to last syllable after a, e, o, am, em or ens, with
            // any s.
            ("teste", "tɛst͡ʃi", "tˈɛsʧi"),
            ("problemas", "pɾoblemɐs", "pɾoblˈemɐs"),
            ("vazio", "vaziu", "vazˈiu"),
            ("atualize", "atualizi", "atualˈizi"),
            ("mudança", "mudɐ̃sɐ", "mudˈɐ\u{303}sɐ"),
            ("quando", "kwɐ̃du", "kwˈɐ\u{303}du"),
            // Else the last.
            ("corrigi", "koʁiʒi", "koʁiʒˈi"),
            ("normal", "noʁmaw", "noʁmˈaw"),
            ("reiniciou", "ʁejnisjow", "ʁejnisjˈow"),
        ] {
            assert_eq!(map(word, ipa), want, "{word}");
        }
    }

    #[test]
    fn little_words_stay_unstressed() {
        for (word, ipa) in [("o", "ɔ"), ("que", "ke"), ("de", "de"), ("uma", "umɐ")] {
            assert_eq!(map(word, ipa), ipa, "{word}");
        }
    }

    #[test]
    fn a_first_d_heard_as_j_and_a_silent_h_are_put_right() {
        for (word, ipa, want) in [
            ("do", "ju", "du"),
            ("dia", "jiɐ", "ʤˈiɐ"),
            ("dúvida", "juvidɐ", "dˈuvidɐ"),
            ("há", "ha", "ˈa"),
        ] {
            assert_eq!(map(word, ipa), want, "{word}");
        }
    }

    #[test]
    fn every_phoneme_mapped_is_one_kokoro_has() {
        let vocab = Vocab::embedded().unwrap();
        for (word, ipa) in [
            ("pronto", "pɾõtu"),
            ("enviei", "ẽvjej"),
            ("principal", "pɾĩsipaw"),
            ("um", "ũ"),
            ("sem", "sẽj̃"),
            ("permissões", "peʁmisõj̃s"),
            ("teste", "tɛst͡ʃi"),
            ("desde", "dezd͡ʒi"),
            ("há", "ha"),
        ] {
            let ps = map(word, ipa);
            assert_eq!(
                vocab.encode(&ps).len(),
                ps.chars().count(),
                "{word}: {ps} has phonemes Kokoro lacks"
            );
        }
    }
}
