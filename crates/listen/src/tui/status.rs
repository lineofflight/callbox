//! The read-only half of the screen: what is running and where things are.

use crate::config::{Config, Language};
use crate::{engine, vocabulary::Vocabulary};
use common::paths;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// What the daemon reports of listen: its state, then a line each
    /// under it; `None` when nothing answers.
    pub daemon: Option<Vec<String>>,
    pub config_file: String,
    pub vocabulary_file: String,
    pub terms: usize,
    pub models: Vec<(&'static str, bool)>,
}

/// What `config` hears with, by name, and whether it is whole: the model
/// of its language, which on a Mac hears a dictation again too.
pub fn models(config: &Config) -> Vec<(&'static str, bool)> {
    let (sub, marker) = engine::model(config.language);
    let whole = paths::cache_dir().join(sub).join(marker).exists();
    vec![(name(config.language), whole)]
}

/// The model that hears `language` on this system, as people know it.
fn name(language: Language) -> &'static str {
    if cfg!(target_os = "macos") {
        return "Parakeet Ultra";
    }
    match language {
        Language::English => "Parakeet Unified",
        Language::Any => "Parakeet TDT v3",
    }
}

/// Where listen's files are, and whether the model of the language set is
/// whole. What the daemon reports of listen is the binary's to ask, on
/// its own socket: `daemon` is left `None`.
pub fn gather() -> Status {
    let daemon = None;
    let vocabulary_file = paths::vocabulary_file();
    let vocabulary = Vocabulary::load(&vocabulary_file);
    let mut terms: Vec<&str> = vocabulary.rules().iter().map(|r| r.term.as_str()).collect();
    terms.sort_unstable();
    terms.dedup();
    Status {
        daemon,
        config_file: paths::config_file().display().to_string(),
        vocabulary_file: vocabulary_file.display().to_string(),
        terms: terms.len(),
        models: models(&Config::load(&paths::config_file()).0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a Mac one model hears every language.
    #[test]
    fn the_model_of_each_language_is_named_as_people_know_it() {
        let names = Language::ALL.map(name);
        if cfg!(target_os = "macos") {
            assert_eq!(names, ["Parakeet Ultra"; 2]);
        } else {
            assert_eq!(names, ["Parakeet Unified", "Parakeet TDT v3"]);
        }
    }
}
