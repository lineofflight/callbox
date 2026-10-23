//! The languages say speaks: English, the languages whose Kokoro voices
//! can be fed native phonemes through the Charsiu phonemiser, and Japanese,
//! through its own.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    English,
    Spanish,
    French,
    /// Pocket's only, so not ready until say speaks through it.
    German,
    Italian,
    /// Brazilian Portuguese, as Kokoro's `p*` voices speak it.
    Portuguese,
    Hindi,
    Japanese,
}

impl Language {
    /// Every language, in the order they are listed.
    pub const ALL: [Language; 8] = [
        Language::English,
        Language::Spanish,
        Language::French,
        Language::German,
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
            Language::German => "de",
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
            Language::German => false,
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
            Language::German => "German",
            Language::Italian => "Italian",
            Language::Portuguese => "Portuguese",
            Language::Hindi => "Hindi",
            Language::Japanese => "Japanese",
        }
    }

    /// The tag that tells Charsiu which language a word is in. None for
    /// English, which misaki phonemises, Japanese, which has its own, and
    /// German, which Kokoro does not speak.
    pub fn charsiu(self) -> Option<&'static str> {
        match self {
            Language::English | Language::German | Language::Japanese => None,
            Language::Spanish => Some("<spa>"),
            Language::French => Some("<fra>"),
            Language::Italian => Some("<ita>"),
            Language::Portuguese => Some("<por-bz>"),
            Language::Hindi => Some("<hin>"),
        }
    }

    /// The Pocket TTS pack that speaks it, as FluidInference's repository
    /// names its directory: French has only the 24-layer model. None for
    /// the languages Pocket does not speak.
    pub fn pack(self) -> Option<&'static str> {
        match self {
            Language::English => Some("english"),
            Language::French => Some("french_24l"),
            Language::German => Some("german"),
            Language::Spanish => Some("spanish"),
            Language::Portuguese => Some("portuguese"),
            Language::Italian => Some("italian"),
            Language::Hindi | Language::Japanese => None,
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
                ("de", "German"),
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
                None,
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
        let waiting: Vec<_> = Language::ALL.into_iter().filter(|l| !l.ready()).collect();
        assert_eq!(
            waiting,
            [Language::German],
            "until say speaks through Pocket"
        );
    }

    #[test]
    fn every_language_pocket_speaks_has_its_pack() {
        let packs: Vec<_> = Language::ALL.iter().map(|l| l.pack()).collect();
        assert_eq!(
            packs,
            [
                Some("english"),
                Some("spanish"),
                Some("french_24l"),
                Some("german"),
                Some("italian"),
                Some("portuguese"),
                None,
                None,
            ]
        );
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
