//! The languages say speaks: English, the languages whose Kokoro voices
//! can be fed native phonemes through the Charsiu phonemiser, and Japanese,
//! through its own.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    English,
    Spanish,
    French,
    Italian,
    /// Brazilian Portuguese, as Kokoro's `p*` voices speak it.
    Portuguese,
    Hindi,
    Japanese,
}

impl Language {
    /// Every language, in the order they are listed.
    pub const ALL: [Language; 7] = [
        Language::English,
        Language::Spanish,
        Language::French,
        Language::Italian,
        Language::Portuguese,
        Language::Hindi,
        Language::Japanese,
    ];

    /// Its ISO 639-1 code, as the `say` tool names it.
    pub fn code(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::Spanish => "es",
            Language::French => "fr",
            Language::Italian => "it",
            Language::Portuguese => "pt",
            Language::Hindi => "hi",
            Language::Japanese => "ja",
        }
    }

    /// The language with ISO 639-1 `code`, if say speaks it.
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.code() == code)
    }

    /// Whether its phonemes are tuned for Kokoro, so say offers it. The
    /// one place a language is switched on: the speak rule and what `say`
    /// and `/say` take follow it.
    /// Text in a language not ready yet is spoken as English.
    pub fn ready(self) -> bool {
        match self {
            Language::English => true,
            Language::Spanish => true,
            Language::French => true,
            Language::Italian => true,
            Language::Portuguese => true,
            Language::Hindi => true,
            Language::Japanese => true,
        }
    }

    /// The languages say offers, in `ALL` order: English, then the rest
    /// that are ready.
    pub fn offered() -> impl Iterator<Item = Language> {
        Self::ALL.into_iter().filter(|l| l.ready())
    }

    /// Its name in English.
    pub fn name(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::Spanish => "Spanish",
            Language::French => "French",
            Language::Italian => "Italian",
            Language::Portuguese => "Portuguese",
            Language::Hindi => "Hindi",
            Language::Japanese => "Japanese",
        }
    }

    /// The tag that tells Charsiu which language a word is in. None for
    /// English, which misaki phonemises, and Japanese, which has its own.
    pub fn charsiu(self) -> Option<&'static str> {
        match self {
            Language::English | Language::Japanese => None,
            Language::Spanish => Some("<spa>"),
            Language::French => Some("<fra>"),
            Language::Italian => Some("<ita>"),
            Language::Portuguese => Some("<por-bz>"),
            Language::Hindi => Some("<hin>"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_language_has_its_iso_code_and_english_name() {
        let got: Vec<(&str, &str)> = Language::ALL.iter().map(|l| (l.code(), l.name())).collect();
        assert_eq!(
            got,
            [
                ("en", "English"),
                ("es", "Spanish"),
                ("fr", "French"),
                ("it", "Italian"),
                ("pt", "Portuguese"),
                ("hi", "Hindi"),
                ("ja", "Japanese"),
            ]
        );
    }

    #[test]
    fn a_code_names_its_language() {
        for language in Language::ALL {
            assert_eq!(Language::from_code(language.code()), Some(language));
        }
        for code in ["", "EN", "JA", "zh", "auto", "spa", "pt-br"] {
            assert_eq!(Language::from_code(code), None, "{code}");
        }
    }

    #[test]
    fn every_language_but_english_and_japanese_has_a_charsiu_tag() {
        let tags: Vec<_> = Language::ALL.iter().map(|l| l.charsiu()).collect();
        assert_eq!(
            tags,
            [
                None,
                Some("<spa>"),
                Some("<fra>"),
                Some("<ita>"),
                Some("<por-bz>"),
                Some("<hin>"),
                None,
            ]
        );
    }

    /// The one test to update when a language's tuning lands.
    #[test]
    fn every_language_is_ready() {
        assert!(Language::ALL.into_iter().all(|l| l.ready()));
    }

    #[test]
    fn only_ready_languages_are_offered() {
        let offered: Vec<_> = Language::offered().collect();
        assert_eq!(offered[0], Language::English, "first, and always");
        for language in Language::ALL {
            assert_eq!(
                offered.contains(&language),
                language.ready(),
                "{language:?}"
            );
        }
    }
}
