//! Pocket TTS's voices: the 21 of Kyutai's `pocket-tts-without-voice-cloning`
//! under CC BY 4.0 or CC0, and 8 lineofflight cloned from Kokoro's voices
//! (Apache-2.0) with Kyutai's voice-cloning model; each a state the model
//! is put in before it reads (see `tts::pocket`). Every pack has a state
//! of every voice, so any voice speaks any language say speaks. Each is
//! listed under the language Kyutai's model card gives it, and nothing is
//! claimed of its accent; daan, whom the card leaves out, under CML-TTS's
//! Dutch, and Kokoro's under the language Kokoro speaks them in.
//!
//! Beside them, the user's own: a directory each in the data directory's
//! `voices` folder (see `common::paths`), found by `scan`, with no
//! language or gender of their own.

use crate::language::Language;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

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
    /// Kyutai's label for it, which `voice config` groups the voices by;
    /// `None` for the user's own.
    pub language: Option<Language>,
    pub gender: Option<Gender>,
    /// Whose voice it is, for the notices and the picker.
    pub origin: &'static str,
    pub license: &'static str,
}

pub const DEFAULT: &str = "charles";

/// The longest id a user's voice may have.
pub const MAX_ID: usize = 32;

/// What `voice config` heads the user's own voices with.
pub const OWN_HEADING: &str = "Your voices";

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
        language: Some(language),
        gender: Some(gender),
        origin,
        license,
    }
}

#[rustfmt::skip]
pub const VOICES: [Voice; 29] = {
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
        v("emma", "Emma", English, Female, "Kokoro bf_emma (hexgrad)", "Apache-2.0"),
        v("heart", "Heart", English, Female, "Kokoro af_heart (hexgrad)", "Apache-2.0"),
        v("bella", "Bella", English, Female, "Kokoro af_bella (hexgrad)", "Apache-2.0"),
        v("nicole", "Nicole", English, Female, "Kokoro af_nicole (hexgrad)", "Apache-2.0"),
        v("siwis", "Siwis", French, Female, "Kokoro ff_siwis (hexgrad)", "Apache-2.0"),
        v("alex", "Alex", Spanish, Male, "Kokoro em_alex (hexgrad)", "Apache-2.0"),
        v("dora", "Dora", Portuguese, Female, "Kokoro pf_dora (hexgrad)", "Apache-2.0"),
        v("sara", "Sara", Italian, Female, "Kokoro if_sara (hexgrad)", "Apache-2.0"),
    ]
};

/// The user's voices found so far: leaked, so each is as `'static` as the
/// table's, and only ever added to, so a voice is leaked once however
/// often its folder is scanned.
static OWN: Mutex<Vec<&'static Voice>> = Mutex::new(Vec::new());

fn own() -> MutexGuard<'static, Vec<&'static Voice>> {
    OWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Finds the user's voices afresh: what `find` asks on a miss.
type Rescan = dyn Fn() + Send + Sync;

/// The daemon's `Rescan`, set once, so a voice cloned while it runs is
/// found at once. Tests never set it, so none reads the user's folder.
static RESCAN: OnceLock<Box<Rescan>> = OnceLock::new();

/// Has `find` call `rescan` on a miss, and look again; only the first
/// call counts.
pub fn rescan_with(rescan: impl Fn() + Send + Sync + 'static) {
    let _ = RESCAN.set(Box::new(rescan));
}

/// The voice `id` names: the table's, else one of the user's found so
/// far, else, where a rescan is set and `id` could name a user's voice,
/// one it finds now. Touches nothing but memory unless it rescans.
pub fn find(id: &str) -> Option<&'static Voice> {
    find_or(id, RESCAN.get().map(|rescan| &**rescan))
}

/// As `find`, rescanning with `rescan`, if any.
fn find_or(id: &str, rescan: Option<&Rescan>) -> Option<&'static Voice> {
    let found = || {
        VOICES
            .iter()
            .find(|v| v.id == id)
            .or_else(|| own().iter().copied().find(|v| v.id == id))
    };
    found().or_else(|| {
        let rescan = rescan.filter(|_| valid_id(id).is_ok())?;
        rescan();
        found()
    })
}

/// Whether it is one of the user's own voices.
pub fn is_own(voice: &Voice) -> bool {
    voice.language.is_none()
}

/// Whether `id` may name a user's voice, or the rule it breaks: lower-case
/// ASCII letters, digits and hyphens, a letter first, at most `MAX_ID`,
/// and none of the table's.
pub fn valid_id(id: &str) -> Result<(), String> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if !id.chars().all(plain) {
        return Err(format!(
            "{id:?} is not a voice id: lower-case letters, digits and hyphens only"
        ));
    }
    if !id.starts_with(|c: char| c.is_ascii_lowercase()) {
        return Err(format!("{id:?} is not a voice id: a letter first"));
    }
    if id.len() > MAX_ID {
        return Err(format!(
            "{id:?} is not a voice id: {MAX_ID} characters at most"
        ));
    }
    if VOICES.iter().any(|v| v.id == id) {
        return Err(format!("{id} is a built-in voice"));
    }
    Ok(())
}

/// Finds the user's voices in `dir`, a directory each named by its id,
/// adding those not found before; a directory whose name is no id is
/// skipped, with a warning. Returns how many of `dir`'s are found: none
/// when there is no `dir`.
pub fn scan(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut found = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().into_owned();
        if let Err(why) = valid_id(&id) {
            tracing::warn!("voices {}: {why}; skipped", path.display());
            continue;
        }
        let mut own = own();
        if !own.iter().any(|v| v.id == id) {
            own.push(leaked(id));
        }
        found += 1;
    }
    found
}

/// The user's voice `id`, leaked: named by its id with its first letter
/// upper-cased, of no language or gender.
fn leaked(id: String) -> &'static Voice {
    let mut name = id.clone();
    name[..1].make_ascii_uppercase();
    Box::leak(Box::new(Voice {
        id: Box::leak(id.into_boxed_str()),
        name: Box::leak(name.into_boxed_str()),
        language: None,
        gender: None,
        origin: "yours",
        license: "yours",
    }))
}

pub fn default_voice() -> &'static Voice {
    find(DEFAULT).expect("the default voice is in the table")
}

/// Every voice, the table's grouped by language in `Language::ALL` order
/// and, within a language, by name, whatever the gender; then the user's,
/// by id.
pub fn in_order() -> impl Iterator<Item = &'static Voice> {
    let mut own = own().clone();
    own.sort_by_key(|v| v.id);
    Language::ALL
        .into_iter()
        .flat_map(|language| {
            let mut voices: Vec<_> = VOICES
                .iter()
                .filter(|v| v.language == Some(language))
                .collect();
            voices.sort_by_key(|v| v.name);
            voices
        })
        .chain(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_charles_an_english_man() {
        let charles = default_voice();
        assert_eq!(
            (charles.id, charles.name, charles.language, charles.gender),
            (
                "charles",
                "Charles",
                Some(Language::English),
                Some(Gender::Male)
            )
        );
        assert_eq!(charles.origin, "VCTK p254");
    }

    #[test]
    fn a_voice_is_found_by_its_id_alone() {
        assert_eq!(find("alba").unwrap().language, Some(Language::English));
        assert_eq!(find("estelle").unwrap().language, Some(Language::French));
        assert_eq!(find("eve").unwrap().gender, Some(Gender::Female));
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
            assert!(
                v.license.starts_with("CC") || v.license == "Apache-2.0",
                "{}: {}",
                v.id,
                v.license
            );
        }
        let vctk = VOICES.iter().filter(|v| v.origin.starts_with("VCTK p"));
        assert_eq!(vctk.clone().count(), 12);
        assert!(vctk.into_iter().all(|v| v.license == "CC BY 4.0"));
    }

    #[test]
    fn in_order_groups_every_voice_by_its_language_english_first() {
        let ordered: Vec<_> = in_order().filter(|v| !is_own(v)).collect();
        assert_eq!(ordered.len(), VOICES.len());
        let rank = |v: &Voice| {
            Language::ALL
                .iter()
                .position(|l| Some(*l) == v.language)
                .unwrap()
        };
        assert!(ordered.windows(2).all(|w| rank(w[0]) <= rank(w[1])));
        let names = |language| -> Vec<_> {
            ordered
                .iter()
                .filter(|v| v.language == Some(language))
                .map(|v| v.name)
                .collect()
        };
        assert_eq!(
            names(Language::English),
            [
                "Alba", "Anna", "Azelma", "Bella", "Charles", "Emma", "Eponine", "Eve", "Fantine",
                "George", "Heart", "Jane", "Javert", "Marius", "Mary", "Michael", "Nicole", "Paul",
                "Vera",
            ],
            "by name, whatever the gender"
        );
        assert_eq!(names(Language::French), ["Estelle", "Siwis"]);
        assert_eq!(names(Language::German), ["Jürgen"]);
        assert_eq!(names(Language::Spanish), ["Alex", "Lola"]);
        assert_eq!(names(Language::Portuguese), ["Dora", "Rafael"]);
        assert_eq!(names(Language::Italian), ["Giovanni", "Sara"]);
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
                Some(Language::Dutch),
                Some(Gender::Male),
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
            ("Rafael", Some(Language::Portuguese), Some(Gender::Male))
        );
        assert_eq!(
            (rafael.origin, rafael.license),
            (juergen.origin, juergen.license)
        );
    }

    /// Clones of Kokoro's voices, each made with Kyutai's voice-cloning
    /// model from Kokoro's own output, named as Kokoro names it without its
    /// prefix, and listed under the language Kokoro speaks it in.
    #[test]
    fn kokoro_s_voices_are_named_and_credited_as_kokoro_gives_them() {
        use Gender::*;
        use Language::*;
        let kokoro = [
            ("emma", "Emma", English, Female, "bf_emma"),
            ("heart", "Heart", English, Female, "af_heart"),
            ("bella", "Bella", English, Female, "af_bella"),
            ("nicole", "Nicole", English, Female, "af_nicole"),
            ("siwis", "Siwis", French, Female, "ff_siwis"),
            ("alex", "Alex", Spanish, Male, "em_alex"),
            ("dora", "Dora", Portuguese, Female, "pf_dora"),
            ("sara", "Sara", Italian, Female, "if_sara"),
        ];
        for (id, name, language, gender, theirs) in kokoro {
            let voice = find(id).unwrap();
            assert_eq!(
                (
                    voice.name,
                    voice.language,
                    voice.gender,
                    voice.origin,
                    voice.license
                ),
                (
                    name,
                    Some(language),
                    Some(gender),
                    format!("Kokoro {theirs} (hexgrad)").as_str(),
                    "Apache-2.0"
                )
            );
        }
        let from_kokoro = VOICES.iter().filter(|v| v.origin.starts_with("Kokoro "));
        assert_eq!(from_kokoro.count(), kokoro.len());
        assert_eq!(VOICES.len(), 29);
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

    /// A voices folder of its own, holding a directory for each of `ids`.
    /// Each test that scans names voices no other test does, as the
    /// voices it registers are the whole process's.
    fn folder(ids: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for id in ids {
            std::fs::create_dir(dir.path().join(id)).unwrap();
        }
        dir
    }

    #[test]
    fn a_user_voice_is_found_once_its_folder_is_scanned() {
        let dir = folder(&["me", "other-1"]);
        std::fs::write(dir.path().join(".DS_Store"), b"").unwrap();
        assert_eq!(scan(dir.path()), 2, "a file is no voice");
        let me = find("me").unwrap();
        assert_eq!(scan(dir.path()), 2);
        assert!(std::ptr::eq(find("me").unwrap(), me), "leaked once");
        assert_eq!(in_order().filter(|v| v.id == "me").count(), 1);
        assert_eq!(
            (me.id, me.name, me.language, me.gender),
            ("me", "Me", None, None)
        );
        assert_eq!((me.origin, me.license), ("yours", "yours"));
        assert!(is_own(me));
        assert!(!is_own(default_voice()));
        assert_eq!(find("other-1").unwrap().name, "Other-1");
        assert_eq!(scan(&dir.path().join("missing")), 0);
    }

    #[test]
    fn a_user_voice_never_shadows_a_built_in_one() {
        let dir = folder(&["charles"]);
        assert_eq!(scan(dir.path()), 0);
        let charles = find("charles").unwrap();
        assert_eq!(charles.origin, "VCTK p254");
        assert!(!is_own(charles));
        assert_eq!(
            valid_id("charles").unwrap_err(),
            "charles is a built-in voice"
        );
    }

    #[test]
    fn ids_are_plain() {
        let longest = "a".repeat(MAX_ID);
        for id in ["me", "hakan-2", "a", longest.as_str()] {
            assert_eq!(valid_id(id), Ok(()), "{id:?}");
        }
        let long = "a".repeat(MAX_ID + 1);
        for id in ["Emma", "me too", "-me", "1me", "", long.as_str(), "é"] {
            assert!(valid_id(id).is_err(), "{id:?}");
        }
        assert_eq!(
            valid_id("Emma").unwrap_err(),
            r#""Emma" is not a voice id: lower-case letters, digits and hyphens only"#
        );
        assert_eq!(
            valid_id("1me").unwrap_err(),
            r#""1me" is not a voice id: a letter first"#
        );
        assert_eq!(
            valid_id(&long).unwrap_err(),
            format!("{long:?} is not a voice id: 32 characters at most")
        );
    }

    #[test]
    fn in_order_lists_the_user_s_voices_after_the_languages() {
        let dir = folder(&["order-b", "order-a"]);
        assert_eq!(scan(dir.path()), 2);
        let ordered: Vec<_> = in_order().collect();
        let first = ordered.iter().position(|v| is_own(v)).unwrap();
        assert_eq!(first, VOICES.len(), "the table's first");
        let own: Vec<_> = ordered[first..].iter().map(|v| v.id).collect();
        assert!(ordered[first..].iter().all(|v| is_own(v)), "{own:?}");
        assert!(own.windows(2).all(|w| w[0] < w[1]), "by id: {own:?}");
        assert!(own.contains(&"order-a") && own.contains(&"order-b"));
    }

    #[test]
    fn a_miss_asks_the_rescan_and_looks_again() {
        let dir = folder(&[]);
        let path = dir.path().to_path_buf();
        let rescan = move || {
            scan(&path);
        };
        assert!(find_or("hook-me", Some(&rescan)).is_none());
        std::fs::create_dir(dir.path().join("hook-me")).unwrap();
        assert_eq!(find_or("hook-me", Some(&rescan)).unwrap().id, "hook-me");
        assert!(find("hook-me").is_some(), "found for good");
    }

    #[test]
    fn without_a_rescan_a_miss_stays_a_miss() {
        let dir = folder(&["unhooked-me"]);
        assert!(find_or("unhooked-me", None).is_none());
        assert_eq!(scan(dir.path()), 1);
        assert!(find_or("unhooked-me", None).is_some());
    }

    #[test]
    fn gender_has_a_word_for_display() {
        assert_eq!(Gender::Female.word(), "female");
        assert_eq!(Gender::Male.word(), "male");
    }
}
