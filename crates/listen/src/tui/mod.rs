//! listen's settings, as `callbox config` shows them. They are saved into
//! `config.toml`'s `[dictation]` table in place, keeping its comments and
//! every other line.

pub mod app;
pub mod status;
pub mod view;

use crate::config::{APPS, BACKGROUND, TABLE};
use anyhow::{Context, Result};
use app::{Key, Setting};
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use std::path::Path;
use toml_edit::{Array, DocumentMut, Item, Table, TableLike, value};

/// Write `setting` into `[dictation]` in the file at `path`, creating either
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
        Setting::BackgroundVolume(percent) => {
            // Dotted under `[dictation]` unless the file gives it a table.
            let background = table
                .entry(BACKGROUND)
                .or_insert_with(|| {
                    let mut background = Table::new();
                    background.set_dotted(true);
                    Item::Table(background)
                })
                .as_table_like_mut()
                .with_context(|| {
                    format!(
                        "`{TABLE}.{BACKGROUND}` in {} is not a table",
                        path.display()
                    )
                })?;
            set(background, "volume", value(i64::from(*percent)))
        }
        Setting::History(on) => set(table, "history", value(*on)),
        Setting::BuiltinVocabulary(on) => set(table, "builtin_vocabulary", value(*on)),
        Setting::Vocabulary(on) => set(table, "learn_vocabulary", value(*on)),
        Setting::Apps(apps) => set(
            table,
            APPS,
            value(apps.iter().map(String::as_str).collect::<Array>()),
        ),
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
        save(&path, &Setting::BackgroundVolume(0)).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[dictation]\nbackground.volume = 0\n"
        );
    }

    /// The background's volume goes where the file has the background,
    /// as dotted keys under `[dictation]` unless it has a table of its
    /// own, keeping what else is there.
    #[test]
    fn the_background_volume_is_saved_in_the_background_s_table() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[dictation]\nkey = \"fn\"\nhistory = false\n").unwrap();
        save(&path, &Setting::BackgroundVolume(20)).unwrap();
        save(&path, &Setting::Sounds(false)).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[dictation]\nkey = \"fn\"\nhistory = false\nbackground.volume = 20\nsounds = false\n"
        );
        save(&path, &Setting::BackgroundVolume(30)).unwrap();
        assert_eq!(Config::load(&path).0.background.volume, 30);

        let own = "[dictation]\nkey = \"fn\"\n\n# Music.\n[dictation.background]\nvolume = 10 # quiet\nlater = 1\n";
        std::fs::write(&path, own).unwrap();
        save(&path, &Setting::BackgroundVolume(0)).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            own.replace("volume = 10", "volume = 0")
        );

        std::fs::write(&path, "[dictation]\nbackground = 5\n").unwrap();
        let e = save(&path, &Setting::BackgroundVolume(0)).unwrap_err();
        assert!(e.to_string().contains("is not a table"), "{e}");
    }

    #[test]
    fn the_language_is_saved_by_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        save(&path, &Setting::Language(Language::Any)).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[dictation]\nlanguage = \"any\"\n"
        );
        assert_eq!(Config::load(&path).0.language, Language::Any);
    }

    #[test]
    fn saving_keeps_comments_and_other_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "[dictation]\n# my keys\nkey = \"fn\" # hold it\nengine = \"onnx\"\nsounds = true\n",
        )
        .unwrap();
        save(&path, &Setting::Key(Hotkey::RightShift)).unwrap();
        save(&path, &Setting::History(false)).unwrap();
        save(&path, &Setting::BuiltinVocabulary(false)).unwrap();
        save(&path, &Setting::Vocabulary(true)).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[dictation]\n# my keys\nkey = \"right-shift\" # hold it\nengine = \"onnx\"\nsounds = true\nhistory = false\nbuiltin_vocabulary = false\nlearn_vocabulary = true\n"
        );
        assert!(!Config::load(&path).0.history);
        assert!(!Config::load(&path).0.builtin_vocabulary);
        assert!(Config::load(&path).0.learn_vocabulary);
    }

    /// Dictation's apps are a list, and none an empty one, in the place
    /// and beside the comment the file has for them.
    #[test]
    fn live_mode_s_apps_are_saved_as_a_list() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let before = "[dictation]\nkey = \"fn\"\napps = [\"Zed\"] # only these\nsounds = true\n";
        std::fs::write(&path, before).unwrap();
        for (apps, written) in [(&["Herdr", "Zed"][..], "[\"Herdr\", \"Zed\"]"), (&[], "[]")] {
            let apps: Vec<String> = apps.iter().map(|app| app.to_string()).collect();
            save(&path, &Setting::Apps(apps.clone())).unwrap();
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                before.replace("[\"Zed\"]", written)
            );
            assert_eq!(Config::load(&path).0.apps, apps);
        }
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
    fn saving_writes_into_dictation_s_table_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "[speech]\nvoice = \"charles\" # mine\n\n[projects.\"~/x\"]\nvoice = \"eve\"\n",
        )
        .unwrap();
        save(&path, &Setting::BackgroundVolume(0)).unwrap();
        save(&path, &Setting::History(false)).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.starts_with(
                "[speech]\nvoice = \"charles\" # mine\n\n[projects.\"~/x\"]\nvoice = \"eve\"\n"
            ),
            "{text}"
        );
        let (c, warnings) = Config::parse(&text);
        assert_eq!((c.background.volume, c.history), (0, false));
        assert!(warnings.is_empty());
    }
}
