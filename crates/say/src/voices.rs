//! Pocket TTS's voices: the 21 of Kyutai's `pocket-tts-without-voice-cloning`
//! under CC BY 4.0 or CC0, each a state the model is put in before it
//! reads (see `tts::pocket`). Every pack has a state of every voice, so any
//! voice speaks any language say speaks. Each is listed under the language
//! Kyutai's model card gives it, and nothing is claimed of its accent;
//! daan, whom the card leaves out, under CML-TTS's Dutch.

use crate::language::Language;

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
    /// Kyutai's label for it, which `voice config` groups the voices by.
    pub language: Language,
    pub gender: Gender,
    /// Whose voice it is, for the notices and the picker.
    pub origin: &'static str,
    pub license: &'static str,
}

pub const DEFAULT: &str = "charles";

const fn v(
    id: &'static str,
    name: &'static str,
    language: Language,
    gender: Gender,
    origin: &'static str,
    license: &'static str,
) -> Voice {
    Voice {
        id,
        name,
        language,
        gender,
        origin,
        license,
    }
}

#[rustfmt::skip]
pub const VOICES: [Voice; 21] = {
    use Gender::*;
    use Language::*;
    [
        v("alba", "Alba", English, Female, "Alba MacKenna", "CC BY 4.0"),
        v("anna", "Anna", English, Female, "VCTK p228", "CC BY 4.0"),
        v("vera", "Vera", English, Female, "VCTK p229", "CC BY 4.0"),
        v("fantine", "Fantine", English, Female, "VCTK p244", "CC BY 4.0"),
        v("charles", "Charles", English, Male, "VCTK p254", "CC BY 4.0"),
        v("paul", "Paul", English, Male, "VCTK p259", "CC BY 4.0"),
        v("eponine", "Eponine", English, Female, "VCTK p262", "CC BY 4.0"),
        v("azelma", "Azelma", English, Female, "VCTK p303", "CC BY 4.0"),
        v("george", "George", English, Male, "VCTK p315", "CC BY 4.0"),
        v("mary", "Mary", English, Female, "VCTK p333", "CC BY 4.0"),
        v("jane", "Jane", English, Female, "VCTK p339", "CC BY 4.0"),
        v("michael", "Michael", English, Male, "VCTK p360", "CC BY 4.0"),
        v("eve", "Eve", English, Female, "VCTK p361", "CC BY 4.0"),
        v("marius", "Marius", English, Male, "Kyutai voice donation", "CC0"),
        v("javert", "Javert", English, Male, "Kyutai voice donation", "CC0"),
        v("estelle", "Estelle", French, Female, "Unmute", "CC0"),
        v("lola", "Lola", Spanish, Female, "Common Voice", "CC0"),
        v("giovanni", "Giovanni", Italian, Male, "Common Voice", "CC0"),
        v("juergen", "Jürgen", German, Male, "Kyutai (source not stated)", "CC BY 4.0 (Kyutai's)"),
        v("daan", "Daan", Dutch, Male, "CML-TTS", "CC BY 4.0"),
        v("rafael", "Rafael", Portuguese, Male, "Kyutai (source not stated)", "CC BY 4.0 (Kyutai's)"),
    ]
};

pub fn find(id: &str) -> Option<&'static Voice> {
    VOICES.iter().find(|v| v.id == id)
}

pub fn default_voice() -> &'static Voice {
    find(DEFAULT).expect("the default voice is in the table")
}

/// Every voice, grouped by language in `Language::ALL` order and, within
/// a language, by name, whatever the gender.
pub fn in_order() -> impl Iterator<Item = &'static Voice> {
    Language::ALL.into_iter().flat_map(|language| {
        let mut voices: Vec<_> = VOICES.iter().filter(|v| v.language == language).collect();
        voices.sort_by_key(|v| v.name);
        voices
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_charles_an_english_man() {
        let charles = default_voice();
        assert_eq!(
            (charles.id, charles.name, charles.language, charles.gender),
            ("charles", "Charles", Language::English, Gender::Male)
        );
        assert_eq!(charles.origin, "VCTK p254");
    }

    #[test]
    fn a_voice_is_found_by_its_id_alone() {
        assert_eq!(find("alba").unwrap().language, Language::English);
        assert_eq!(find("estelle").unwrap().language, Language::French);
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
    fn in_order_groups_every_voice_by_its_language_english_first() {
        let ordered: Vec<_> = in_order().collect();
        assert_eq!(ordered.len(), VOICES.len());
        let rank = |v: &Voice| Language::ALL.iter().position(|l| *l == v.language).unwrap();
        assert!(ordered.windows(2).all(|w| rank(w[0]) <= rank(w[1])));
        let names = |language| -> Vec<_> {
            ordered
                .iter()
                .filter(|v| v.language == language)
                .map(|v| v.name)
                .collect()
        };
        assert_eq!(
            names(Language::English),
            [
                "Alba", "Anna", "Azelma", "Charles", "Eponine", "Eve", "Fantine", "George", "Jane",
                "Javert", "Marius", "Mary", "Michael", "Paul", "Vera",
            ],
            "by name, whatever the gender"
        );
        assert_eq!(names(Language::French), ["Estelle"]);
        assert_eq!(names(Language::German), ["Jürgen"]);
        assert_eq!(names(Language::Spanish), ["Lola"]);
        assert_eq!(names(Language::Portuguese), ["Rafael"]);
        assert_eq!(names(Language::Italian), ["Giovanni"]);
        assert_eq!(names(Language::Dutch), ["Daan"]);
        assert_eq!(ordered[0].id, "alba");
    }

    #[test]
    fn daan_is_a_dutch_man_from_cml_tts() {
        let daan = find("daan").unwrap();
        assert_eq!(
            (
                daan.name,
                daan.language,
                daan.gender,
                daan.origin,
                daan.license
            ),
            (
                "Daan",
                Language::Dutch,
                Gender::Male,
                "CML-TTS",
                "CC BY 4.0"
            )
        );
    }

    /// Kyutai's card labels him pt and, as for juergen, states no source
    /// or licence of his own: he is in on the same footing.
    #[test]
    fn rafael_is_a_portuguese_man_on_juergen_s_footing() {
        let rafael = find("rafael").unwrap();
        let juergen = find("juergen").unwrap();
        assert_eq!(
            (rafael.name, rafael.language, rafael.gender),
            ("Rafael", Language::Portuguese, Gender::Male)
        );
        assert_eq!(
            (rafael.origin, rafael.license),
            (juergen.origin, juergen.license)
        );
        assert_eq!(VOICES.len(), 21);
    }

    #[test]
    fn every_voice_speaks_every_language() {
        for language in Language::offered() {
            for v in VOICES {
                assert!(
                    crate::tts::pocket::packs::voice_file(language, v.id).is_ok(),
                    "{} in {language:?}",
                    v.id
                );
            }
        }
    }

    #[test]
    fn gender_has_a_word_for_display() {
        assert_eq!(Gender::Female.word(), "female");
        assert_eq!(Gender::Male.word(), "male");
    }
}
