//! `voice config get` and `voice config set`: the settings the screen
//! edits, and the character agents speak in, read and written one at a
//! time, for scripts and the menu bar app. say's three user-wide settings
//! go by their keys in the file, listen's as `listen.<key>`, six on a Mac
//! and five where dictations are not fixed; a
//! project's or an agent's entry is the screen's alone. A value is written as the screen writes it, keeping
//! the file's comments, and a value the setting cannot take is refused,
//! never clamped.

use anyhow::{Context, Result, anyhow, bail};
use listen::config::{Key as Hotkey, Language, MAX_VOLUME, VOLUME_STEP};
use listen::tui::app::{Row, Setting as Listened, rows};
use say::config::{self, CHARACTER, MAX_CHARACTER};
use say::mcp::PERSONA;
use say::settings::{self as said, Kind, Os, SETTINGS, Setting, Value};
use say::voices::{self, Voice};
use serde::{Serialize, Serializer};
use std::path::Path;

/// `voice config get`: `key`'s value, or every setting's without one, as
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

/// `voice config set`: `key` to `value` in the user's file.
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

/// A setting, as `get` and `set` name it.
#[derive(Clone, Copy)]
enum Key {
    /// One of say's, at the top of the file.
    Say(&'static Setting),
    /// The character agents speak in, also at the top: text, which no
    /// screen setting is.
    Character,
    /// One of listen's, under `[listen]`.
    Listen(Row),
}

impl Key {
    /// Every setting, in the order `get` lists them.
    fn all() -> impl Iterator<Item = Key> {
        SETTINGS
            .into_iter()
            .map(Key::Say)
            .chain([Key::Character])
            .chain(rows().into_iter().map(Key::Listen))
    }

    /// Its key in its part's table of the file.
    fn key(self) -> &'static str {
        match self {
            Key::Say(setting) => setting.key,
            Key::Character => CHARACTER,
            Key::Listen(row) => match row {
                Row::Key => "key",
                Row::Language => "language",
                Row::Sounds => "sounds",
                Row::Volume => "volume",
                Row::Fix => "fix",
                Row::History => "history",
            },
        }
    }

    /// As `get` and `set` take it: say's by its key, listen's as
    /// `listen.<key>`.
    fn name(self) -> String {
        match self {
            Key::Say(_) | Key::Character => self.key().to_string(),
            Key::Listen(_) => format!("{}.{}", listen::config::TABLE, self.key()),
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
            },
            Key::Character => self.character.as_deref().unwrap_or(PERSONA).into(),
            Key::Listen(row) => match row {
                Row::Key => listen.key.name().into(),
                Row::Language => listen.language.name().into(),
                Row::Sounds => listen.sounds.into(),
                Row::Volume => listen.volume.into(),
                Row::Fix => listen.fix.into(),
                Row::History => listen.history.into(),
            },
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
                    Row::Sounds | Row::Volume | Row::Fix | Row::History => None,
                };
                let range = (row == Row::Volume).then_some(Range::Percent {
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
struct Object(Vec<(&'static str, Shown)>);

impl Serialize for Object {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(key, shown)| (key, shown)))
    }
}

/// Every setting as `get --json` shows them.
#[derive(Serialize)]
struct All {
    /// The file, from `~`.
    file: String,
    say: Object,
    listen: Object,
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

/// What `voice config get` prints for `key`, or for every setting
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
            let part = |say: bool| {
                let keys =
                    Key::all().filter(|key| matches!(key, Key::Say(_) | Key::Character) == say);
                Object(keys.map(|key| (key.key(), current.shown(key))).collect())
            };
            serde_json::to_string_pretty(&All {
                file: config::tilde(path, home),
                say: part(true),
                listen: part(false),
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
            let character = config::character(value).map_err(|e| anyhow!(e))?;
            said::save_character(path, character.as_deref())
        }
        Key::Listen(row) => listen::tui::save(path, &listened(row, value)?),
    }
}

/// `value` as say's `setting` takes it, or why it cannot.
fn said_value(setting: &Setting, value: &str) -> Result<Value> {
    match setting.kind {
        Kind::Voice => said::voice(value).map(Value::Voice).map_err(|e| anyhow!(e)),
        Kind::Number { .. } => {
            let n: f64 = value
                .trim()
                .parse()
                .map_err(|_| anyhow!("{}: {value:?} is not a number", setting.key))?;
            setting.number(n).map(Value::Number).map_err(|e| anyhow!(e))
        }
    }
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
        Row::Volume => Listened::Volume(
            value
                .trim()
                .parse()
                .ok()
                .filter(|percent| *percent <= MAX_VOLUME)
                .ok_or_else(|| {
                    anyhow!("{name}: {value:?} is not a whole number from 0 to {MAX_VOLUME}")
                })?,
        ),
        Row::Fix => Listened::Fix(truth()?),
        Row::History => Listened::History(truth()?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use say::mcp::PERSONA;
    use say::settings::{VOICE, VOLUME};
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

    /// Whether this system fixes dictations, and so has `listen.fix`.
    fn fixes() -> bool {
        listen::fix::offered(common::Os::HERE)
    }

    /// listen's settings this system has, as `get` names them, in order.
    fn listen_names() -> Vec<&'static str> {
        let mut names = vec![
            "listen.key",
            "listen.language",
            "listen.sounds",
            "listen.volume",
        ];
        if fixes() {
            names.push("listen.fix");
        }
        names.push("listen.history");
        names
    }

    #[test]
    fn the_settings_are_say_s_three_then_listen_s() {
        let mut want = vec!["voice", "volume", "character"];
        want.extend(listen_names());
        assert_eq!(names(), want);
        assert_eq!(names().len(), if fixes() { 9 } else { 8 });
    }

    #[test]
    fn an_unknown_setting_names_the_settings() {
        let (_dir, path) = file("");
        let why = format!(
            "no setting \"colour\"; the settings are voice, volume, character, {}",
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
            "voice = \"emma\"\ncharacter = \"Calm.\"\n\n[listen]\nkey = \"f13\"\nvolume = 0\n",
        );
        for (key, want) in [
            ("voice", "emma\n"),
            ("volume", "0.8\n"),
            ("character", "Calm.\n"),
            ("listen.key", "f13\n"),
            ("listen.language", "english\n"),
            ("listen.sounds", "true\n"),
            ("listen.volume", "0\n"),
            ("listen.history", "true\n"),
        ] {
            assert_eq!(get(&path, Some(key), false), want, "{key}");
        }
        if fixes() {
            assert_eq!(get(&path, Some("listen.fix"), false), "true\n");
        }
    }

    #[test]
    fn with_no_file_get_lists_the_defaults_as_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let fix = if fixes() { "listen.fix = true\n" } else { "" };
        assert_eq!(
            get(&path, None, false),
            format!(
                "voice = \"charles\"\nvolume = 0.8\ncharacter = \"{PERSONA}\"\nlisten.key = \"right-command\"\nlisten.language = \"english\"\nlisten.sounds = true\nlisten.volume = 50\n{fix}listen.history = true\n"
            )
        );
        assert!(!path.exists(), "reading writes nothing");
    }

    #[test]
    fn the_list_is_toml_that_reads_back() {
        let (_dir, path) = file("volume = 1\ncharacter = 'Say \"hi\".'\n");
        let list = get(&path, None, false);
        assert!(list.contains("\nvolume = 1.0\n"), "{list}");
        let table: toml::Table = list.parse().unwrap();
        assert_eq!(table["character"].as_str(), Some("Say \"hi\"."));
        assert_eq!(table["voice"].as_str(), Some("charles"));
    }

    #[test]
    fn json_shows_every_setting_with_its_help_and_what_it_can_be() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".config").join("voice").join("config.toml");
        let printed = read(&path, Some(dir.path()), None, true).unwrap();
        let json: serde_json::Value = serde_json::from_str(&printed).unwrap();
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(
            json["file"],
            format!("~{sep}.config{sep}voice{sep}config.toml")
        );
        let keys = |part: &str| -> Vec<String> {
            json[part].as_object().unwrap().keys().cloned().collect()
        };
        let mut say = keys("say");
        say.sort();
        assert_eq!(say, ["character", "voice", "volume"]);
        let mut listen = keys("listen");
        listen.sort();
        let mut want = vec!["history", "key", "language", "sounds", "volume"];
        if fixes() {
            want.insert(0, "fix");
        }
        assert_eq!(listen, want);
        assert!(
            in_order(
                &printed,
                &[
                    "\"file\"",
                    "\"say\"",
                    "\"voice\"",
                    "\"volume\"",
                    "\"character\"",
                    "\"listen\"",
                    "\"key\"",
                    "\"language\"",
                    "\"sounds\"",
                    "\"volume\"",
                    "\"history\"",
                ]
            ),
            "in the file's order: {printed}"
        );

        let voice = &json["say"]["voice"];
        assert_eq!(voice["value"], "charles");
        assert_eq!(voice["help"], VOICE.help(Os::HERE));
        let voices = voice["choices"].as_array().unwrap();
        assert!(voices.len() >= 29, "{}", voices.len());
        assert_eq!(
            voices[0],
            json!({"id": "alba", "name": "Alba", "language": "English", "gender": "female"})
        );
        let ids: Vec<_> = voices.iter().map(|v| v["id"].as_str().unwrap()).collect();
        let listed: Vec<_> = say::voices::in_order().map(|v| v.id).collect();
        assert_eq!(ids, listed, "as the screen lists them");
        assert_eq!(
            json["say"]["volume"],
            json!({"value": 0.8, "help": VOLUME.help(Os::HERE), "min": 0.1, "max": 1.0, "step": 0.05})
        );
        assert_eq!(
            json["say"]["character"],
            json!({"value": PERSONA, "help": "Restart an agent to hear a change.", "default": PERSONA, "max": 500})
        );

        let listen = &json["listen"];
        let key_choices = listen["key"]["choices"].as_array().unwrap();
        assert_eq!(key_choices.len(), 12);
        assert_eq!(
            key_choices[0],
            json!({"id": "right-command", "label": "Right Command"})
        );
        assert_eq!(key_choices[11], json!({"id": "f19", "label": "F19"}));
        assert_eq!(listen["key"]["value"], "right-command");
        assert_eq!(listen["key"]["help"], "tap or hold to dictate");
        assert_eq!(
            listen["language"],
            json!({
                "value": "english",
                "help": "English, typed as you speak, or any of 25 languages, typed about 2 s behind you",
                "choices": [
                    {"id": "english", "label": "English"},
                    {"id": "any", "label": "Any language"},
                ],
            })
        );
        assert_eq!(
            listen["sounds"],
            json!({"value": true, "help": "a sound as dictation starts and stops"})
        );
        assert_eq!(
            listen["volume"],
            json!({
                "value": 50,
                "help": "the Mac's volume while you dictate, as a percentage of yours",
                "min": 0,
                "max": 100,
                "step": 5,
            })
        );
        assert_eq!(
            listen["history"],
            json!({"value": true, "help": "keeps the last 10 for voice history; off forgets them"})
        );
        if fixes() {
            assert_eq!(
                listen["fix"],
                json!({"value": true, "help": "English only: as a dictation ends, it is heard again whole and the words it misheard retyped"})
            );
        }
    }

    #[test]
    fn json_for_one_setting_is_its_object_alone() {
        let (_dir, path) = file("[listen]\nsounds = false\n");
        assert_eq!(
            get_json(&path, "listen.sounds"),
            json!({"value": false, "help": "a sound as dictation starts and stops"})
        );
        assert_eq!(get_json(&path, "volume")["value"], 0.8);
        assert_eq!(get_json(&path, "voice")["value"], "charles");
    }

    #[test]
    fn a_file_that_is_not_toml_is_refused() {
        let (_dir, path) = file("volume = \n");
        for key in [None, Some("volume")] {
            let e = read(&path, None, key, false).unwrap_err();
            assert!(e.to_string().contains("not valid TOML at line 1"), "{e}");
        }
    }

    #[test]
    fn set_writes_each_setting_where_the_screen_does_keeping_comments() {
        let (_dir, path) = file("# mine\nvoice = \"charles\"  # the voice\n");
        let mut settings = vec![
            ("voice", "emma"),
            ("volume", "0.5"),
            ("character", "Calm, and brief."),
            ("listen.key", "right-option"),
            ("listen.language", "any"),
            ("listen.sounds", "false"),
            ("listen.volume", "20"),
            ("listen.history", "false"),
        ];
        if fixes() {
            settings.push(("listen.fix", "false"));
        }
        for (key, value) in settings {
            write(&path, key, value).unwrap();
            assert_eq!(get(&path, Some(key), false), format!("{value}\n"), "{key}");
        }
        let fix = if fixes() { "fix = false\n" } else { "" };
        assert_eq!(
            text(&path),
            format!(
                "# mine\nvoice = \"emma\"  # the voice\nvolume = 0.5\ncharacter = \"Calm, and brief.\"\n\n[listen]\nkey = \"right-option\"\nlanguage = \"any\"\nsounds = false\nvolume = 20\nhistory = false\n{fix}"
            )
        );
    }

    #[test]
    fn a_character_runs_its_spaces_together_and_an_empty_or_the_default_one_removes_it() {
        let (_dir, path) = file("volume = 0.5\n");
        write(&path, "character", "  Calm,\n  and brief. ").unwrap();
        assert_eq!(
            text(&path),
            "volume = 0.5\ncharacter = \"Calm, and brief.\"\n"
        );
        for value in ["", PERSONA] {
            write(&path, "character", "Calm.").unwrap();
            write(&path, "character", value).unwrap();
            assert_eq!(text(&path), "volume = 0.5\n", "{value:?}");
            assert_eq!(get(&path, Some("character"), false), format!("{PERSONA}\n"));
        }
    }

    #[test]
    fn a_character_over_500_characters_is_refused() {
        let (_dir, path) = file("volume = 0.5\n");
        let e = write(&path, "character", &"a".repeat(501)).unwrap_err();
        assert_eq!(
            e.to_string(),
            "character: 501 characters, over the 500 it can be"
        );
        assert_eq!(text(&path), "volume = 0.5\n");
        write(&path, "character", &"a".repeat(500)).unwrap();
    }

    #[test]
    fn set_creates_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("voice").join("config.toml");
        write(&path, "listen.key", "f13").unwrap();
        write(&path, "volume", "0.5").unwrap();
        assert_eq!(get(&path, Some("listen.key"), false), "f13\n");
        assert_eq!(get(&path, Some("volume"), false), "0.5\n");
    }

    #[test]
    fn set_refuses_what_a_setting_cannot_take_and_leaves_the_file_alone() {
        let before = "volume = 0.8\n";
        let (_dir, path) = file(before);
        for (key, value, why) in [
            (
                "voice",
                "nobody",
                "voice: \"nobody\" is not a voice (see `voice config`)",
            ),
            ("volume", "2", "volume: 2.0 is outside 0.1 to 1.0"),
            ("volume", "0.05", "volume: 0.05 is outside 0.1 to 1.0"),
            ("volume", "loud", "volume: \"loud\" is not a number"),
            (
                "listen.key",
                "space",
                "listen.key: \"space\" is not a key; the keys are right-command, right-option, right-control, right-shift, fn, f13, f14, f15, f16, f17, f18, f19",
            ),
            (
                "listen.language",
                "french",
                "listen.language: \"french\" is not a language; the languages are english, any",
            ),
            (
                "listen.sounds",
                "yes",
                "listen.sounds: \"yes\" is not true or false",
            ),
            (
                "listen.history",
                "on",
                "listen.history: \"on\" is not true or false",
            ),
            (
                "listen.volume",
                "150",
                "listen.volume: \"150\" is not a whole number from 0 to 100",
            ),
            (
                "listen.volume",
                "-1",
                "listen.volume: \"-1\" is not a whole number from 0 to 100",
            ),
        ] {
            let e = write(&path, key, value).unwrap_err();
            assert_eq!(e.to_string(), why, "{key} {value}");
            assert_eq!(text(&path), before, "{key} {value}");
        }
    }
}
