//! A project's own vocabulary: the `vocabulary` of its `[projects."<dir>"]`
//! entry in the config file, a list of lines as `vocabulary.txt` holds
//! them, which what is dictated in `dir`, or under it, is heard with
//! before the user's.
//!
//! ```toml
//! [projects."~/code/website"]
//! vocabulary = ["Gülsu: goolsu, ~girls", "Herdr: herder"]
//! ```
//!
//! It is a list in the one config file, not a file of its own: an entry
//! is all there is to a project, nothing else has a path to resolve or to
//! go missing, and a repository cannot bring words that change what is
//! typed. say reads the same entries, for the voice of the agents working
//! there and how they say these terms, and warns of whatever is wrong
//! with one; here a bad entry is passed over.

use common::project::{canonical, expand, nearest};
use std::path::Path;

/// The table of project entries in the config file, and the key in an
/// entry for its vocabulary: say's `config::PROJECTS` and `VOCABULARY`.
const PROJECTS: &str = "projects";
const VOCABULARY: &str = "vocabulary";

/// A project's vocabulary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The project's directory, as its entry writes it.
    pub dir: String,
    /// Its lines, one each.
    pub lines: String,
}

/// The vocabulary of the entry of `config`, the config file's text, that
/// `folder` falls under: the one whose directory, `~` in it expanded
/// against `home`, is `folder` or its nearest parent, as say matches an
/// agent's. `None` where no entry is, or the nearest lists no lines: an
/// entry above it lends none. Canonicalising blocks on the file system, a
/// call an entry.
pub fn vocabulary(config: &str, home: Option<&Path>, folder: &Path) -> Option<Found> {
    let config: toml::Table = config.parse().ok()?;
    let projects = config.get(PROJECTS)?.as_table()?;
    let entries = projects.iter().filter_map(|(dir, entry)| {
        let path = expand(dir, home).ok()?;
        Some((canonical(&path), (dir, entry)))
    });
    let (dir, entry) = nearest(entries, &canonical(folder))?;
    let lines: Vec<&str> = entry
        .get(VOCABULARY)?
        .as_array()?
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    (!lines.is_empty()).then(|| Found {
        dir: dir.clone(),
        lines: lines.join("\n"),
    })
}

/// As `vocabulary`, of the config file at `path`; `None` when it cannot
/// be read.
pub fn load(path: &Path, home: Option<&Path>, folder: &Path) -> Option<Found> {
    vocabulary(&std::fs::read_to_string(path).ok()?, home, folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// A fresh directory `name` under `root`.
    fn dir(root: &tempfile::TempDir, name: &str) -> PathBuf {
        let dir = root.path().join(name);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// An entry for `dir` holding `body`.
    fn entry(dir: &Path, body: &str) -> String {
        format!("[projects.{:?}]\n{body}\n", dir.to_str().unwrap())
    }

    fn lines(config: &str, folder: &Path) -> Option<String> {
        vocabulary(config, None, folder).map(|found| found.lines)
    }

    #[test]
    fn a_folder_is_heard_with_the_vocabulary_of_the_entry_it_is_under() {
        let root = tempfile::tempdir().unwrap();
        let app = dir(&root, "app");
        let deep = dir(&root, "app/src/deep");
        let other = dir(&root, "other");
        let config = format!(
            "[speech]\nvoice = \"paul\"\n\n{}",
            entry(
                &app,
                "voice = \"eve\"\nvocabulary = [\n  \"Gülsu: goolsu, ~girls\", # a name\n  \"Herdr\",\n]"
            )
        );
        let want = Some("Gülsu: goolsu, ~girls\nHerdr".to_string());
        assert_eq!(lines(&config, &app), want);
        assert_eq!(lines(&config, &deep), want);
        assert_eq!(lines(&config, &other), None);
        assert_eq!(lines(&config, root.path()), None, "above it");
        let found = vocabulary(&config, None, &deep).unwrap();
        assert_eq!(found.dir, app.to_str().unwrap(), "as written");
    }

    /// As say matches an agent's entry: the nearest alone, which an entry
    /// above lends nothing to.
    #[test]
    fn the_nearest_entry_s_vocabulary_is_the_only_one() {
        let root = tempfile::tempdir().unwrap();
        let app = dir(&root, "app");
        let tool = dir(&root, "app/tool");
        let docs = dir(&root, "app/docs");
        let config = [
            entry(&app, "vocabulary = [\"Herdr\"]"),
            entry(&tool, "vocabulary = [\"Kokoro\"]"),
            entry(&docs, "voice = \"eve\""),
        ]
        .concat();
        assert_eq!(
            lines(&config, &dir(&root, "app/tool/src")).unwrap(),
            "Kokoro"
        );
        assert_eq!(lines(&config, &dir(&root, "app/src")).unwrap(), "Herdr");
        assert_eq!(lines(&config, &docs), None, "its own entry lists none");
    }

    #[test]
    fn a_tilde_in_an_entry_is_the_home_directory() {
        let home = tempfile::tempdir().unwrap();
        let app = dir(&home, "code/app");
        let config = "[projects.\"~/code/app\"]\nvocabulary = [\"Herdr\"]\n";
        let found = vocabulary(config, Some(home.path()), &app).unwrap();
        assert_eq!(
            (found.dir.as_str(), found.lines.as_str()),
            ("~/code/app", "Herdr")
        );
        assert_eq!(vocabulary(config, None, &app), None, "no home to expand it");
    }

    /// An entry written through a link, or a folder reached through one,
    /// is the directory itself.
    #[test]
    #[cfg(unix)]
    fn an_entry_and_a_folder_match_by_where_they_really_are() {
        let root = tempfile::tempdir().unwrap();
        let app = dir(&root, "app");
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&app, &link).unwrap();
        let config = entry(&link, "vocabulary = [\"Herdr\"]");
        assert_eq!(lines(&config, &dir(&root, "app/src")).unwrap(), "Herdr");
        let config = entry(&app, "vocabulary = [\"Herdr\"]");
        assert_eq!(lines(&config, &link.join("src")).unwrap(), "Herdr");
    }

    /// say warns of each; here it is passed over, and never a dictation's
    /// trouble.
    #[test]
    fn what_cannot_be_used_is_passed_over() {
        let root = tempfile::tempdir().unwrap();
        let app = dir(&root, "app");
        for body in [
            "vocabulary = \"Herdr\"",
            "vocabulary = 3",
            "vocabulary = []",
            "vocabulary = [3, true]",
            "voice = \"eve\"",
        ] {
            assert_eq!(lines(&entry(&app, body), &app), None, "{body}");
        }
        let mixed = entry(&app, "vocabulary = [\"Herdr\", 3, \"Kokoro\"]");
        assert_eq!(lines(&mixed, &app).unwrap(), "Herdr\nKokoro");
        // A directory that names none, beside one that does.
        let config = format!(
            "[projects.\"code/app\"]\nvocabulary = [\"Zed\"]\n{}",
            entry(&app, "vocabulary = [\"Herdr\"]")
        );
        assert_eq!(lines(&config, &app).unwrap(), "Herdr");
        for config in ["", "projects = 3", "[projects]\napp = 3", "not = toml ="] {
            assert_eq!(lines(config, &app), None, "{config}");
        }
        assert_eq!(load(&root.path().join("none.toml"), None, &app), None);
    }
}
