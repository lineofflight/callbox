//! `callbox config get` and `callbox config set`: the settings the screen
//! edits, the character agents speak in and the apps dictation types
//! into, read and written one at a time, for scripts and the menu bar app.
//! Each goes by its place in the file: say's four user-wide settings as
//! `speech.<key>`, listen's as `dictation.<key>`, off a Mac `language`
//! among them, where it picks the model, and on one `apps`; a
//! project's or an agent's entry is the screen's alone. A value is
//! written as the screen writes it, keeping the file's comments, and a
//! value the setting cannot take is refused, never clamped.

use anyhow::{Context, Result, anyhow, bail};
use listen::config::{APPS, Key as Hotkey, Language, MAX_VOLUME, VOLUME_STEP};
use listen::tui::app::{Row, Setting as Listened, rows};
use say::config::{self, CHARACTER, MAX_CHARACTER, SPEECH};
use say::mcp::PERSONA;
use say::settings::{self as said, Kind, Os, SETTINGS, Setting, Value};
use say::voices::{self, Voice};
use serde::{Serialize, Serializer};
use std::path::Path;

/// `callbox config get`: `key`'s value, or every setting's without one, as
/// JSON with `json`, from the user's file.
pub fn get(key: Option<&str>, json: bool) -> Result<()> {
    let path = file()?;
    voices::scan(&common::paths::voices_dir());
    crate::print(format_args!(
        "{}",
        read(&path, config::home().as_deref(), key, json)?
    ));
    Ok(())
}

/// `callbox config set`: `key` to `value` in the user's file.
pub fn set(key: &str, value: &str) -> Result<()> {
    let path = file()?;
    voices::scan(&common::paths::voices_dir());
    write(&path, key, value)
}

/// The user's config file.
fn file() -> Result<std::path::PathBuf> {
    config::path().context("no home directory, so no config file")
}

/// What `get --json` says the character is for.
const CHARACTER_HELP: &str = "Restart an agent to hear a change.";

/// What `get --json` says dictation's apps are for.
const APPS_HELP: &str = "only type into these apps";

/// A setting, as `get` and `set` name it.
#[derive(Clone, Copy)]
enum Key {
    /// One of say's, under `[speech]`.
    Say(&'static Setting),
    /// The character agents speak in, also under `[speech]`: text, which
    /// no screen setting is.
    Character,
    /// One of listen's, under `[dictation]`.
    Listen(Row),
    /// The apps dictation types into, also under `[dictation]`, on a Mac
    /// alone: a list, which no screen setting is.
    Apps,
}

impl Key {
    /// Every setting, in the order `get` lists them.
    fn all() -> impl Iterator<Item = Key> {
        SETTINGS
            .into_iter()
            .map(Key::Say)
            .chain([Key::Character])
            .chain(rows().into_iter().map(Key::Listen))
            .chain((Os::HERE == Os::Mac).then_some(Key::Apps))
    }

    /// Its key in its part's table of the file, dotted where it is in a
    /// table of its own there.
    fn key(self) -> &'static str {
        match self {
            Key::Say(setting) => setting.key,
            Key::Character => CHARACTER,
            Key::Listen(row) => match row {
                Row::Key => "key",
                Row::Language => "language",
                Row::Sounds => "sounds",
                Row::BackgroundVolume => "background.volume",
                Row::History => "history",
                Row::BuiltinVocabulary => "builtin_vocabulary",
                Row::Vocabulary => "learn_vocabulary",
            },
            Key::Apps => APPS,
        }
    }

    /// As `get` and `set` take it: its part's table, then its key there,
    /// such as `speech.voice` and `dictation.background.volume`.
    fn name(self) -> String {
        format!("{}.{}", self.table(), self.key())
    }

    /// Its part's table: `speech` or `dictation`.
    fn table(self) -> &'static str {
        match self {
            Key::Say(_) | Key::Character => SPEECH,
            Key::Listen(_) | Key::Apps => listen::config::TABLE,
        }
    }

    /// The setting `name` names, or which there are.
    fn find(name: &str) -> Result<Key> {
        Key::all().find(|key| key.name() == name).with_context(|| {
            format!(
                "no setting {name:?}; the settings are {}",
                names().join(", ")
            )
        })
    }
}

/// Every setting's name, in the order `get` lists them.
fn names() -> Vec<String> {
    Key::all().map(Key::name).collect()
}

/// What each part reads from the file.
struct Current {
    say: say::config::Settings,
    character: Option<String>,
    listen: listen::config::Config,
}

impl Current {
    /// The settings in the file at `path` as each part reads them: the
    /// defaults where it sets none, or one they cannot use; `~` in a
    /// project's entry stands for `home`. A file that is not TOML is
    /// refused, as the screen refuses it, rather than read as the
    /// defaults.
    fn read(path: &Path, home: Option<&Path>) -> Result<Current> {
        let text = match config::read_text(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        if let Err(e) = text.parse::<toml_edit::DocumentMut>() {
            bail!(
                "config {}: {}; fix it by hand",
                path.display(),
                config::invalid(&text, e.span(), e.message())
            );
        }
        let (said, _) = say::config::Config::parse(&text, home);
        Ok(Current {
            say: said.settings(),
            character: said.character,
            listen: listen::config::Config::parse(&text).0,
        })
    }

    /// `key`'s value.
    fn value(&self, key: Key) -> serde_json::Value {
        let listen = &self.listen;
        match key {
            Key::Say(setting) => match setting.of(&self.say) {
                Value::Voice(voice) => voice.id.into(),
                Value::Number(n) => n.into(),
                hours @ Value::Hours(_) => hours.to_string().into(),
            },
            Key::Character => self.character.as_deref().unwrap_or(PERSONA).into(),
            Key::Listen(row) => match row {
                Row::Key => listen.key.name().into(),
                Row::Language => listen.language.name().into(),
                Row::Sounds => listen.sounds.into(),
                Row::BackgroundVolume => listen.background.volume.into(),
                Row::History => listen.history.into(),
                Row::BuiltinVocabulary => listen.builtin_vocabulary.into(),
                Row::Vocabulary => listen.learn_vocabulary.into(),
            },
            Key::Apps => listen.apps.clone().into(),
        }
    }

    /// `key` as `get --json` shows it.
    fn shown(&self, key: Key) -> Shown {
        let value = self.value(key);
        match key {
            Key::Say(setting) => {
                let (choices, range) = match setting.kind {
                    Kind::Voice => {
                        let all = voices::in_order().map(Choice::of).collect();
                        (Some(Choices::Voices(all)), None)
                    }
                    Kind::Number { min, max, step } => {
                        (None, Some(Range::Fraction { min, max, step }))
                    }
                    Kind::Hours => (None, None),
                };
                Shown {
                    value,
                    help: setting.help(Os::HERE),
                    choices,
                    range,
                    text: None,
                }
            }
            Key::Character => Shown {
                value,
                help: CHARACTER_HELP,
                choices: None,
                range: None,
                text: Some(Text {
                    default: PERSONA,
                    max: MAX_CHARACTER,
                }),
            },
            Key::Listen(row) => {
                let choices = match row {
                    Row::Key => Some(Choices::Named(
                        Hotkey::ALL
                            .map(|k| Named {
                                id: k.name(),
                                label: k.label(),
                            })
                            .into(),
                    )),
                    Row::Language => Some(Choices::Named(
                        Language::ALL
                            .map(|l| Named {
                                id: l.name(),
                                label: l.label(),
                            })
                            .into(),
                    )),
                    Row::Sounds
                    | Row::BackgroundVolume
                    | Row::History
                    | Row::BuiltinVocabulary
                    | Row::Vocabulary => None,
                };
                let range = (row == Row::BackgroundVolume).then_some(Range::Percent {
                    min: 0,
                    max: MAX_VOLUME,
                    step: VOLUME_STEP,
                });
                Shown {
                    value,
                    help: row.help(),
                    choices,
                    range,
                    text: None,
                }
            }
            Key::Apps => Shown {
                value,
                help: APPS_HELP,
                choices: None,
                range: None,
                text: None,
            },
        }
    }
}

/// One setting as `get --json` shows it: its value, a line on what it
/// does, and what it can be.
#[derive(Serialize)]
struct Shown {
    value: serde_json::Value,
    help: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    choices: Option<Choices>,
    #[serde(flatten)]
    range: Option<Range>,
    #[serde(flatten)]
    text: Option<Text>,
}

/// What a setting can be, where it is one of a list.
#[derive(Serialize)]
#[serde(untagged)]
enum Choices {
    Voices(Vec<Choice>),
    Named(Vec<Named>),
}

/// A voice, as the screen lists it: the user's own have no language or
/// gender.
#[derive(Serialize)]
struct Choice {
    id: &'static str,
    name: &'static str,
    language: Option<&'static str>,
    gender: Option<&'static str>,
}

impl Choice {
    fn of(voice: &'static Voice) -> Choice {
        Choice {
            id: voice.id,
            name: voice.name,
            language: voice.language.map(|l| l.name()),
            gender: voice.gender.map(|g| g.word()),
        }
    }
}

/// A choice as the file writes it and as the screen labels it.
#[derive(Serialize)]
struct Named {
    id: &'static str,
    label: &'static str,
}

/// A number's bounds, and the step the screen or the menu bar's slider
/// moves it by: say's volume a fraction, listen's a whole percentage.
#[derive(Serialize)]
#[serde(untagged)]
enum Range {
    Fraction { min: f64, max: f64, step: f64 },
    Percent { min: u32, max: u32, step: u32 },
}

/// What text can be: what stands when there is none, and the most
/// characters it may have.
#[derive(Serialize)]
struct Text {
    default: &'static str,
    max: usize,
}

/// Pairs as a JSON object, in their order.
struct Object(Vec<(&'static str, Entry)>);

impl Serialize for Object {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(key, entry)| (key, entry)))
    }
}

/// What a key in a part's object holds: a setting, or a table of them,
/// as the file nests `dictation.background.volume`.
#[derive(Serialize)]
#[serde(untagged)]
enum Entry {
    Setting(Shown),
    Table(Object),
}

impl Object {
    /// `shown` under `key`, a dotted one in a table of its own.
    fn insert(&mut self, key: &'static str, shown: Shown) {
        let Some((table, rest)) = key.split_once('.') else {
            self.0.push((key, Entry::Setting(shown)));
            return;
        };
        let at = self.0.iter().position(|(name, _)| *name == table);
        let at = at.unwrap_or_else(|| {
            self.0.push((table, Entry::Table(Object(Vec::new()))));
            self.0.len() - 1
        });
        if let Entry::Table(inner) = &mut self.0[at].1 {
            inner.insert(rest, shown);
        }
    }
}

/// Every setting as `get --json` shows them.
#[derive(Serialize)]
struct All {
    /// The file, from `~`.
    file: String,
    speech: Object,
    dictation: Object,
}

/// `value` bare, as `get KEY` prints it: a string unquoted, nothing for
/// none.
fn bare(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// `value` as TOML writes it, a string quoted; `None` for none.
fn toml(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) => Some(toml_edit::Value::from(s.as_str()).to_string()),
        serde_json::Value::Null => None,
        other => Some(other.to_string()),
    }
}

/// What `callbox config get` prints for `key`, or for every setting
/// without one, from the file at `path`, `~` standing for `home`; as
/// JSON with `json`.
pub fn read(path: &Path, home: Option<&Path>, key: Option<&str>, json: bool) -> Result<String> {
    let key = key.map(Key::find).transpose()?;
    let current = Current::read(path, home)?;
    let printed = match (key, json) {
        (Some(key), false) => bare(&current.value(key)),
        (Some(key), true) => serde_json::to_string_pretty(&current.shown(key))?,
        (None, false) => {
            let lines: Vec<_> = Key::all()
                .filter_map(|key| Some(format!("{} = {}", key.name(), toml(&current.value(key))?)))
                .collect();
            lines.join("\n")
        }
        (None, true) => {
            let part = |table: &str| {
                let mut object = Object(Vec::new());
                for key in Key::all().filter(|key| key.table() == table) {
                    object.insert(key.key(), current.shown(key));
                }
                object
            };
            serde_json::to_string_pretty(&All {
                file: config::tilde(path, home),
                speech: part(SPEECH),
                dictation: part(listen::config::TABLE),
            })?
        }
    };
    Ok(format!("{printed}\n"))
}

/// Sets `key` to `value` in the file at `path`, once `value` is one the
/// setting can take; else why not, and the file is left alone.
pub fn write(path: &Path, key: &str, value: &str) -> Result<()> {
    match Key::find(key)? {
        Key::Say(setting) => said::save(path, setting.key, said_value(setting, value)?),
        Key::Character => {
            let character = config::character(value).map_err(|e| anyhow!("{SPEECH}.{e}"))?;
            said::save_character(path, character.as_deref())
        }
        Key::Listen(row) => listen::tui::save(path, &listened(row, value)?),
        Key::Apps => listen::tui::save(path, &Listened::Apps(apps(value)?)),
    }
}

/// `value` as the apps dictation types into, each trimmed: a JSON array,
/// as `get` prints them, or names with commas between; none when empty.
fn apps(value: &str) -> Result<Vec<String>> {
    let apps = match value.trim() {
        "" => Some(Vec::new()),
        json if json.starts_with('[') => serde_json::from_str(json).ok(),
        names => Some(names.split(',').map(String::from).collect()),
    };
    apps.map(|apps: Vec<String>| apps.iter().map(|app| app.trim().to_string()).collect())
        .filter(|apps: &Vec<String>| apps.iter().all(|app| !app.is_empty()))
        .with_context(|| {
            format!(
                "{}: {value:?} is not a list of apps; try \"Herdr, Zed\"",
                Key::Apps.name()
            )
        })
}

/// `value` as say's `setting` takes it, or why it cannot, the setting
/// named as `set` takes it: say words it by its key alone.
fn said_value(setting: &Setting, value: &str) -> Result<Value> {
    let parsed = match setting.kind {
        Kind::Voice => said::voice(value).map(Value::Voice),
        Kind::Number { .. } => match value.trim().parse() {
            Ok(n) => setting.number(n).map(Value::Number),
            Err(_) => Err(format!("{}: {value:?} is not a number", setting.key)),
        },
        Kind::Hours => say::mute::hours(value)
            .map(Value::Hours)
            .map_err(|e| format!("{}: {e}", setting.key)),
    };
    parsed.map_err(|e| anyhow!("{SPEECH}.{e}"))
}

/// `value` as listen's `row` takes it, or why it cannot.
fn listened(row: Row, value: &str) -> Result<Listened> {
    let name = Key::Listen(row).name();
    let one_of = |what: &str, names: &[&str]| {
        anyhow!(
            "{name}: {value:?} is not a {what}; the {what}s are {}",
            names.join(", ")
        )
    };
    let truth = || match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(anyhow!("{name}: {value:?} is not true or false")),
    };
    Ok(match row {
        Row::Key => Listened::Key(
            Hotkey::ALL
                .into_iter()
                .find(|key| key.name() == value)
                .ok_or_else(|| one_of("key", &Hotkey::ALL.map(Hotkey::name)))?,
        ),
        Row::Language => Listened::Language(
            Language::ALL
                .into_iter()
                .find(|language| language.name() == value)
                .ok_or_else(|| one_of("language", &Language::ALL.map(Language::name)))?,
        ),
        Row::Sounds => Listened::Sounds(truth()?),
        Row::BackgroundVolume => Listened::BackgroundVolume(
            value
                .trim()
                .parse()
                .ok()
                .filter(|percent| *percent <= MAX_VOLUME)
                .ok_or_else(|| {
                    anyhow!("{name}: {value:?} is not a whole number from 0 to {MAX_VOLUME}")
                })?,
        ),
        Row::History => Listened::History(truth()?),
        Row::BuiltinVocabulary => Listened::BuiltinVocabulary(truth()?),
        Row::Vocabulary => Listened::Vocabulary(truth()?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use say::mcp::PERSONA;
    use say::settings::{QUIET_HOURS, VOICE, VOLUME};
    use serde_json::json;
    use std::path::PathBuf;

    /// A config file holding `text`, in a directory of its own.
    fn file(text: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, text).unwrap();
        (dir, path)
    }

    /// What `get` prints from the file at `path`.
    fn get(path: &Path, key: Option<&str>, json: bool) -> String {
        read(path, None, key, json).unwrap()
    }

    /// One setting's JSON from the file at `path`.
    fn get_json(path: &Path, key: &str) -> serde_json::Value {
        serde_json::from_str(&get(path, Some(key), true)).unwrap()
    }

    fn text(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    /// Whether `needles` appear in `haystack` in that order.
    fn in_order(haystack: &str, needles: &[&str]) -> bool {
        let mut rest = haystack;
        needles.iter().all(|needle| match rest.find(needle) {
            Some(at) => {
                rest = &rest[at + needle.len()..];
                true
            }
            None => false,
        })
    }

    /// Whether this system picks a language, and so has
    /// `dictation.language`: all but a Mac.
    fn languages() -> bool {
        Language::offered(common::Os::HERE)
    }

    /// Whether this system learns a project's vocabulary from its docs
    /// and scores terms against the audio, and so has
    /// `dictation.learn_vocabulary` and `dictation.builtin_vocabulary`: a
    /// Mac alone.
    fn learns() -> bool {
        listen::tui::app::rows().contains(&Row::Vocabulary)
    }

    /// Whether this system keeps dictation to the apps named, and so has
    /// `dictation.apps`: a Mac alone.
    const LISTED: bool = cfg!(target_os = "macos");

    /// dictation's settings this system has, as `get` names them, in order.
    fn listen_names() -> Vec<&'static str> {
        let mut names = vec!["dictation.key"];
        if languages() {
            names.push("dictation.language");
        }
        names.extend([
            "dictation.sounds",
            "dictation.background.volume",
            "dictation.history",
        ]);
        if learns() {
            names.push("dictation.builtin_vocabulary");
            names.push("dictation.learn_vocabulary");
        }
        if LISTED {
            names.push("dictation.apps");
        }
        names
    }

    #[test]
    fn the_settings_are_speech_s_four_then_dictation_s() {
        let mut want = vec![
            "speech.voice",
            "speech.volume",
            "speech.quiet_hours",
            "speech.character",
        ];
        want.extend(listen_names());
        assert_eq!(names(), want);
        let language = usize::from(languages());
        let learning = usize::from(learns());
        assert_eq!(
            names().len(),
            8 + language + 2 * learning + usize::from(LISTED),
            "language off a Mac alone, the vocabularies and dictation's apps on one"
        );
        assert_eq!(language + learning, 1);
    }

    #[test]
    fn an_unknown_setting_names_the_settings() {
        let (_dir, path) = file("");
        let why = format!(
            "no setting \"colour\"; the settings are speech.voice, speech.volume, speech.quiet_hours, speech.character, {}",
            listen_names().join(", ")
        );
        for json in [false, true] {
            let e = read(&path, None, Some("colour"), json).unwrap_err();
            assert_eq!(e.to_string(), why);
        }
        let e = write(&path, "colour", "red").unwrap_err();
        assert_eq!(e.to_string(), why);
        assert_eq!(text(&path), "");
    }

    #[test]
    fn get_prints_a_setting_bare() {
        let (_dir, path) = file(
            "[speech]\nvoice = \"vera\"\ncharacter = \"Calm.\"\n\n[dictation]\nkey = \"right-shift\"\nbackground.volume = 0\n",
        );
        for (key, want) in [
            ("speech.voice", "vera\n"),
            ("speech.volume", "0.8\n"),
            ("speech.quiet_hours", "off\n"),
            ("speech.character", "Calm.\n"),
            ("dictation.key", "right-shift\n"),
            ("dictation.sounds", "true\n"),
            ("dictation.background.volume", "0\n"),
            ("dictation.history", "true\n"),
        ] {
            assert_eq!(get(&path, Some(key), false), want, "{key}");
        }
        if languages() {
            assert_eq!(get(&path, Some("dictation.language"), false), "english\n");
        }
        if learns() {
            assert_eq!(
                get(&path, Some("dictation.builtin_vocabulary"), false),
                "true\n"
            );
            assert_eq!(
                get(&path, Some("dictation.learn_vocabulary"), false),
                "false\n"
            );
        }
        if LISTED {
            assert_eq!(get(&path, Some("dictation.apps"), false), "[]\n");
        }
    }

    /// A Mac's one model hears every language: the file's is read, as it
    /// may have been written elsewhere, but is no setting to get or set.
    #[test]
    #[cfg(target_os = "macos")]
    fn the_language_is_no_setting_on_a_mac() {
        let before = "[dictation]\nlanguage = \"any\"\n";
        let (_dir, path) = file(before);
        let why = format!(
            "no setting \"dictation.language\"; the settings are {}",
            names().join(", ")
        );
        let e = read(&path, None, Some("dictation.language"), false).unwrap_err();
        assert_eq!(e.to_string(), why);
        let e = write(&path, "dictation.language", "english").unwrap_err();
        assert_eq!(e.to_string(), why);
        assert_eq!(text(&path), before);
        assert!(!get(&path, None, false).contains("language"));
        write(&path, "dictation.sounds", "false").unwrap();
        assert_eq!(text(&path), format!("{before}sounds = false\n"), "kept");
    }

    #[test]
    fn with_no_file_get_lists_the_defaults_as_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let language = if languages() {
            "dictation.language = \"english\"\n"
        } else {
            ""
        };
        let learning = if learns() {
            "dictation.builtin_vocabulary = true\ndictation.learn_vocabulary = false\n"
        } else {
            ""
        };
        let live = if LISTED { "dictation.apps = []\n" } else { "" };
        assert_eq!(
            get(&path, None, false),
            format!(
                "speech.voice = \"charles\"\nspeech.volume = 0.8\nspeech.quiet_hours = \"off\"\nspeech.character = \"{PERSONA}\"\ndictation.key = \"right-command\"\n{language}dictation.sounds = true\ndictation.background.volume = 50\ndictation.history = true\n{learning}{live}"
            )
        );
        assert!(!path.exists(), "reading writes nothing");
    }

    #[test]
    fn the_list_is_toml_that_reads_back() {
        let (_dir, path) = file("[speech]\nvolume = 1\ncharacter = 'Say \"hi\".'\n");
        let list = get(&path, None, false);
        assert!(list.contains("\nspeech.volume = 1.0\n"), "{list}");
        let table: toml::Table = list.parse().unwrap();
        let speech = table["speech"].as_table().unwrap();
        assert_eq!(speech["character"].as_str(), Some("Say \"hi\"."));
        assert_eq!(speech["voice"].as_str(), Some("charles"));
        let dictation = table["dictation"].as_table().unwrap();
        assert_eq!(dictation["background"]["volume"].as_integer(), Some(50));
        let (read, warnings) = say::config::Config::parse(&list, None);
        assert!(warnings.is_empty(), "as callbox reads it: {warnings:?}");
        assert_eq!(read.volume, 1.0);
        let (read, warnings) = listen::config::Config::parse(&list);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(read, listen::config::Config::default());
    }

    #[test]
    fn json_shows_every_setting_with_its_help_and_what_it_can_be() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join(".config")
            .join("callbox")
            .join("config.toml");
        let printed = read(&path, Some(dir.path()), None, true).unwrap();
        let json: serde_json::Value = serde_json::from_str(&printed).unwrap();
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(
            json["file"],
            format!("~{sep}.config{sep}callbox{sep}config.toml")
        );
        let keys = |part: &str| -> Vec<String> {
            json[part].as_object().unwrap().keys().cloned().collect()
        };
        let mut speech = keys("speech");
        speech.sort();
        assert_eq!(speech, ["character", "quiet_hours", "voice", "volume"]);
        let mut dictation = keys("dictation");
        dictation.sort();
        let mut want = vec!["background", "history", "key", "sounds"];
        if languages() {
            want.insert(want.len() - 1, "language");
        }
        if learns() {
            want.insert(1, "builtin_vocabulary");
            want.insert(4, "learn_vocabulary");
        }
        if LISTED {
            want.insert(0, "apps");
        }
        assert_eq!(dictation, want);
        let background: Vec<_> = json["dictation"]["background"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        assert_eq!(background, ["volume"], "a table of its own");
        assert_eq!(
            json.as_object().unwrap().len(),
            3,
            "file, speech, dictation"
        );
        assert!(
            in_order(
                &printed,
                &[
                    "\"file\"",
                    "\"speech\"",
                    "\"voice\"",
                    "\"volume\"",
                    "\"quiet_hours\"",
                    "\"character\"",
                    "\"dictation\"",
                    "\"key\"",
                    if languages() { "\"language\"" } else { "" },
                    "\"sounds\"",
                    "\"background\"",
                    "\"volume\"",
                    "\"history\"",
                    if learns() {
                        "\"builtin_vocabulary\""
                    } else {
                        ""
                    },
                    if learns() { "\"learn_vocabulary\"" } else { "" },
                    if LISTED { "\"apps\"" } else { "" },
                ]
            ),
            "in the file's order: {printed}"
        );

        let voice = &json["speech"]["voice"];
        assert_eq!(voice["value"], "charles");
        assert_eq!(voice["help"], VOICE.help(Os::HERE));
        let voices = voice["choices"].as_array().unwrap();
        assert!(voices.len() >= 21, "{}", voices.len());
        assert_eq!(
            voices[0],
            json!({"id": "alba", "name": "Alba", "language": "English", "gender": "female"})
        );
        let ids: Vec<_> = voices.iter().map(|v| v["id"].as_str().unwrap()).collect();
        let listed: Vec<_> = say::voices::in_order().map(|v| v.id).collect();
        assert_eq!(ids, listed, "as the screen lists them");
        assert_eq!(
            json["speech"]["volume"],
            json!({"value": 0.8, "help": VOLUME.help(Os::HERE), "min": 0.1, "max": 1.0, "step": 0.05})
        );
        assert_eq!(
            json["speech"]["quiet_hours"],
            json!({"value": "off", "help": QUIET_HOURS.help(Os::HERE)})
        );
        assert_eq!(
            json["speech"]["character"],
            json!({"value": PERSONA, "help": "Restart an agent to hear a change.", "default": PERSONA, "max": 500})
        );

        let listen = &json["dictation"];
        let key_choices = listen["key"]["choices"].as_array().unwrap();
        assert_eq!(key_choices.len(), 5);
        assert_eq!(
            key_choices[0],
            json!({"id": "right-command", "label": "Right Command"})
        );
        assert_eq!(key_choices[4], json!({"id": "fn", "label": "Fn"}));
        assert_eq!(listen["key"]["value"], "right-command");
        assert_eq!(listen["key"]["help"], "tap or hold to dictate");
        if languages() {
            assert_eq!(
                listen["language"],
                json!({
                    "value": "english",
                    "help": "English, or any of 25 languages",
                    "choices": [
                        {"id": "english", "label": "English"},
                        {"id": "any", "label": "Any language"},
                    ],
                })
            );
        }
        assert_eq!(
            listen["sounds"],
            json!({"value": true, "help": "a sound as dictation starts and stops"})
        );
        assert_eq!(
            listen["background"]["volume"],
            json!({
                "value": 50,
                "help": "how loud the Mac's other sound plays while you dictate, as a percentage of your volume",
                "min": 0,
                "max": 100,
                "step": 5,
            })
        );
        assert_eq!(
            listen["history"],
            json!({"value": true, "help": "keeps the last 10 for callbox history; off forgets them"})
        );
        if learns() {
            assert_eq!(
                listen["builtin_vocabulary"],
                json!({"value": true, "help": "knows names such as Vercel and Netlify"})
            );
            assert_eq!(
                listen["learn_vocabulary"],
                json!({"value": false, "help": "reads AGENTS.md and README.md locally (macOS 26 or higher)"})
            );
        }
        if LISTED {
            assert_eq!(
                listen["apps"],
                json!({"value": [], "help": "only type into these apps"})
            );
        }
    }

    /// Dictation's apps are set as JSON, as `get` prints them and the menu
    /// bar writes them, or with commas between, as typed; none clears them.
    #[test]
    #[cfg(target_os = "macos")]
    fn live_mode_s_apps_are_set_as_json_or_with_commas_between() {
        let (_dir, path) = file(
            "# mine\n[dictation]\nsounds = false\napps = [\"Zed\"] # only these\nhistory = true\n",
        );
        let key = "dictation.apps";
        for (value, want, written) in [
            ("Herdr", json!(["Herdr"]), r#"["Herdr"]"#),
            (
                " Herdr , Visual Studio Code",
                json!(["Herdr", "Visual Studio Code"]),
                r#"["Herdr", "Visual Studio Code"]"#,
            ),
            (
                r#"["Herdr"," Clip, Inc. "]"#,
                json!(["Herdr", "Clip, Inc."]),
                r#"["Herdr", "Clip, Inc."]"#,
            ),
            ("", json!([]), "[]"),
            ("[]", json!([]), "[]"),
        ] {
            write(&path, key, value).unwrap();
            assert_eq!(get_json(&path, key)["value"], want, "{value:?}");
            assert_eq!(
                text(&path),
                format!(
                    "# mine\n[dictation]\nsounds = false\napps = {written} # only these\nhistory = true\n"
                )
            );
        }
        write(&path, key, "Herdr, Zed").unwrap();
        let printed = get(&path, Some(key), false);
        write(&path, key, printed.trim_end()).unwrap();
        assert_eq!(get(&path, Some(key), false), printed, "as get prints them");
        let before = text(&path);
        for value in [
            "Herdr,,Zed",
            "Herdr,",
            r#"["Herdr", 3]"#,
            r#"[" "]"#,
            "[Herdr",
        ] {
            let e = write(&path, key, value).unwrap_err();
            assert_eq!(
                e.to_string(),
                format!("dictation.apps: {value:?} is not a list of apps; try \"Herdr, Zed\"")
            );
            assert_eq!(text(&path), before, "{value}");
        }
    }

    #[test]
    fn json_for_one_setting_is_its_object_alone() {
        let (_dir, path) = file("[dictation]\nsounds = false\n");
        assert_eq!(
            get_json(&path, "dictation.sounds"),
            json!({"value": false, "help": "a sound as dictation starts and stops"})
        );
        assert_eq!(get_json(&path, "dictation.background.volume")["value"], 50);
        assert_eq!(get_json(&path, "speech.volume")["value"], 0.8);
        assert_eq!(get_json(&path, "speech.voice")["value"], "charles");
    }

    #[test]
    fn a_file_that_is_not_toml_is_refused() {
        let (_dir, path) = file("[speech]\nvolume = \n");
        for key in [None, Some("speech.volume")] {
            let e = read(&path, None, key, false).unwrap_err();
            assert!(e.to_string().contains("not valid TOML at line 2"), "{e}");
        }
    }

    #[test]
    fn set_writes_each_setting_where_the_screen_does_keeping_comments() {
        let (_dir, path) = file("# mine\n[speech]\nvoice = \"charles\"  # the voice\n");
        let mut settings = vec![
            ("speech.voice", "vera"),
            ("speech.volume", "0.5"),
            ("speech.quiet_hours", "22:00-07:00"),
            ("speech.character", "Calm, and brief."),
            ("dictation.key", "right-option"),
            ("dictation.sounds", "false"),
            ("dictation.background.volume", "20"),
            ("dictation.history", "false"),
        ];
        if languages() {
            settings.push(("dictation.language", "any"));
        }
        if learns() {
            settings.push(("dictation.builtin_vocabulary", "false"));
            settings.push(("dictation.learn_vocabulary", "true"));
        }
        if LISTED {
            settings.push(("dictation.apps", "[\"Herdr\"]"));
        }
        for (key, value) in settings {
            write(&path, key, value).unwrap();
            assert_eq!(get(&path, Some(key), false), format!("{value}\n"), "{key}");
        }
        let language = if languages() {
            "language = \"any\"\n"
        } else {
            ""
        };
        let learning = if learns() {
            "builtin_vocabulary = false\nlearn_vocabulary = true\n"
        } else {
            ""
        };
        let live = if LISTED { "apps = [\"Herdr\"]\n" } else { "" };
        assert_eq!(
            text(&path),
            format!(
                "# mine\n[speech]\nvoice = \"vera\"  # the voice\nvolume = 0.5\nquiet_hours = \"22:00-07:00\"\ncharacter = \"Calm, and brief.\"\n\n[dictation]\nkey = \"right-option\"\nsounds = false\nbackground.volume = 20\nhistory = false\n{language}{learning}{live}"
            )
        );
    }

    #[test]
    fn quiet_hours_are_set_as_a_window_however_its_times_are_typed_or_off() {
        let (_dir, path) = file("[speech]\nvolume = 0.5\n");
        write(&path, "speech.quiet_hours", "10pm-7:00").unwrap();
        assert_eq!(
            text(&path),
            "[speech]\nvolume = 0.5\nquiet_hours = \"22:00-07:00\"\n"
        );
        assert_eq!(
            get_json(&path, "speech.quiet_hours")["value"],
            "22:00-07:00"
        );
        let e = write(&path, "speech.quiet_hours", "night").unwrap_err();
        assert_eq!(
            e.to_string(),
            "speech.quiet_hours: \"night\" is neither off nor a window of the day; try 22:00-07:00"
        );
        write(&path, "speech.quiet_hours", "off").unwrap();
        assert_eq!(
            text(&path),
            "[speech]\nvolume = 0.5\nquiet_hours = \"off\"\n"
        );
        assert_eq!(get(&path, Some("speech.quiet_hours"), false), "off\n");
    }

    #[test]
    fn a_character_runs_its_spaces_together_and_an_empty_or_the_default_one_removes_it() {
        let (_dir, path) = file("[speech]\nvolume = 0.5\n");
        write(&path, "speech.character", "  Calm,\n  and brief. ").unwrap();
        assert_eq!(
            text(&path),
            "[speech]\nvolume = 0.5\ncharacter = \"Calm, and brief.\"\n"
        );
        for value in ["", PERSONA] {
            write(&path, "speech.character", "Calm.").unwrap();
            write(&path, "speech.character", value).unwrap();
            assert_eq!(text(&path), "[speech]\nvolume = 0.5\n", "{value:?}");
            assert_eq!(
                get(&path, Some("speech.character"), false),
                format!("{PERSONA}\n")
            );
        }
    }

    #[test]
    fn a_character_over_500_characters_is_refused() {
        let (_dir, path) = file("[speech]\nvolume = 0.5\n");
        let e = write(&path, "speech.character", &"a".repeat(501)).unwrap_err();
        assert_eq!(
            e.to_string(),
            "speech.character: 501 characters, over the 500 it can be"
        );
        assert_eq!(text(&path), "[speech]\nvolume = 0.5\n");
        write(&path, "speech.character", &"a".repeat(500)).unwrap();
    }

    #[test]
    fn set_creates_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("callbox").join("config.toml");
        write(&path, "dictation.key", "right-shift").unwrap();
        write(&path, "speech.volume", "0.5").unwrap();
        assert_eq!(get(&path, Some("dictation.key"), false), "right-shift\n");
        assert_eq!(get(&path, Some("speech.volume"), false), "0.5\n");
        assert_eq!(
            text(&path),
            "[dictation]\nkey = \"right-shift\"\n\n[speech]\nvolume = 0.5\n"
        );
    }

    #[test]
    fn set_refuses_what_a_setting_cannot_take_and_leaves_the_file_alone() {
        let before = "[speech]\nvolume = 0.8\n";
        let (_dir, path) = file(before);
        for (key, value, why) in [
            (
                "speech.voice",
                "nobody",
                "speech.voice: \"nobody\" is not a voice (see `callbox config`)",
            ),
            (
                "speech.volume",
                "2",
                "speech.volume: 2.0 is outside 0.1 to 1.0",
            ),
            (
                "speech.volume",
                "0.05",
                "speech.volume: 0.05 is outside 0.1 to 1.0",
            ),
            (
                "speech.volume",
                "loud",
                "speech.volume: \"loud\" is not a number",
            ),
            (
                "dictation.key",
                "space",
                "dictation.key: \"space\" is not a key; the keys are right-command, right-option, right-control, right-shift, fn",
            ),
            (
                "dictation.key",
                "f13",
                "dictation.key: \"f13\" is not a key; the keys are right-command, right-option, right-control, right-shift, fn",
            ),
            (
                "dictation.sounds",
                "yes",
                "dictation.sounds: \"yes\" is not true or false",
            ),
            (
                "dictation.history",
                "on",
                "dictation.history: \"on\" is not true or false",
            ),
            (
                "dictation.background.volume",
                "150",
                "dictation.background.volume: \"150\" is not a whole number from 0 to 100",
            ),
            (
                "dictation.background.volume",
                "-1",
                "dictation.background.volume: \"-1\" is not a whole number from 0 to 100",
            ),
        ] {
            let e = write(&path, key, value).unwrap_err();
            assert_eq!(e.to_string(), why, "{key} {value}");
            assert_eq!(text(&path), before, "{key} {value}");
        }
        if learns() {
            let e = write(&path, "dictation.learn_vocabulary", "on").unwrap_err();
            assert_eq!(
                e.to_string(),
                "dictation.learn_vocabulary: \"on\" is not true or false"
            );
            assert_eq!(text(&path), before);
        }
        if languages() {
            let e = write(&path, "dictation.language", "french").unwrap_err();
            assert_eq!(
                e.to_string(),
                "dictation.language: \"french\" is not a language; the languages are english, any"
            );
            assert_eq!(text(&path), before);
        }
        // The old names are no settings now.
        let all = names().join(", ");
        for old in ["voice", "listen.key", "listen.fix", "dictation.fix"] {
            let e = write(&path, old, "vera").unwrap_err();
            assert_eq!(
                e.to_string(),
                format!("no setting {old:?}; the settings are {all}")
            );
            assert_eq!(text(&path), before, "{old}");
        }
    }
}
