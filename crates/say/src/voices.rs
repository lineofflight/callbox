//! Pocket TTS's voices: the 20 of Kyutai's `pocket-tts-without-voice-cloning`
//! under CC BY 4.0 or CC0, each a state the model is put in before it
//! reads (see `tts::pocket`). Every pack has a state of every voice, so any
//! voice speaks any language say speaks, in its own accent; but daan, whom
//! Kyutai made states of for its newer models alone, so that a pack of an
//! older model speaks in the default voice for him. The VCTK speakers'
//! accents and genders are VCTK's `speaker-info.txt`'s, England's English
//! as British; the others' are Kyutai's model card's.

/// The speaker's own accent, as `voice config` groups the voices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accent {
    British,
    Scottish,
    American,
    Canadian,
    French,
    German,
    Dutch,
    Spanish,
    Italian,
    /// Not said: Kyutai's voice donations.
    Other,
}

impl Accent {
    /// Every accent, in the order `voice config` lists them.
    pub const ALL: [Accent; 10] = [
        Accent::British,
        Accent::Scottish,
        Accent::American,
        Accent::Canadian,
        Accent::French,
        Accent::German,
        Accent::Dutch,
        Accent::Spanish,
        Accent::Italian,
        Accent::Other,
    ];

    /// As `voice config` heads its voices: the accent alone.
    pub fn name(self) -> &'static str {
        match self {
            Accent::British => "British",
            Accent::Scottish => "Scottish",
            Accent::American => "American",
            Accent::Canadian => "Canadian",
            Accent::French => "French",
            Accent::German => "German",
            Accent::Dutch => "Dutch",
            Accent::Spanish => "Spanish",
            Accent::Italian => "Italian",
            Accent::Other => "Other",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gender {
    Female,
    Male,
}

impl Gender {
    /// As `voice config` shows it beside a voice's name.
    pub fn word(self) -> &'static str {
        match self {
            Gender::Female => "female",
            Gender::Male => "male",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Voice {
    /// As the config file, `/say` and the packs name it.
    pub id: &'static str,
    /// As the screen shows it.
    pub name: &'static str,
    pub accent: Accent,
    pub gender: Gender,
    /// Whose voice it is, for the notices and the picker.
    pub origin: &'static str,
    pub license: &'static str,
}

pub const DEFAULT: &str = "charles";

const fn v(
    id: &'static str,
    name: &'static str,
    accent: Accent,
    gender: Gender,
    origin: &'static str,
    license: &'static str,
) -> Voice {
    Voice {
        id,
        name,
        accent,
        gender,
        origin,
        license,
    }
}

#[rustfmt::skip]
pub const VOICES: [Voice; 20] = {
    use Accent::*;
    use Gender::*;
    [
        v("alba", "Alba", Scottish, Female, "Alba MacKenna", "CC BY 4.0"),
        v("anna", "Anna", British, Female, "VCTK p228", "CC BY 4.0"),
        v("vera", "Vera", British, Female, "VCTK p229", "CC BY 4.0"),
        v("fantine", "Fantine", British, Female, "VCTK p244", "CC BY 4.0"),
        v("charles", "Charles", British, Male, "VCTK p254", "CC BY 4.0"),
        v("paul", "Paul", British, Male, "VCTK p259", "CC BY 4.0"),
        v("eponine", "Eponine", Scottish, Female, "VCTK p262", "CC BY 4.0"),
        v("azelma", "Azelma", Canadian, Female, "VCTK p303", "CC BY 4.0"),
        v("george", "George", American, Male, "VCTK p315", "CC BY 4.0"),
        v("mary", "Mary", American, Female, "VCTK p333", "CC BY 4.0"),
        v("jane", "Jane", American, Female, "VCTK p339", "CC BY 4.0"),
        v("michael", "Michael", American, Male, "VCTK p360", "CC BY 4.0"),
        v("eve", "Eve", American, Female, "VCTK p361", "CC BY 4.0"),
        v("marius", "Marius", Other, Male, "Kyutai voice donation", "CC0"),
        v("javert", "Javert", Other, Male, "Kyutai voice donation", "CC0"),
        v("estelle", "Estelle", French, Female, "Unmute", "CC0"),
        v("lola", "Lola", Spanish, Female, "Common Voice", "CC0"),
        v("giovanni", "Giovanni", Italian, Male, "Common Voice", "CC0"),
        v("juergen", "Jürgen", German, Male, "Kyutai (source not stated)", "CC BY 4.0 (Kyutai's)"),
        v("daan", "Daan", Dutch, Male, "CML-TTS", "CC BY 4.0"),
    ]
};

pub fn find(id: &str) -> Option<&'static Voice> {
    VOICES.iter().find(|v| v.id == id)
}

pub fn default_voice() -> &'static Voice {
    find(DEFAULT).expect("the default voice is in the table")
}

/// Every voice, grouped by accent in `Accent::ALL` order and, within an
/// accent, by name, whatever the gender.
pub fn in_order() -> impl Iterator<Item = &'static Voice> {
    Accent::ALL.into_iter().flat_map(|accent| {
        let mut voices: Vec<_> = VOICES.iter().filter(|v| v.accent == accent).collect();
        voices.sort_by_key(|v| v.name);
        voices
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_charles_a_british_man() {
        let charles = default_voice();
        assert_eq!(
            (charles.id, charles.name, charles.accent, charles.gender),
            ("charles", "Charles", Accent::British, Gender::Male)
        );
        assert_eq!(charles.origin, "VCTK p254");
    }

    #[test]
    fn a_voice_is_found_by_its_id_alone() {
        assert_eq!(find("alba").unwrap().accent, Accent::Scottish);
        assert_eq!(find("azelma").unwrap().accent, Accent::Canadian);
        assert_eq!(find("eve").unwrap().gender, Gender::Female);
        assert_eq!(find("juergen").unwrap().name, "Jürgen");
        for id in ["", "Charles", "bf_emma", "af_heart", "cosette", "jürgen"] {
            assert!(find(id).is_none(), "{id:?}");
        }
    }

    #[test]
    fn ids_and_names_are_unique() {
        for (i, a) in VOICES.iter().enumerate() {
            for b in &VOICES[i + 1..] {
                assert_ne!(a.id, b.id);
                assert_ne!(a.name, b.name);
            }
        }
    }

    #[test]
    fn every_voice_says_where_it_comes_from_and_under_what_licence() {
        for v in &VOICES {
            assert!(!v.origin.is_empty(), "{}", v.id);
            assert!(v.license.starts_with("CC"), "{}: {}", v.id, v.license);
        }
        let vctk = VOICES.iter().filter(|v| v.origin.starts_with("VCTK p"));
        assert_eq!(vctk.clone().count(), 12);
        assert!(vctk.into_iter().all(|v| v.license == "CC BY 4.0"));
    }

    #[test]
    fn in_order_groups_every_voice_by_accent_british_first() {
        let ordered: Vec<_> = in_order().collect();
        assert_eq!(ordered.len(), VOICES.len());
        let rank = |v: &Voice| Accent::ALL.iter().position(|a| *a == v.accent).unwrap();
        assert!(ordered.windows(2).all(|w| rank(w[0]) <= rank(w[1])));
        let names = |accent| -> Vec<_> {
            ordered
                .iter()
                .filter(|v| v.accent == accent)
                .map(|v| v.name)
                .collect()
        };
        assert_eq!(
            names(Accent::British),
            ["Anna", "Charles", "Fantine", "Paul", "Vera"],
            "by name, whatever the gender"
        );
        assert_eq!(names(Accent::Scottish), ["Alba", "Eponine"]);
        assert_eq!(names(Accent::Other), ["Javert", "Marius"]);
        assert_eq!(names(Accent::Dutch), ["Daan"]);
        assert_eq!(ordered[0].id, "anna");
    }

    #[test]
    fn daan_is_a_dutch_man_from_cml_tts() {
        let daan = find("daan").unwrap();
        assert_eq!(
            (
                daan.name,
                daan.accent,
                daan.gender,
                daan.origin,
                daan.license
            ),
            ("Daan", Accent::Dutch, Gender::Male, "CML-TTS", "CC BY 4.0")
        );
    }

    #[test]
    fn every_accent_has_a_voice_and_a_heading() {
        let names: Vec<_> = Accent::ALL.into_iter().map(Accent::name).collect();
        assert_eq!(
            names,
            [
                "British", "Scottish", "American", "Canadian", "French", "German", "Dutch",
                "Spanish", "Italian", "Other",
            ]
        );
        for accent in Accent::ALL {
            assert!(VOICES.iter().any(|v| v.accent == accent), "{accent:?}");
        }
    }

    /// But daan, whom Kyutai made states of for its newer models alone:
    /// a language whose pack has none is spoken in the default voice.
    #[test]
    fn every_voice_speaks_every_language() {
        use crate::language::Language;
        for language in Language::offered() {
            for v in VOICES.iter().filter(|v| v.id != "daan") {
                assert!(
                    crate::tts::pocket::packs::voice_file(language, v.id).is_ok(),
                    "{} in {language:?}",
                    v.id
                );
            }
        }
        for language in [Language::English, Language::French, Language::Dutch] {
            assert!(crate::tts::pocket::packs::voice_file(language, "daan").is_ok());
        }
    }

    #[test]
    fn gender_has_a_word_for_display() {
        assert_eq!(Gender::Female.word(), "female");
        assert_eq!(Gender::Male.word(), "male");
    }
}
