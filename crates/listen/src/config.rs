//! `config.toml`'s `[dictation]` table; the rest of the file is say's. Every
//! setting has a default, so the table is optional; a bad value is logged
//! and its default used, and a file that is not valid TOML is logged and
//! ignored.

use crate::fix;
use common::Os;
use serde::Deserialize;
use std::path::Path;

/// The one key that dictates: a modifier pressed alone, on the side named,
/// or a function key that types nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Key {
    RightCommand,
    RightOption,
    RightControl,
    RightShift,
    Fn,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
}

impl Key {
    pub const ALL: [Key; 12] = [
        Key::RightCommand,
        Key::RightOption,
        Key::RightControl,
        Key::RightShift,
        Key::Fn,
        Key::F13,
        Key::F14,
        Key::F15,
        Key::F16,
        Key::F17,
        Key::F18,
        Key::F19,
    ];

    /// The name people say, for menus.
    pub fn label(self) -> &'static str {
        match self {
            Key::RightCommand => "Right Command",
            Key::RightOption => "Right Option",
            Key::RightControl => "Right Control",
            Key::RightShift => "Right Shift",
            Key::Fn => "Fn",
            Key::F13 => "F13",
            Key::F14 => "F14",
            Key::F15 => "F15",
            Key::F16 => "F16",
            Key::F17 => "F17",
            Key::F18 => "F18",
            Key::F19 => "F19",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Key::RightCommand => "right-command",
            Key::RightOption => "right-option",
            Key::RightControl => "right-control",
            Key::RightShift => "right-shift",
            Key::Fn => "fn",
            Key::F13 => "f13",
            Key::F14 => "f14",
            Key::F15 => "f15",
            Key::F16 => "f16",
            Key::F17 => "f17",
            Key::F18 => "f18",
            Key::F19 => "f19",
        }
    }

    /// A modifier changes what other keys do while it is down, so text is
    /// held back until it is up; a function key changes nothing.
    pub fn is_modifier(self) -> bool {
        matches!(
            self,
            Key::RightCommand | Key::RightOption | Key::RightControl | Key::RightShift | Key::Fn
        )
    }
}

/// What listen hears, and off the Mac which model hears it: English,
/// through Parakeet Unified, which was made to stream; or any of the 25
/// languages Parakeet TDT v3 tells apart itself, which hears English a
/// little worse and later. On a Mac Parakeet Ultra hears both, so there
/// it is no setting (`offered`): the file's is read, and picks nothing.
/// Neither v3 nor Ultra can be told a language, so there is no list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Language {
    English,
    Any,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::English, Language::Any];

    /// Whether the language is a setting on `os`: where it picks the
    /// model, everywhere but a Mac, whose one model hears every language.
    pub fn offered(os: Os) -> bool {
        os != Os::Mac
    }

    /// The name people say, for menus.
    pub fn label(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::Any => "Any language",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Language::English => "english",
            Language::Any => "any",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub key: Key,
    pub language: Language,
    /// A sound when dictation starts and stops.
    pub sounds: bool,
    /// The Mac's other sound while you dictate.
    pub background: Background,
    /// Keep the last few dictations, for `callbox history`.
    pub history: bool,
    /// Hear a dictation again whole as it ends, and type it as heard so
    /// (`fix`), where that is offered.
    pub fix: bool,
}

/// `[dictation.background]`: what the Mac's other sound does while you
/// dictate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Background {
    /// How loud it plays, as a percentage of your volume: 0 mutes it, 100
    /// leaves it alone.
    pub volume: u32,
}

impl Default for Background {
    fn default() -> Self {
        Background { volume: 50 }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            key: Key::RightCommand,
            language: Language::English,
            sounds: true,
            background: Background::default(),
            history: true,
            fix: true,
        }
    }
}

/// The table in `config.toml` that holds listen's settings, named for
/// the part as users know it.
pub const TABLE: &str = "dictation";

/// The table under `TABLE` that holds `Background`.
pub const BACKGROUND: &str = "background";

/// The most the background's volume takes, as a whole percentage from 0:
/// yours, left alone.
pub const MAX_VOLUME: u32 = 100;

/// The step the menu bar's slider moves the background's volume by.
pub const VOLUME_STEP: u32 = 5;

impl Config {
    /// Whether this system hears dictations again, as `fixes_on` says
    /// for it.
    pub fn fixes(&self) -> bool {
        self.fixes_on(Os::HERE)
    }

    /// Whether dictations are heard again on `os`, and put right: where
    /// `fix` says it is offered, a Mac, whose Parakeet Ultra hears every
    /// language whole.
    pub fn fixes_on(&self, os: Os) -> bool {
        self.fix && fix::offered(os)
    }

    /// Parse `text`, keeping each valid setting and naming each bad one.
    pub fn parse(text: &str) -> (Config, Vec<String>) {
        let mut warnings = Vec::new();
        let mut document: toml::Table = match text.parse() {
            Ok(document) => document,
            Err(e) => {
                warnings.push(format!("config is not valid TOML, using defaults: {e}"));
                return (Config::default(), warnings);
            }
        };
        // The file is say's too: only `[dictation]` is listen's to read.
        let table = match document.remove(TABLE) {
            None => toml::Table::new(),
            Some(toml::Value::Table(table)) => table,
            Some(_) => {
                warnings.push(format!("`{TABLE}` is not a table, using defaults"));
                return (Config::default(), warnings);
            }
        };
        let mut config = Config::default();
        for (name, value) in table {
            if name == BACKGROUND {
                config.background = Background::parse(value, &mut warnings);
                continue;
            }
            let one = toml::Table::from_iter([(name.clone(), value)]);
            match Config::deserialize(one) {
                Ok(parsed) => match name.as_str() {
                    "key" => config.key = parsed.key,
                    "language" => config.language = parsed.language,
                    "sounds" => config.sounds = parsed.sounds,
                    "history" => config.history = parsed.history,
                    "fix" => config.fix = parsed.fix,
                    _ => {}
                },
                Err(e) => warnings.push(format!("ignoring `{TABLE}.{name}`: {}", e.message())),
            }
        }
        (config, warnings)
    }

    /// Read `path`; a missing file is the defaults, silently.
    pub fn load(path: &Path) -> (Config, Vec<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => Config::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Config::default(), vec![]),
            Err(e) => (
                Config::default(),
                vec![format!("cannot read {}: {e}", path.display())],
            ),
        }
    }
}

impl Background {
    /// `value`, `[dictation.background]`, keeping each valid setting and
    /// naming each bad one in `warnings`.
    fn parse(value: toml::Value, warnings: &mut Vec<String>) -> Background {
        let mut background = Background::default();
        let toml::Value::Table(table) = value else {
            warnings.push(format!(
                "ignoring `{TABLE}.{BACKGROUND}`: expected a table, found {}",
                value.type_str()
            ));
            return background;
        };
        for (name, value) in table {
            let one = toml::Table::from_iter([(name.clone(), value)]);
            match Background::deserialize(one) {
                Ok(parsed) => background.volume = parsed.volume,
                Err(e) => warnings.push(format!(
                    "ignoring `{TABLE}.{BACKGROUND}.{name}`: {}",
                    e.message()
                )),
            }
        }
        if background.volume > MAX_VOLUME {
            warnings.push(format!(
                "{TABLE}.{BACKGROUND}.volume: {} is over {MAX_VOLUME}; using 50",
                background.volume
            ));
            background.volume = Background::default().volume;
        }
        background
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_is_the_defaults() {
        let (config, warnings) = Config::parse("");
        assert_eq!(config, Config::default());
        assert!(warnings.is_empty());
    }

    #[test]
    fn every_setting_parses() {
        let (config, warnings) = Config::parse(
            "[dictation]\nkey = \"right-option\"\nsounds = false\nbackground.volume = 0\nhistory = false\nfix = false\n",
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(config.key, Key::RightOption);
        assert!(!config.sounds);
        assert_eq!(config.background.volume, 0);
        assert!(!config.history);
        assert!(!config.fix);
    }

    /// Parakeet Ultra hears every language on a Mac, so any is heard
    /// again there, as English is.
    #[test]
    fn dictations_are_heard_again_on_a_mac_unless_turned_off() {
        for language in Language::ALL {
            let config = Config {
                language,
                ..Config::default()
            };
            assert!(config.fix);
            assert!(config.fixes_on(Os::Mac), "{language:?}");
            assert!(!config.fixes_on(Os::Linux), "{language:?}");
            assert!(!config.fixes_on(Os::Windows), "{language:?}");
        }
        let off = Config::parse("[dictation]\nfix = false\n").0;
        assert!(!off.fixes_on(Os::Mac));
    }

    #[test]
    fn a_bad_value_keeps_the_others() {
        let (config, warnings) = Config::parse("[dictation]\nkey = \"space\"\nsounds = false\n");
        assert_eq!(config.key, Key::RightCommand);
        assert!(!config.sounds);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("key"), "{warnings:?}");
    }

    #[test]
    fn an_unknown_setting_is_named() {
        let (_, warnings) = Config::parse("[dictation]\nvoice = \"charles\"\n");
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("voice"), "{warnings:?}");
    }

    #[test]
    fn listen_hears_english_unless_told_any_language() {
        assert_eq!(Config::default().language, Language::English);
        let (config, warnings) = Config::parse("[dictation]\nlanguage = \"any\"\n");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(config.language, Language::Any);
        let (config, warnings) = Config::parse("[dictation]\nlanguage = \"french\"\n");
        assert_eq!(config.language, Language::English);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("language"), "{warnings:?}");
    }

    /// A Mac's one model hears every language, so there is none to pick
    /// there; the file's is still read, with no warning, as it was
    /// written when there was, or on another system.
    #[test]
    fn the_language_is_a_setting_everywhere_but_a_mac() {
        assert!(!Language::offered(Os::Mac));
        assert!(Language::offered(Os::Linux));
        assert!(Language::offered(Os::Windows));
        for language in Language::ALL {
            let text = format!("[dictation]\nlanguage = \"{}\"\n", language.name());
            let (config, warnings) = Config::parse(&text);
            assert!(warnings.is_empty(), "{warnings:?}");
            assert_eq!(config.language, language);
        }
    }

    #[test]
    fn a_language_is_named_as_written_and_as_said() {
        for language in Language::ALL {
            let text = format!("[dictation]\nlanguage = \"{}\"\n", language.name());
            assert_eq!(Config::parse(&text).0.language, language);
        }
        assert_eq!(Language::English.label(), "English");
        assert_eq!(Language::Any.label(), "Any language");
    }

    /// A key of the old `[listen]` table, or one it no longer had, is
    /// unknown in `[dictation]`, as any other is.
    #[test]
    fn an_old_key_is_unknown() {
        for text in [
            "[dictation]\nvolume = 20\n",
            "[dictation]\nlatency = 320\n",
            "[dictation]\non_start = \"callbox hush\"\n",
        ] {
            let (config, warnings) = Config::parse(text);
            assert_eq!(config, Config::default(), "{text}");
            assert_eq!(warnings.len(), 1, "{text}: {warnings:?}");
            assert!(
                warnings[0].starts_with("ignoring `dictation."),
                "{warnings:?}"
            );
        }
    }

    #[test]
    fn the_background_volume_defaults_to_50() {
        assert_eq!(Config::default().background.volume, 50);
    }

    /// The background's settings are a table of their own, written as
    /// one or as dotted keys under `[dictation]`.
    #[test]
    fn the_background_is_a_table_of_its_own() {
        for text in [
            "[dictation]\nbackground.volume = 20\n",
            "[dictation]\nkey = \"fn\"\n\n[dictation.background]\nvolume = 20\n",
        ] {
            let (config, warnings) = Config::parse(text);
            assert!(warnings.is_empty(), "{text}: {warnings:?}");
            assert_eq!(config.background.volume, 20, "{text}");
        }
        let (config, warnings) =
            Config::parse("[dictation]\nsounds = false\nbackground = 20\n\n[dictation.x]\ny = 1\n");
        assert_eq!(config.background, Background::default());
        assert!(!config.sounds, "the rest still counts");
        assert_eq!(
            warnings,
            [
                "ignoring `dictation.background`: expected a table, found integer",
                "ignoring `dictation.x`: unknown field `x`, expected one of `key`, `language`, `sounds`, `background`, `history`, `fix`",
            ]
        );
        let (config, warnings) =
            Config::parse("[dictation.background]\nvolume = \"loud\"\npitch = 3\n");
        assert_eq!(config.background, Background::default());
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(
            warnings[0].starts_with("ignoring `dictation.background.pitch`: "),
            "{warnings:?}"
        );
        assert!(
            warnings[1].starts_with("ignoring `dictation.background.volume`: "),
            "{warnings:?}"
        );
    }

    #[test]
    fn a_background_volume_over_100_falls_back() {
        let (config, warnings) = Config::parse("[dictation]\nbackground.volume = 150\n");
        assert_eq!(config.background.volume, 50);
        assert_eq!(
            warnings,
            ["dictation.background.volume: 150 is over 100; using 50"]
        );
    }

    #[test]
    fn invalid_toml_is_the_defaults() {
        let (config, warnings) = Config::parse("[dictation]\nkey = ");
        assert_eq!(config, Config::default());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn listen_reads_its_own_table_and_nothing_else() {
        let text = "key = \"fn\"\n\n[speech]\nvoice = \"charles\"\n\n[listen]\nkey = \"f13\"\n\n[projects.\"~/x\"]\nvoice = \"eve\"\n\n[dictation]\nkey = \"right-option\"\nbackground.volume = 0\n";
        let (c, warnings) = Config::parse(text);
        assert_eq!((c.key, c.background.volume), (Key::RightOption, 0));
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(Config::parse("key = \"fn\"\n").0, Config::default());
        assert_eq!(
            Config::parse("[listen]\nkey = \"fn\"\n").0,
            Config::default(),
            "the old table is not listen's"
        );
    }

    #[test]
    fn an_unknown_key_in_dictation_s_table_is_a_warning() {
        let (_, warnings) = Config::parse("[dictation]\nengine = \"onnx\"\n");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }
}
