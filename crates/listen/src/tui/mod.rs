//! listen's settings, as `voice config` shows them. They are saved into
//! `config.toml`'s `[listen]` table in place, keeping its comments and
//! every other line.

pub mod app;
pub mod status;
pub mod view;

use crate::config::TABLE;
use anyhow::{Context, Result};
use app::{Key, Setting};
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use std::path::Path;
use toml_edit::{DocumentMut, Item, TableLike, value};

/// Write `setting` into `[listen]` in the file at `path`, creating either
/// if need be and touching nothing else.
pub fn save(path: &Path, setting: &Setting) -> Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    let mut doc: DocumentMut = text
        .parse()
        .with_context(|| format!("{} is not valid TOML", path.display()))?;
    let table = doc
        .entry(TABLE)
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .with_context(|| format!("`{TABLE}` in {} is not a table", path.display()))?;
    match setting {
        Setting::Key(k) => set(table, "key", value(k.name())),
        Setting::Language(l) => set(table, "language", value(l.name())),
        Setting::Sounds(on) => set(table, "sounds", value(*on)),
        Setting::Volume(percent) => set(table, "volume", value(i64::from(*percent))),
        Setting::History(on) => set(table, "history", value(*on)),
        Setting::OnStart(command) if command.is_empty() => {
            table.remove("on_start");
        }
        Setting::OnStart(command) => set(table, "on_start", value(command.as_str())),
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, doc.to_string())
        .with_context(|| format!("cannot write {}", path.display()))
}

/// Replace `name`'s value, keeping the comment after it.
fn set(table: &mut dyn TableLike, name: &str, mut new: Item) {
    let old = table.entry(name).or_insert(Item::None);
    if let (Some(old), Some(new)) = (old.as_value(), new.as_value_mut()) {
        *new.decor_mut() = old.decor().clone();
    }
    *old = new;
}

pub fn mapped(code: KeyCode, modifiers: KeyModifiers) -> Option<Key> {
    Some(match code {
        KeyCode::Char('c') if modifiers.contains(KeyModifiers::CONTROL) => Key::Quit,
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Backspace => Key::Backspace,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Key as Hotkey, Language};

    #[test]
    fn saving_creates_the_file_and_directory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/config.toml");
        save(&path, &Setting::Volume(0)).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[listen]\nvolume = 0\n"
        );
    }

    #[test]
    fn the_language_is_saved_by_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        save(&path, &Setting::Language(Language::Any)).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[listen]\nlanguage = \"any\"\n"
        );
        assert_eq!(Config::load(&path).0.language, Language::Any);
    }

    #[test]
    fn saving_keeps_comments_and_other_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "[listen]\n# my keys\nkey = \"fn\" # hold it\nengine = \"onnx\"\nsounds = true\n",
        )
        .unwrap();
        save(&path, &Setting::Key(Hotkey::F13)).unwrap();
        save(&path, &Setting::OnStart("voice hush".into())).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[listen]\n# my keys\nkey = \"f13\" # hold it\nengine = \"onnx\"\nsounds = true\non_start = \"voice hush\"\n"
        );
    }

    #[test]
    fn an_empty_command_removes_on_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "[listen]\non_start = \"voice hush\"\nsounds = false\n",
        )
        .unwrap();
        save(&path, &Setting::OnStart(String::new())).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[listen]\nsounds = false\n"
        );
    }

    #[test]
    fn invalid_toml_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "key = ").unwrap();
        assert!(save(&path, &Setting::Sounds(false)).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "key = ");
    }

    #[test]
    fn saving_writes_into_listen_s_table_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "voice = \"charles\" # mine\n\n[projects.\"~/x\"]\nvoice = \"eve\"\n",
        )
        .unwrap();
        save(&path, &Setting::Volume(0)).unwrap();
        save(&path, &Setting::OnStart("say hi".into())).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.starts_with("voice = \"charles\" # mine\n\n[projects.\"~/x\"]\nvoice = \"eve\"\n"),
            "{text}"
        );
        let (c, warnings) = Config::parse(&text);
        assert_eq!((c.volume, c.on_start.as_deref()), (0, Some("say hi")));
        assert!(warnings.is_empty());
    }
}
