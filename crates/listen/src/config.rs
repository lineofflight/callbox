//! `config.toml`'s `[listen]` table; the rest of the file is say's. Every
//! setting has a default, so the table is optional; a bad value is logged
//! and its default used, and a file that is not valid TOML is logged and
//! ignored.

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

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub key: Key,
    /// A sound when dictation starts and stops.
    pub sounds: bool,
    /// The Mac's volume while you dictate, as a percentage of yours: 0
    /// mutes it, 100 leaves it alone.
    pub volume: u32,
    /// A command run, without waiting, as each dictation starts.
    pub on_start: Option<String>,
    /// Keep the last few dictations, for `voice history`.
    pub history: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            key: Key::RightCommand,
            sounds: true,
            volume: 20,
            on_start: None,
            history: true,
        }
    }
}

/// The table in `config.toml` that holds listen's settings.
pub const TABLE: &str = "listen";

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
        // The file is say's too: only `[listen]` is listen's to read.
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
            // listen hears through one window now; a file that chose
            // between two is told so, not that the key is unknown.
            if name == "latency" {
                warnings
                    .push("latency is no longer a setting: listen hears at one pace now".into());
                continue;
            }
            let one = toml::Table::from_iter([(name.clone(), value)]);
            match Config::deserialize(one) {
                Ok(parsed) => match name.as_str() {
                    "key" => config.key = parsed.key,
                    "sounds" => config.sounds = parsed.sounds,
                    "volume" => config.volume = parsed.volume,
                    "on_start" => config.on_start = parsed.on_start,
                    "history" => config.history = parsed.history,
                    _ => {}
                },
                Err(e) => warnings.push(format!("ignoring `{TABLE}.{name}`: {}", e.message())),
            }
        }
        if config.volume > 100 {
            warnings.push(format!("volume {} is over 100; using 20", config.volume));
            config.volume = 20;
        }
        if config
            .on_start
            .as_deref()
            .is_some_and(|c| c.trim().is_empty())
        {
            config.on_start = None;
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
            "[listen]\nkey = \"right-option\"\nsounds = false\nvolume = 0\non_start = \"voice hush\"\nhistory = false\n",
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(config.key, Key::RightOption);
        assert!(!config.sounds);
        assert_eq!(config.volume, 0);
        assert_eq!(config.on_start.as_deref(), Some("voice hush"));
        assert!(!config.history);
    }

    #[test]
    fn a_bad_value_keeps_the_others() {
        let (config, warnings) = Config::parse("[listen]\nkey = \"space\"\nsounds = false\n");
        assert_eq!(config.key, Key::RightCommand);
        assert!(!config.sounds);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("key"), "{warnings:?}");
    }

    #[test]
    fn an_unknown_setting_is_named() {
        let (_, warnings) = Config::parse("[listen]\nvoice = \"charles\"\n");
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("voice"), "{warnings:?}");
    }

    #[test]
    fn a_latency_key_is_unknown_now() {
        let (config, warnings) = Config::parse("[listen]\nlatency = 320\n");
        assert_eq!(config, Config::default());
        assert_eq!(
            warnings,
            ["latency is no longer a setting: listen hears at one pace now"]
        );
    }

    #[test]
    fn a_volume_over_100_falls_back() {
        let (config, warnings) = Config::parse("[listen]\nvolume = 150\n");
        assert_eq!(config.volume, 20);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn invalid_toml_is_the_defaults() {
        let (config, warnings) = Config::parse("[listen]\nkey = ");
        assert_eq!(config, Config::default());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn a_blank_on_start_is_none() {
        let (config, _) = Config::parse("[listen]\non_start = \"  \"\n");
        assert_eq!(config.on_start, None);
    }

    #[test]
    fn listen_reads_its_own_table_and_nothing_else() {
        let text = "voice = \"charles\"\nkey = \"fn\"\n\n[projects.\"~/x\"]\nvoice = \"eve\"\n\n[listen]\nkey = \"right-option\"\nvolume = 0\n";
        let (c, warnings) = Config::parse(text);
        assert_eq!((c.key, c.volume), (Key::RightOption, 0));
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(Config::parse("key = \"fn\"\n").0, Config::default());
    }

    #[test]
    fn an_unknown_key_in_listen_s_table_is_a_warning() {
        let (_, warnings) = Config::parse("[listen]\nengine = \"onnx\"\n");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }
}
