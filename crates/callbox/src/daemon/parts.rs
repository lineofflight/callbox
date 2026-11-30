//! Whether listen is on: `parts.toml` in the data directory, written
//! when listen is turned on or off and read when the daemon starts, so
//! the choice outlives a restart. say is on whenever callbox runs, so it
//! has no line here. Never in `config.toml`, which is the user's.

use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What the daemon turns on as it starts, beside say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parts {
    #[serde(default)]
    pub listen: bool,
}

impl Parts {
    /// The choice saved at `path`: listen off when there is none, and
    /// when the file cannot be read, which is logged.
    pub fn load(path: &Path) -> Parts {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Parts::default(),
            Err(e) => {
                tracing::warn!("cannot read {}: {e}; dictation is off", path.display());
                return Parts::default();
            }
        };
        toml::from_str(&text).unwrap_or_else(|e| {
            tracing::warn!("{} is not valid: {e}; dictation is off", path.display());
            Parts::default()
        })
    }

    /// Writes the choice to `path`, making its directory: to a file beside
    /// it, then put in its place, so a crash never leaves half of one.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = format!("listen = {}\n", self.listen);
        let written = path.with_extension("toml.part");
        std::fs::write(&written, text)
            .and_then(|()| std::fs::rename(&written, path))
            .with_context(|| format!("writing {}", path.display()))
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
    fn no_file_means_listen_off() {
        let dir = tempfile::tempdir().unwrap();
        let parts = Parts::load(&dir.path().join("parts.toml"));
        assert_eq!(parts, Parts { listen: false });
    }

    #[test]
    fn a_saved_choice_is_one_line_and_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("share/callbox/parts.toml");
        for listen in [true, false] {
            let parts = Parts { listen };
            parts.save(&path).unwrap();
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                format!("listen = {listen}\n")
            );
            assert_eq!(Parts::load(&path), parts);
        }
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["parts.toml"], "written whole, then put in place");
    }

    /// A file from when say was switched too keeps listen's choice.
    #[test]
    fn a_file_that_still_names_say_keeps_listen_s_choice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("parts.toml");
        std::fs::write(&path, "say = false\nlisten = true\n").unwrap();
        assert_eq!(Parts::load(&path), Parts { listen: true });
    }

    #[test]
    fn a_file_that_is_not_toml_reads_as_listen_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("parts.toml");
        std::fs::write(&path, "listen = yes please\n").unwrap();
        assert_eq!(Parts::load(&path), Parts::default());
    }
}
