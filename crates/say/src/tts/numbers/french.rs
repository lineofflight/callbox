//! French numbers read as words: digits grouped by `.`, `,` or a space,
//! a decimal, a percent sign, and un agreeing with the noun after it, as
//! in vingt et une pages. Pocket reads French through it (see
//! `tts::pocket::text`), as its pack says 12 as other words.

use super::Numbers;
use regex::Regex;
use std::sync::LazyLock;

/// A space French groups thousands with, as in 1 000: plain, no-break or
/// narrow no-break.
static SPACED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([0-9])[ \u{00A0}\u{202F}]([0-9]{3})\b").unwrap());

const NUMBERS: Numbers = Numbers {
    cardinal,
    before: agree,
    comma: "virgule",
    point: "point",
    percent: "pour cent",
};

const UNITS: [&str; 17] = [
    "zéro", "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix", "onze",
    "douze", "treize", "quatorze", "quinze", "seize",
];
const TENS: [&str; 7] = [
    "",
    "dix",
    "vingt",
    "trente",
    "quarante",
    "cinquante",
    "soixante",
];

/// Endings of nouns that are nearly always feminine.
const FEMININE_ENDINGS: [&str; 16] = [
    "tion", "sion", "xion", "té", "ure", "ence", "ance", "ette", "elle", "aille", "ude", "ée",
    "ie", "ine", "ise", "ière",
];
/// Feminine nouns a coding agent says that the endings miss, each as
/// Lexique 3.83 genders it.
const FEMININE: [&str; 72] = [
    "adresse",
    "archive",
    "barre",
    "base",
    "bibliothèque",
    "boîte",
    "boucle",
    "branche",
    "carte",
    "cause",
    "cellule",
    "chaîne",
    "chose",
    "cible",
    "classe",
    "clause",
    "clé",
    "colonne",
    "commande",
    "console",
    "constante",
    "couche",
    "couleur",
    "date",
    "demande",
    "équipe",
    "erreur",
    "étape",
    "façon",
    "fenêtre",
    "fiche",
    "file",
    "fois",
    "forme",
    "grille",
    "icône",
    "image",
    "interface",
    "issue",
    "langue",
    "lettre",
    "ligne",
    "limite",
    "liste",
    "méthode",
    "minute",
    "note",
    "page",
    "phrase",
    "pile",
    "place",
    "plateforme",
    "raison",
    "règle",
    "réponse",
    "requête",
    "ressource",
    "route",
    "sauvegarde",
    "seconde",
    "semaine",
    "sorte",
    "source",
    "suite",
    "syntaxe",
    "table",
    "tâche",
    "valeur",
    "variable",
    "virgule",
    "vue",
    "zone",
];
/// Masculine nouns with a feminine ending.
const MASCULINE: [&str; 10] = [
    "comité", "côté", "domaine", "été", "génie", "incendie", "lycée", "musée", "pipeline",
    "silence",
];

/// Whether `noun` is likely feminine, by its ending or as a common one.
fn feminine(noun: &str) -> bool {
    let noun = noun.to_lowercase();
    let singular = noun.strip_suffix(['s', 'x']).unwrap_or(&noun);
    let listed = |list: &[&str]| list.contains(&noun.as_str()) || list.contains(&singular);
    if listed(&MASCULINE) {
        return false;
    }
    listed(&FEMININE) || FEMININE_ENDINGS.iter().any(|e| singular.ends_with(e))
}

/// `words` ending in un said before `noun`: une before a feminine one, as
/// in vingt et une pages.
fn agree(words: &str, noun: &str) -> String {
    match words.strip_suffix("un") {
        Some(stem) if (stem.is_empty() || stem.ends_with([' ', '-'])) && feminine(noun) => {
            format!("{stem}une")
        }
        _ => words.into(),
    }
}

/// `text` with its numbers written as French words.
pub fn read_numbers(text: &str) -> String {
    let mut text = text.to_string();
    // Twice, for the groups of 1 000 000 overlap.
    for _ in 0..2 {
        text = SPACED.replace_all(&text, "$1$2").into_owned();
    }
    NUMBERS.read(&text)
}

/// `n` in words.
fn cardinal(n: u64) -> String {
    if n == 0 {
        return UNITS[0].into();
    }
    let mut parts = Vec::new();
    let mut rest = n;
    for (scale, one, many) in [
        (1_000_000_000_000, "un billion", "billions"),
        (1_000_000_000, "un milliard", "milliards"),
        (1_000_000, "un million", "millions"),
    ] {
        match rest / scale {
            0 => {}
            1 => parts.push(one.to_string()),
            q => parts.push(format!("{} {many}", below_thousand(q, false))),
        }
        rest %= scale;
    }
    match rest / 1000 {
        0 => {}
        1 => parts.push("mille".into()),
        q => parts.push(format!("{} mille", below_thousand(q, true))),
    }
    if !rest.is_multiple_of(1000) {
        parts.push(below_thousand(rest % 1000, false));
    }
    parts.join(" ")
}

/// 1 to 999. Vingts and cents lose their s before mille.
fn below_thousand(n: u64, before_mille: bool) -> String {
    let (hundreds, rest) = (n / 100, n % 100);
    let plural = if before_mille { "" } else { "s" };
    let rest_words = below_hundred(rest, before_mille);
    match (hundreds, rest) {
        (0, _) => rest_words,
        (1, 0) => "cent".into(),
        (1, _) => format!("cent {rest_words}"),
        (h, 0) => format!("{} cent{plural}", UNITS[h as usize]),
        (h, _) => format!("{} cent {rest_words}", UNITS[h as usize]),
    }
}

/// 0 to 99: soixante-dix, soixante et onze, quatre-vingts.
fn below_hundred(n: u64, before_mille: bool) -> String {
    let n = n as usize;
    let (tens, unit) = (n / 10, n % 10);
    match n {
        0..=16 => UNITS[n].into(),
        17..=19 => format!("dix-{}", UNITS[unit]),
        70 | 90 => format!("{}-dix", if n == 70 { "soixante" } else { "quatre-vingt" }),
        71 => "soixante et onze".into(),
        72..=79 => format!("soixante-{}", below_hundred(n as u64 - 60, false)),
        80 if before_mille => "quatre-vingt".into(),
        80 => "quatre-vingts".into(),
        81..=99 => format!("quatre-vingt-{}", below_hundred(n as u64 - 80, false)),
        _ if unit == 0 => TENS[tens].into(),
        _ if unit == 1 => format!("{} et un", TENS[tens]),
        _ => format!("{}-{}", TENS[tens], UNITS[unit]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cardinals_are_read_as_french_words() {
        for (n, want) in [
            (0, "zéro"),
            (1, "un"),
            (16, "seize"),
            (17, "dix-sept"),
            (21, "vingt et un"),
            (22, "vingt-deux"),
            (42, "quarante-deux"),
            (70, "soixante-dix"),
            (71, "soixante et onze"),
            (77, "soixante-dix-sept"),
            (80, "quatre-vingts"),
            (81, "quatre-vingt-un"),
            (90, "quatre-vingt-dix"),
            (99, "quatre-vingt-dix-neuf"),
            (100, "cent"),
            (101, "cent un"),
            (200, "deux cents"),
            (250, "deux cent cinquante"),
            (1000, "mille"),
            (1001, "mille un"),
            (2026, "deux mille vingt-six"),
            (21_000, "vingt et un mille"),
            (80_000, "quatre-vingt mille"),
            (200_000, "deux cent mille"),
            (1_000_000, "un million"),
            (2_500_000, "deux millions cinq cent mille"),
            (200_000_000, "deux cents millions"),
            (1_000_000_000, "un milliard"),
            (3_000_000_000_000, "trois billions"),
        ] {
            assert_eq!(cardinal(n), want, "{n}");
        }
    }

    #[test]
    fn digits_in_text_become_words() {
        for (text, want) in [
            ("Il y a 3 tests en échec.", "Il y a trois tests en échec."),
            ("42 requêtes", "quarante-deux requêtes"),
            ("1.000 utilisateurs", "mille utilisateurs"),
            ("1 000 utilisateurs", "mille utilisateurs"),
            (
                "1\u{202F}500\u{202F}000 lignes",
                "un million cinq cent mille lignes",
            ),
            ("3,5 secondes", "trois virgule cinq secondes"),
            ("version 2.5", "version deux point cinq"),
            ("un gain de 50 %", "un gain de cinquante pour cent"),
            ("les tests 1 et 2", "les tests un et deux"),
        ] {
            assert_eq!(read_numbers(text), want, "{text}");
        }
    }

    /// Nouns a coding agent says, their gender as Lexique 3.83 gives it.
    #[test]
    fn one_agrees_with_the_nouns_a_coding_agent_says() {
        for noun in [
            "interface",
            "pile",
            "boucle",
            "chaîne",
            "fenêtre",
            "constante",
            "requête",
            "réponse",
            "base",
            "variable",
            "méthode",
            "classe",
            "commande",
            "ligne",
            "branche",
            "version",
            "clé",
            "table",
            "colonne",
            "valeur",
            "liste",
            "page",
            "image",
            "application",
            "adresse",
            "session",
            "tâche",
            "file",
            "dépendance",
            "bibliothèque",
            "mise à jour",
            "sauvegarde",
            "instance",
            "étape",
            "option",
            "cellule",
            "entrée",
            "sortie",
            "archive",
            "console",
            "source",
            "route",
            "limite",
            "plateforme",
            "syntaxe",
        ] {
            assert_eq!(read_numbers(&format!("1 {noun}")), format!("une {noun}"));
        }
        for noun in [
            "module",
            "fichier",
            "dossier",
            "serveur",
            "test",
            "script",
            "tableau",
            "paramètre",
            "répertoire",
            "service",
            "système",
            "problème",
            "modèle",
            "composant",
            "message",
            "environnement",
            "conteneur",
            "navigateur",
            "domaine",
            "pipeline",
            "commentaire",
        ] {
            assert_eq!(read_numbers(&format!("1 {noun}")), format!("un {noun}"));
        }
    }

    #[test]
    fn one_agrees_with_the_noun_after_it() {
        for (text, want) in [
            ("Il reste 1 erreur.", "Il reste une erreur."),
            ("1 fonction", "une fonction"),
            ("1 heure", "une heure"),
            ("1 semaine", "une semaine"),
            ("1 entrée", "une entrée"),
            ("1 faille de sécurité", "une faille de sécurité"),
            ("1 structure", "une structure"),
            ("1 copie", "une copie"),
            ("1 machine", "une machine"),
            ("21 pages", "vingt et une pages"),
            ("31 requêtes", "trente et une requêtes"),
            ("81 lignes", "quatre-vingt-une lignes"),
            ("101 minutes", "cent une minutes"),
            ("1 test", "un test"),
            ("1 serveur", "un serveur"),
            ("21 fichiers", "vingt et un fichiers"),
            ("1 côté", "un côté"),
            ("1 million de lignes", "un million de lignes"),
            ("Il en reste 1.", "Il en reste un."),
            ("page 1", "page un"),
        ] {
            assert_eq!(read_numbers(text), want, "{text}");
        }
    }
}
