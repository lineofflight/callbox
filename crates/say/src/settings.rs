//! The settings a user can change, declared once. The config file parser,
//! the file writer, and `voice config` all read `SETTINGS`, so a new setting
//! of an existing kind needs no screen code.

use crate::config::{
    AGENTS, MAX_SPEED, MAX_VOLUME, MIN_SPEED, MIN_VOLUME, Overrides, PROJECTS, Settings,
};
use crate::voices::{self, Voice};
use anyhow::{Context, Result, anyhow};
use std::fmt;
use std::ops::Range;
use std::path::Path;
use toml_edit::{DocumentMut, Item, Table, TableLike};

/// The system voice runs on, which decides the words that name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Mac,
    Linux,
    Windows,
}

impl Os {
    /// The one this build is for.
    pub const HERE: Os = if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "linux") {
        Os::Linux
    } else {
        Os::Mac
    };
}

/// What a setting holds, and so how it is parsed and shown.
#[derive(Debug, Clone, Copy)]
pub enum Kind {
    /// A Kokoro voice id.
    Voice,
    /// A number from `min` to `max`, changed on screen by `step`.
    Number { min: f64, max: f64, step: f64 },
}

/// A setting's value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Voice(&'static Voice),
    Number(f64),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Voice(voice) => f.write_str(voice.id),
            Value::Number(n) => write!(f, "{n:?}"),
        }
    }
}

/// One setting: its key in the file, how the screen shows it, whether a
/// project can change it, and where it lives in `Settings` and `Overrides`.
pub struct Setting {
    pub key: &'static str,
    pub label: &'static str,
    help: fn(Os) -> &'static str,
    pub kind: Kind,
    /// Whether a project entry may set it. If not, it is user-wide.
    pub per_project: bool,
    of: fn(&Settings) -> Value,
    in_file: fn(&Overrides) -> Option<Value>,
    put: fn(&mut Overrides, Value),
}

pub static VOICE: Setting = Setting {
    key: "voice",
    label: "Voice",
    help: |_| "The voice that speaks agents' replies, each in its own accent.",
    kind: Kind::Voice,
    per_project: true,
    of: |s| Value::Voice(s.voice),
    in_file: |file| file.voice.map(Value::Voice),
    put: |file, value| {
        if let Value::Voice(voice) = value {
            file.voice = Some(voice);
        }
    },
};

pub static SPEED: Setting = Setting {
    key: "speed",
    label: "Speed",
    help: |_| "How fast the voice speaks; 1.0 is Kokoro's natural pace.",
    kind: Kind::Number {
        min: MIN_SPEED,
        max: MAX_SPEED,
        step: 0.05,
    },
    per_project: true,
    of: |s| Value::Number(s.speed),
    in_file: |file| file.speed.map(Value::Number),
    put: |file, value| {
        if let Value::Number(n) = value {
            file.speed = Some(n);
        }
    },
};

pub static VOLUME: Setting = Setting {
    key: "volume",
    label: "Volume",
    help: |os| match os {
        Os::Mac => "How loud the voice speaks, under your Mac's own volume.",
        Os::Linux | Os::Windows => "How loud the voice speaks, under your computer's own volume.",
    },
    kind: Kind::Number {
        min: MIN_VOLUME,
        max: MAX_VOLUME,
        step: 0.05,
    },
    per_project: false,
    of: |s| Value::Number(s.volume),
    in_file: |file| file.volume.map(Value::Number),
    put: |file, value| {
        if let Value::Number(n) = value {
            file.volume = Some(n);
        }
    },
};

/// Every setting, in screen order.
pub static SETTINGS: [&Setting; 3] = [&VOICE, &SPEED, &VOLUME];

/// The setting `key` names.
pub fn find(key: &str) -> Option<&'static Setting> {
    SETTINGS.iter().copied().find(|s| s.key == key)
}

impl Setting {
    /// One line, shown under the list or picker, in the words of `os`.
    pub fn help(&self, os: Os) -> &'static str {
        (self.help)(os)
    }

    /// Its value in `settings`.
    pub fn of(&self, settings: &Settings) -> Value {
        (self.of)(settings)
    }

    /// Its value, if `file` sets it.
    pub fn in_file(&self, file: &Overrides) -> Option<Value> {
        (self.in_file)(file)
    }

    /// Sets it to `value` in `file`. A value of another kind is ignored.
    pub fn put(&self, file: &mut Overrides, value: Value) {
        (self.put)(file, value)
    }

    /// `n` if it is in range, or why not. Never clamps.
    pub fn number(&self, n: f64) -> Result<f64, String> {
        let Kind::Number { min, max, .. } = self.kind else {
            return Err(format!("{}: not a number", self.key));
        };
        if n.is_nan() {
            Err(format!("{0}: nan is not a {0}", self.key))
        } else if !(min..=max).contains(&n) {
            Err(format!("{}: {n:?} is outside {min:?} to {max:?}", self.key))
        } else {
            Ok(n)
        }
    }

    /// What a file's `item` sets this to, if anything, and a warning when it
    /// cannot be used as written. `beneath` is what an unusable value falls
    /// back to. A number out of range is clamped into it.
    pub fn parse(&self, item: &toml::Value, beneath: Value) -> (Option<Value>, Option<String>) {
        let key = self.key;
        match self.kind {
            Kind::Voice => match item.as_str() {
                Some(id) => match voice(id) {
                    Ok(voice) => (Some(Value::Voice(voice)), None),
                    Err(e) => (None, Some(format!("{e}; using {beneath}"))),
                },
                None => (
                    None,
                    Some(format!(
                        "{key}: expected a string, found {}; using {beneath}",
                        item.type_str()
                    )),
                ),
            },
            Kind::Number { min, max, .. } => {
                match item
                    .as_float()
                    .or_else(|| item.as_integer().map(|i| i as f64))
                {
                    Some(n) => match self.number(n) {
                        Ok(n) => (Some(Value::Number(n)), None),
                        Err(e) if n.is_nan() => (None, Some(format!("{e}; using {beneath}"))),
                        Err(e) => {
                            let clamped = n.clamp(min, max);
                            (
                                Some(Value::Number(clamped)),
                                Some(format!("{e}; using {clamped:?}")),
                            )
                        }
                    },
                    None => (
                        None,
                        Some(format!(
                            "{key}: expected a number, found {}; using {beneath}",
                            item.type_str()
                        )),
                    ),
                }
            }
        }
    }
}

/// The voice `id` names, or why none does.
pub fn voice(id: &str) -> Result<&'static Voice, String> {
    voices::find(id)
        .ok_or_else(|| format!("voice: {id:?} is not a Kokoro voice (see `voice config`)"))
}

/// `n` to 2 decimal places, as numbers are written.
pub fn rounded(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}

/// Why `text` is not TOML: `not valid TOML at line N (message)`, for an
/// error at `span`.
pub fn invalid(text: &str, span: Option<Range<usize>>, message: &str) -> String {
    let at = span
        .map(|span| format!(" at line {}", text[..span.start].matches('\n').count() + 1))
        .unwrap_or_default();
    format!("not valid TOML{at} ({})", message.trim_end())
}

/// Sets `key` to `value` in `table`, keeping the comments around it and
/// the other keys as they were. Numbers are written to 2 places.
fn set(table: &mut dyn TableLike, key: &str, value: Value) {
    let mut new = match value {
        Value::Voice(voice) => toml_edit::Value::from(voice.id),
        Value::Number(n) => toml_edit::Value::from(rounded(n)),
    };
    let item = table.entry(key).or_insert(Item::None);
    if let Some(old) = item.as_value() {
        *new.decor_mut() = old.decor().clone();
    }
    *item = Item::Value(new);
}

/// Writes `key = value` into the user settings of the TOML file at `path`.
/// See `edit` for how the file is replaced.
pub fn save(path: &Path, key: &str, value: Value) -> Result<()> {
    edit(path, |doc| {
        set(doc.as_table_mut(), key, value);
        Ok(true)
    })
}

/// Writes `key = value` into the entry for the project `dir`, the key as
/// the file writes it (see `config::tilde`), creating the entry when there
/// is none. See `save_entry` for how.
pub fn save_project(path: &Path, dir: &str, key: &str, value: Value) -> Result<()> {
    save_entry(
        path,
        PROJECTS,
        dir,
        &format!("{PROJECTS}.{dir:?}"),
        key,
        value,
    )
}

/// Removes `key` from the entry for the project `dir`. See `unset_entry`.
pub fn unset_project(path: &Path, dir: &str, key: &str) -> Result<()> {
    unset_entry(path, PROJECTS, dir, key)
}

/// Writes `key = value` into the entry for the agent `name`, such as
/// `[agents.codex]`, creating the entry when there is none. See
/// `save_entry` for how.
pub fn save_agent(path: &Path, name: &str, key: &str, value: Value) -> Result<()> {
    save_entry(path, AGENTS, name, &format!("{AGENTS}.{name}"), key, value)
}

/// Removes `key` from the entry for the agent `name`. See `unset_entry`.
pub fn unset_agent(path: &Path, name: &str, key: &str) -> Result<()> {
    unset_entry(path, AGENTS, name, key)
}

/// Writes `key = value` into `table`'s entry `name`, creating either when
/// missing; `label` names the entry in an error. `table` stays implicit,
/// so the file shows only each entry's header. See `edit` for how the
/// file is replaced.
fn save_entry(
    path: &Path,
    table: &str,
    name: &str,
    label: &str,
    key: &str,
    value: Value,
) -> Result<()> {
    edit(path, |doc| {
        let entries = doc.entry(table).or_insert_with(|| {
            let mut entries = Table::new();
            entries.set_implicit(true);
            Item::Table(entries)
        });
        let entries = entries
            .as_table_like_mut()
            .with_context(|| format!("{table} is not a table"))?;
        let entry = entries
            .entry(name)
            .or_insert_with(|| Item::Table(Table::new()))
            .as_table_like_mut()
            .with_context(|| format!("{label} is not a table"))?;
        set(entry, key, value);
        Ok(true)
    })
}

/// Removes `key` from `table`'s entry `name`, and the entry once it sets
/// nothing. A file without that key is left alone. See `edit` for how
/// the file is replaced.
fn unset_entry(path: &Path, table: &str, name: &str, key: &str) -> Result<()> {
    edit(path, |doc| {
        let Some(entries) = doc.get_mut(table).and_then(Item::as_table_like_mut) else {
            return Ok(false);
        };
        let Some(entry) = entries.get_mut(name).and_then(Item::as_table_like_mut) else {
            return Ok(false);
        };
        if entry.remove(key).is_none() {
            return Ok(false);
        }
        if entry.is_empty() {
            entries.remove(name);
        }
        Ok(true)
    })
}

/// Applies `change` to the TOML file at `path`, read fresh so edits made
/// since are kept, and writes it when `change` says it changed something.
/// The new text replaces the file in one rename, so a reader never sees
/// half of it. A symlink is followed and its target replaced, keeping the
/// target's permissions. A missing file and its directory are created.
fn edit(path: &Path, change: impl FnOnce(&mut DocumentMut) -> Result<bool>) -> Result<()> {
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    // As a person writes it: on Windows the real path starts `\\?\`.
    let shown = crate::config::plain(&target).display().to_string();
    let text = match crate::config::read_text(&target) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("cannot read {shown}")),
    };
    let mut doc: DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| {
        let why = crate::config::invalid(&text, e.span(), e.message());
        anyhow!("{shown}: {why}")
    })?;
    if !change(&mut doc).map_err(|e| anyhow!("{shown}: {e}"))? {
        return Ok(());
    }
    let dir = target
        .parent()
        .context("the config file has no directory")?;
    std::fs::create_dir_all(dir)
        .with_context(|| format!("cannot create {}", crate::config::plain(dir).display()))?;
    let name = target.file_name().context("the config file has no name")?;
    let temp = dir.join(format!(
        ".{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let written = std::fs::write(&temp, doc.to_string())
        .with_context(|| format!("cannot write {}", crate::config::plain(&temp).display()))
        .and_then(|()| match std::fs::metadata(&target) {
            Ok(meta) => Ok(std::fs::set_permissions(&temp, meta.permissions())?),
            Err(_) => Ok(()),
        })
        .and_then(|()| {
            std::fs::rename(&temp, &target).with_context(|| format!("cannot replace {shown}"))
        });
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `before` saved with `key = value`, as the file then reads.
    fn saved(before: &str, key: &str, value: Value) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, before).unwrap();
        save(&path, key, value).unwrap();
        std::fs::read_to_string(&path).unwrap()
    }

    fn voice_named(id: &str) -> Value {
        Value::Voice(voices::find(id).unwrap())
    }

    #[test]
    fn every_setting_is_found_by_its_key() {
        for setting in SETTINGS {
            assert!(std::ptr::eq(find(setting.key).unwrap(), setting));
        }
        assert!(find("colour").is_none());
    }

    #[test]
    fn saving_keeps_comments_other_keys_and_their_order() {
        let before = "# voice\n\n# The voice.\nvoice = \"bf_emma\"  # British\n\n# Speed.\nspeed = 1.0\nextra = true\n";
        assert_eq!(
            saved(before, "speed", Value::Number(1.1)),
            "# voice\n\n# The voice.\nvoice = \"bf_emma\"  # British\n\n# Speed.\nspeed = 1.1\nextra = true\n"
        );
        assert_eq!(
            saved(before, "voice", voice_named("bf_isabella")),
            "# voice\n\n# The voice.\nvoice = \"bf_isabella\"  # British\n\n# Speed.\nspeed = 1.0\nextra = true\n"
        );
    }

    #[test]
    fn saving_adds_a_missing_key_at_the_end() {
        assert_eq!(
            saved("voice = \"bf_emma\"\n", "speed", Value::Number(0.9)),
            "voice = \"bf_emma\"\nspeed = 0.9\n"
        );
    }

    #[test]
    fn saving_creates_a_missing_file_and_directory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("voice/config.toml");
        save(&path, "speed", Value::Number(1.2)).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "speed = 1.2\n");
    }

    #[test]
    fn numbers_are_written_to_2_places() {
        assert_eq!(
            saved("", "speed", Value::Number(0.7 + 0.05 * 8.0)),
            "speed = 1.1\n"
        );
        assert_eq!(rounded(1.0999999999999999), 1.1);
    }

    #[test]
    fn saving_refuses_a_file_that_is_not_toml_and_leaves_it_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "speed = \n").unwrap();
        let e = save(&path, "speed", Value::Number(1.0)).unwrap_err();
        assert!(e.to_string().contains("not valid TOML at line 1"), "{e}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "speed = \n");
    }

    #[cfg(unix)]
    #[test]
    fn saving_through_a_symlink_writes_its_target_and_keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("dotfiles/config.toml");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, "speed = 1.0\n").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.path().join("config.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        save(&link, "speed", Value::Number(1.3)).unwrap();

        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "still a link"
        );
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "speed = 1.3\n");
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::read_dir(target.parent().unwrap()).unwrap().count(),
            1,
            "no temp file left behind"
        );
    }

    /// `before` with `key = value` saved in the entry for `dir`, as the
    /// file then reads.
    fn saved_in(before: &str, dir: &str, key: &str, value: Value) -> String {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config.toml");
        std::fs::write(&path, before).unwrap();
        save_project(&path, dir, key, value).unwrap();
        std::fs::read_to_string(&path).unwrap()
    }

    /// `before` with `key` unset in the entry for `dir`, as the file then
    /// reads.
    fn unset_in(before: &str, dir: &str, key: &str) -> String {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config.toml");
        std::fs::write(&path, before).unwrap();
        unset_project(&path, dir, key).unwrap();
        std::fs::read_to_string(&path).unwrap()
    }

    #[test]
    fn saving_in_a_new_project_adds_only_its_entry() {
        // As `config::tilde` writes it on a Mac; on Windows that has `\`.
        let dir = "~/code/website";
        assert_eq!(
            saved_in(
                "voice = \"bf_emma\"\n",
                dir,
                "voice",
                voice_named("am_fenrir")
            ),
            "voice = \"bf_emma\"\n\n[projects.\"~/code/website\"]\nvoice = \"am_fenrir\"\n"
        );
        assert_eq!(
            saved_in("", dir, "speed", Value::Number(1.1)),
            "[projects.\"~/code/website\"]\nspeed = 1.1\n"
        );
        assert_eq!(
            saved_in(
                "[projects.\"/srv/api\"]\nspeed = 0.9\n",
                dir,
                "speed",
                Value::Number(1.1)
            ),
            "[projects.\"/srv/api\"]\nspeed = 0.9\n\n[projects.\"~/code/website\"]\nspeed = 1.1\n",
            "after the entries there"
        );
    }

    #[test]
    fn saving_in_an_existing_project_keeps_its_comments_and_neighbours() {
        let before = "voice = \"bf_emma\"\n\n# Work.\n[projects.\"~/code/website\"]\n# The voice.\nvoice = \"am_fenrir\"  # American\n\n[projects.\"/srv/api\"]\nspeed = 0.9\n";
        assert_eq!(
            saved_in(before, "~/code/website", "voice", voice_named("bm_george")),
            "voice = \"bf_emma\"\n\n# Work.\n[projects.\"~/code/website\"]\n# The voice.\nvoice = \"bm_george\"  # American\n\n[projects.\"/srv/api\"]\nspeed = 0.9\n"
        );
        assert_eq!(
            saved_in(before, "~/code/website", "speed", Value::Number(1.1)),
            "voice = \"bf_emma\"\n\n# Work.\n[projects.\"~/code/website\"]\n# The voice.\nvoice = \"am_fenrir\"  # American\nspeed = 1.1\n\n[projects.\"/srv/api\"]\nspeed = 0.9\n",
            "a new key goes at the end of its entry"
        );
    }

    #[test]
    fn saving_a_user_setting_keeps_it_above_the_projects() {
        assert_eq!(
            saved(
                "voice = \"bf_emma\"\n\n[projects.\"~/code/website\"]\nspeed = 1.1\n",
                "speed",
                Value::Number(0.9)
            ),
            "voice = \"bf_emma\"\nspeed = 0.9\n\n[projects.\"~/code/website\"]\nspeed = 1.1\n"
        );
    }

    #[test]
    fn unsetting_a_project_key_keeps_the_rest_of_its_entry() {
        assert_eq!(
            unset_in(
                "voice = \"bf_emma\"\n\n[projects.\"~/code/website\"]\nvoice = \"am_fenrir\"\nspeed = 1.1\n",
                "~/code/website",
                "speed"
            ),
            "voice = \"bf_emma\"\n\n[projects.\"~/code/website\"]\nvoice = \"am_fenrir\"\n"
        );
    }

    #[test]
    fn unsetting_the_last_key_drops_the_entry() {
        assert_eq!(
            unset_in(
                "voice = \"bf_emma\"\n\n[projects.\"~/code/website\"]\nspeed = 1.1\n\n[projects.\"/srv/api\"]\nspeed = 0.9\n",
                "~/code/website",
                "speed"
            ),
            "voice = \"bf_emma\"\n\n[projects.\"/srv/api\"]\nspeed = 0.9\n"
        );
        assert_eq!(
            unset_in(
                "voice = \"bf_emma\"\n\n[projects.\"~/code/website\"]\nspeed = 1.1\n",
                "~/code/website",
                "speed"
            ),
            "voice = \"bf_emma\"\n"
        );
    }

    #[test]
    fn unsetting_what_is_not_there_leaves_the_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        unset_project(&path, "~/code/website", "speed").unwrap();
        assert!(!path.exists(), "no file is created");

        let before = "[projects.\"~/code/website\"]\nvoice = \"am_fenrir\"\n";
        std::fs::write(&path, before).unwrap();
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        unset_project(&path, "~/code/website", "speed").unwrap();
        unset_project(&path, "~/code/other", "voice").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            modified,
            "not written"
        );
    }

    #[test]
    fn saving_in_a_project_refuses_projects_that_are_not_tables() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        for (before, want) in [
            ("projects = \"~/code\"\n", "projects is not a table"),
            (
                "[projects]\n\"~/code\" = 1\n",
                "projects.\"~/code\" is not a table",
            ),
        ] {
            std::fs::write(&path, before).unwrap();
            let e = save_project(&path, "~/code", "speed", Value::Number(1.0)).unwrap_err();
            assert!(e.to_string().ends_with(want), "{e}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        }
    }

    /// `before` with `key = value` saved in the entry for the agent
    /// `name`, as the file then reads.
    fn saved_for_agent(before: &str, name: &str, key: &str, value: Value) -> String {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config.toml");
        std::fs::write(&path, before).unwrap();
        save_agent(&path, name, key, value).unwrap();
        std::fs::read_to_string(&path).unwrap()
    }

    /// `before` with `key` unset in the entry for the agent `name`, as
    /// the file then reads.
    fn unset_for_agent(before: &str, name: &str, key: &str) -> String {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config.toml");
        std::fs::write(&path, before).unwrap();
        unset_agent(&path, name, key).unwrap();
        std::fs::read_to_string(&path).unwrap()
    }

    #[test]
    fn saving_in_a_new_agent_adds_only_its_entry_with_an_implicit_parent() {
        assert_eq!(
            saved_for_agent(
                "voice = \"bf_emma\"\n",
                "codex",
                "voice",
                voice_named("am_fenrir")
            ),
            "voice = \"bf_emma\"\n\n[agents.codex]\nvoice = \"am_fenrir\"\n"
        );
        assert_eq!(
            saved_for_agent("", "codex", "speed", Value::Number(1.1)),
            "[agents.codex]\nspeed = 1.1\n"
        );
        assert_eq!(
            saved_for_agent(
                "[agents.agy]\nspeed = 0.9\n",
                "codex",
                "speed",
                Value::Number(1.1)
            ),
            "[agents.agy]\nspeed = 0.9\n\n[agents.codex]\nspeed = 1.1\n",
            "after the entry there; only agents.codex shows"
        );
    }

    #[test]
    fn saving_in_an_existing_agent_keeps_its_comments_and_neighbours() {
        let before = "voice = \"bf_emma\"\n\n# Work.\n[agents.codex]\n# The voice.\nvoice = \"am_fenrir\"  # American\n\n[agents.agy]\nspeed = 0.9\n";
        assert_eq!(
            saved_for_agent(before, "codex", "voice", voice_named("bm_george")),
            "voice = \"bf_emma\"\n\n# Work.\n[agents.codex]\n# The voice.\nvoice = \"bm_george\"  # American\n\n[agents.agy]\nspeed = 0.9\n"
        );
        assert_eq!(
            saved_for_agent(before, "codex", "speed", Value::Number(1.1)),
            "voice = \"bf_emma\"\n\n# Work.\n[agents.codex]\n# The voice.\nvoice = \"am_fenrir\"  # American\nspeed = 1.1\n\n[agents.agy]\nspeed = 0.9\n",
            "a new key goes at the end of its entry"
        );
    }

    #[test]
    fn unsetting_an_agent_key_keeps_the_rest_of_its_entry() {
        assert_eq!(
            unset_for_agent(
                "voice = \"bf_emma\"\n\n[agents.codex]\nvoice = \"am_fenrir\"\nspeed = 1.1\n",
                "codex",
                "speed"
            ),
            "voice = \"bf_emma\"\n\n[agents.codex]\nvoice = \"am_fenrir\"\n"
        );
    }

    #[test]
    fn unsetting_an_agent_s_last_key_drops_the_entry() {
        assert_eq!(
            unset_for_agent(
                "voice = \"bf_emma\"\n\n[agents.codex]\nspeed = 1.1\n\n[agents.agy]\nspeed = 0.9\n",
                "codex",
                "speed"
            ),
            "voice = \"bf_emma\"\n\n[agents.agy]\nspeed = 0.9\n"
        );
        assert_eq!(
            unset_for_agent(
                "voice = \"bf_emma\"\n\n[agents.codex]\nspeed = 1.1\n",
                "codex",
                "speed"
            ),
            "voice = \"bf_emma\"\n"
        );
    }

    #[test]
    fn unsetting_an_agent_key_that_is_not_there_leaves_the_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        unset_agent(&path, "codex", "speed").unwrap();
        assert!(!path.exists(), "no file is created");

        let before = "[agents.codex]\nvoice = \"am_fenrir\"\n";
        std::fs::write(&path, before).unwrap();
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        unset_agent(&path, "codex", "speed").unwrap();
        unset_agent(&path, "agy", "voice").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            modified,
            "not written"
        );
    }

    #[test]
    fn saving_in_an_agent_refuses_agents_that_are_not_tables() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        for (before, want) in [
            ("agents = \"codex\"\n", "agents is not a table"),
            ("[agents]\ncodex = 1\n", "agents.codex is not a table"),
        ] {
            std::fs::write(&path, before).unwrap();
            let e = save_agent(&path, "codex", "speed", Value::Number(1.0)).unwrap_err();
            assert!(e.to_string().ends_with(want), "{e}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        }
    }

    #[test]
    fn number_rules_refuse_without_clamping() {
        assert_eq!(SPEED.number(1.2), Ok(1.2));
        assert_eq!(
            SPEED.number(2.0),
            Err("speed: 2.0 is outside 0.7 to 1.5".into())
        );
        assert_eq!(
            SPEED.number(f64::NAN),
            Err("speed: nan is not a speed".into())
        );
    }

    #[test]
    fn values_show_as_the_file_writes_them() {
        assert_eq!(voice_named("bf_emma").to_string(), "bf_emma");
        assert_eq!(Value::Number(1.0).to_string(), "1.0");
        assert_eq!(Value::Number(1.25).to_string(), "1.25");
    }

    #[test]
    fn only_voice_and_speed_can_be_set_per_project() {
        let scoped: Vec<_> = SETTINGS.iter().map(|s| (s.key, s.per_project)).collect();
        assert_eq!(
            scoped,
            [("voice", true), ("speed", true), ("volume", false)]
        );
    }

    #[test]
    fn help_speaks_of_the_system_it_is_read_on() {
        assert_eq!(
            VOLUME.help(Os::Mac),
            "How loud the voice speaks, under your Mac's own volume."
        );
        for os in [Os::Linux, Os::Windows] {
            assert_eq!(
                VOLUME.help(os),
                "How loud the voice speaks, under your computer's own volume."
            );
            for setting in SETTINGS {
                let help = setting.help(os);
                assert!(!help.contains("Mac"), "{os:?}: {help}");
                if !std::ptr::eq(setting, &VOLUME) {
                    assert_eq!(help, setting.help(Os::Mac), "{}", setting.key);
                }
            }
        }
    }
}
