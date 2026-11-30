//! The languages say speaks: those Pocket TTS has a pack for (see
//! `tts::pocket::packs`, whose table has one for each language ready).

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    English,
    French,
    German,
    Spanish,
    /// Brazilian Portuguese.
    Portuguese,
    Italian,
    Dutch,
}

impl Language {
    /// Every language, in the order they are listed.
    pub const ALL: [Language; 7] = [
        Language::English,
        Language::French,
        Language::German,
        Language::Spanish,
        Language::Portuguese,
        Language::Italian,
        Language::Dutch,
    ];

    /// Its ISO 639-1 code, as the `say` tool names it.
    pub fn code(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::French => "fr",
            Language::German => "de",
            Language::Spanish => "es",
            Language::Portuguese => "pt",
            Language::Italian => "it",
            Language::Dutch => "nl",
        }
    }

    /// The language with ISO 639-1 `code`, if say speaks it.
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.code() == code)
    }

    /// Whether Pocket speaks it, so say offers it. The one place a
    /// language is switched on: the speak rule and what `say` and `/say`
    /// take follow it, and the pack table must have its pack. Text in a
    /// language not ready is spoken as English. Every one is, for now.
    pub fn ready(self) -> bool {
        true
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
            Language::French => "French",
            Language::German => "German",
            Language::Spanish => "Spanish",
            Language::Portuguese => "Portuguese",
            Language::Italian => "Italian",
            Language::Dutch => "Dutch",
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
                ("fr", "French"),
                ("de", "German"),
                ("es", "Spanish"),
                ("pt", "Portuguese"),
                ("it", "Italian"),
                ("nl", "Dutch"),
            ]
        );
    }

    #[test]
    fn a_code_names_its_language() {
        for language in Language::ALL {
            assert_eq!(Language::from_code(language.code()), Some(language));
        }
        for code in ["", "EN", "ja", "hi", "zh", "auto", "spa", "pt-br", "nl-BE"] {
            assert_eq!(Language::from_code(code), None, "{code}");
        }
    }

    /// The one test to update when a language comes or goes.
    #[test]
    fn every_language_pocket_speaks_is_ready() {
        let waiting: Vec<_> = Language::ALL.into_iter().filter(|l| !l.ready()).collect();
        assert_eq!(waiting, [], "Pocket has a pack for each");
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
