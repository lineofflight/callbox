//! Which parts are on: `parts.toml` in the data directory, written when
//! a part is turned on or off and read when the daemon starts, so the
//! choice outlives a restart. Never in `config.toml`, which is the user's.

use crate::part::Part;
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Which parts the daemon turns on as it starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parts {
    #[serde(default)]
    pub say: bool,
    #[serde(default)]
    pub listen: bool,
}

impl Parts {
    /// The choice saved at `path`: both off when there is none, and when
    /// the file cannot be read, which is logged.
    pub fn load(path: &Path) -> Parts {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Parts::default(),
            Err(e) => {
                tracing::warn!("cannot read {}: {e}; both parts are off", path.display());
                return Parts::default();
            }
        };
        toml::from_str(&text).unwrap_or_else(|e| {
            tracing::warn!("{} is not valid: {e}; both parts are off", path.display());
            Parts::default()
        })
    }

    /// Writes the choice to `path`, say first, making its directory: to a
    /// file beside it, then put in its place, so a crash never leaves half
    /// of one.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = format!("say = {}\nlisten = {}\n", self.say, self.listen);
        let written = path.with_extension("toml.part");
        std::fs::write(&written, text)
            .and_then(|()| std::fs::rename(&written, path))
            .with_context(|| format!("writing {}", path.display()))
    }

    pub fn is_on(self, part: Part) -> bool {
        match part {
            Part::Say => self.say,
            Part::Listen => self.listen,
        }
    }

    pub fn set(&mut self, part: Part, on: bool) {
        match part {
            Part::Say => self.say = on,
            Part::Listen => self.listen = on,
        }
    }
}

/// Where the choice is kept.
pub fn file() -> PathBuf {
    common::paths::data_dir().join("parts.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_file_means_both_off() {
        let dir = tempfile::tempdir().unwrap();
        let parts = Parts::load(&dir.path().join("parts.toml"));
        assert_eq!(
            parts,
            Parts {
                say: false,
                listen: false
            }
        );
    }

    #[test]
    fn a_saved_choice_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("share/voice/parts.toml");
        let mut parts = Parts::default();
        parts.set(Part::Say, true);
        assert!(parts.is_on(Part::Say) && !parts.is_on(Part::Listen));
        parts.save(&path).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "say = true\nlisten = false\n"
        );
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["parts.toml"], "written whole, then put in place");
        assert_eq!(
            Parts::load(&path),
            Parts {
                say: true,
                listen: false
            }
        );
    }

    #[test]
    fn a_file_that_is_not_toml_reads_as_both_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("parts.toml");
        std::fs::write(&path, "say = yes please\n").unwrap();
        assert_eq!(Parts::load(&path), Parts::default());
    }
}
