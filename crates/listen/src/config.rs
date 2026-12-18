//! `config.toml`'s `[dictation]` table; the rest of the file is say's. Every
//! setting has a default, so the table is optional; a bad value is logged
//! and its default used, and a file that is not valid TOML is logged and
//! ignored.

use common::Os;
use serde::Deserialize;
use std::path::Path;

/// The one key that dictates: a modifier pressed alone, on the side named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Key {
    RightCommand,
    RightOption,
    RightControl,
    RightShift,
    Fn,
}

impl Key {
    pub const ALL: [Key; 5] = [
        Key::RightCommand,
        Key::RightOption,
        Key::RightControl,
        Key::RightShift,
        Key::Fn,
    ];

    /// The name people say, for menus.
    pub fn label(self) -> &'static str {
        match self {
            Key::RightCommand => "Right Command",
            Key::RightOption => "Right Option",
            Key::RightControl => "Right Control",
            Key::RightShift => "Right Shift",
            Key::Fn => "Fn",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Key::RightCommand => "right-command",
            Key::RightOption => "right-option",
            Key::RightControl => "right-control",
            Key::RightShift => "right-shift",
            Key::Fn => "fn",
        }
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
    /// Hear the built-in names (`builtin`) too, where the audio says so.
    pub builtin_vocabulary: bool,
    /// Learn the names in a project's docs, with Apple's on-device model,
    /// for the vocabulary of what is dictated there (`learn`).
    pub learn_vocabulary: bool,
    /// The only apps dictation types into, by name, as `Herdr`: the topmost
    /// window of one, brought back to the front for it. Empty, it types
    /// into the window it began in.
    pub apps: Vec<String>,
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
            builtin_vocabulary: true,
            learn_vocabulary: false,
            apps: Vec::new(),
        }
    }
}

/// The table in `config.toml` that holds listen's settings, named for
/// the part as users know it.
pub const TABLE: &str = "dictation";

/// The table under `TABLE` that holds `Background`.
pub const BACKGROUND: &str = "background";

/// The key under `TABLE` that holds `Config::apps`.
pub const APPS: &str = "apps";

/// The most the background's volume takes, as a whole percentage from 0:
/// yours, left alone.
pub const MAX_VOLUME: u32 = 100;

/// The step the menu bar's slider moves the background's volume by.
pub const VOLUME_STEP: u32 = 5;

impl Config {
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
            if name == APPS {
                config.apps = apps(value, &mut warnings);
                continue;
            }
            let one = toml::Table::from_iter([(name.clone(), value)]);
            match Config::deserialize(one) {
                Ok(parsed) => match name.as_str() {
                    "key" => config.key = parsed.key,
                    "language" => config.language = parsed.language,
                    "sounds" => config.sounds = parsed.sounds,
                    "history" => config.history = parsed.history,
                    "builtin_vocabulary" => {
                        config.builtin_vocabulary = parsed.builtin_vocabulary;
                    }
                    "learn_vocabulary" => config.learn_vocabulary = parsed.learn_vocabulary,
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

/// `value`, `apps`, as the names in it, each trimmed, naming each
/// that is none in `warnings`.
fn apps(value: toml::Value, warnings: &mut Vec<String>) -> Vec<String> {
    let toml::Value::Array(entries) = value else {
        warnings.push(format!(
            "ignoring `{TABLE}.{APPS}`: expected an array, found {}",
            value.type_str()
        ));
        return Vec::new();
    };
    let mut apps = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let why = match entry.as_str().map(str::trim) {
            Some("") => "an app's name is empty".to_string(),
            Some(app) => {
                apps.push(app.to_string());
                continue;
            }
            None => format!("expected a string, found {}", entry.type_str()),
        };
        warnings.push(format!("ignoring `{TABLE}.{APPS}[{i}]`: {why}"));
    }
    apps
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
            "[dictation]\nkey = \"right-option\"\nsounds = false\nbackground.volume = 0\nhistory = false\n",
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(config.key, Key::RightOption);
        assert!(!config.sounds);
        assert_eq!(config.background.volume, 0);
        assert!(!config.history);
    }

    /// Learning a project's names from its docs runs Apple's model on
    /// them, so it is the user's to turn on.
    #[test]
    fn the_built_in_vocabulary_is_on_until_turned_off() {
        assert!(Config::default().builtin_vocabulary);
        let (config, warnings) = Config::parse("[dictation]\nbuiltin_vocabulary = false\n");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(!config.builtin_vocabulary);
    }

    #[test]
    fn a_project_s_vocabulary_is_learned_only_once_turned_on() {
        assert!(!Config::default().learn_vocabulary);
        let (config, warnings) = Config::parse("[dictation]\nlearn_vocabulary = true\n");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(config.learn_vocabulary);
        let (config, warnings) = Config::parse("[dictation]\nlearn_vocabulary = \"yes\"\n");
        assert!(!config.learn_vocabulary);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }

    /// The apps dictation types into are named, each trimmed; one that is
    /// no name is ignored, and said to be, and the others stand.
    #[test]
    fn live_mode_s_apps_are_a_list_of_names() {
        assert!(Config::default().apps.is_empty());
        let (config, warnings) = Config::parse("[dictation]\napps = []\n");
        assert_eq!((config, warnings), (Config::default(), vec![]));
        let (config, warnings) =
            Config::parse("[dictation]\napps = [\"Herdr\", \" Visual Studio Code \"]\n");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(config.apps, ["Herdr", "Visual Studio Code"]);
        let (config, warnings) =
            Config::parse("[dictation]\nsounds = false\napps = [\"Herdr\", 3, \"  \", \"Zed\"]\n");
        assert_eq!(config.apps, ["Herdr", "Zed"]);
        assert!(!config.sounds);
        assert_eq!(
            warnings,
            [
                "ignoring `dictation.apps[1]`: expected a string, found integer",
                "ignoring `dictation.apps[2]`: an app's name is empty",
            ]
        );
        let (config, warnings) = Config::parse("[dictation]\napps = \"Herdr\"\n");
        assert!(config.apps.is_empty());
        assert_eq!(
            warnings,
            ["ignoring `dictation.apps`: expected an array, found string"]
        );
    }

    #[test]
    fn a_bad_value_keeps_the_others() {
        let (config, warnings) = Config::parse("[dictation]\nkey = \"space\"\nsounds = false\n");
        assert_eq!(config.key, Key::RightCommand);
        assert!(!config.sounds);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("key"), "{warnings:?}");
    }

    /// The key is one of the 5 modifiers, each pressed alone; a function
    /// key, F13 to F19, is none.
    #[test]
    fn the_keys_are_the_five_modifiers() {
        let names = [
            "right-command",
            "right-option",
            "right-control",
            "right-shift",
            "fn",
        ];
        assert_eq!(Key::ALL.map(Key::name).to_vec(), names);
        for key in Key::ALL {
            let (config, warnings) =
                Config::parse(&format!("[dictation]\nkey = \"{}\"\n", key.name()));
            assert!(warnings.is_empty(), "{warnings:?}");
            assert_eq!(config.key, key);
        }
        let (config, warnings) = Config::parse("[dictation]\nkey = \"f13\"\n");
        assert_eq!(config.key, Key::RightCommand);
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0].contains("unknown variant `f13`"),
            "{warnings:?}"
        );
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
    /// unknown in `[dictation]`, as any other is: `fix` among them, as a
    /// Mac now hears every dictation again.
    #[test]
    fn an_old_key_is_unknown() {
        for text in [
            "[dictation]\nvolume = 20\n",
            "[dictation]\nlatency = 320\n",
            "[dictation]\non_start = \"callbox hush\"\n",
            "[dictation]\nfix = false\n",
            "[dictation]\nfix = true\n",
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
                "ignoring `dictation.x`: unknown field `x`, expected one of `key`, `language`, `sounds`, `background`, `history`, `builtin_vocabulary`, `learn_vocabulary`, `apps`",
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
