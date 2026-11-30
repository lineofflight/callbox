//! callbox's two parts as users know them, speech and dictation, named on
//! the command line where a command takes one or both. Inside, speech is
//! the `say` crate and dictation the `listen` crate.

use clap::ValueEnum;

/// One of callbox's parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "lower")]
pub enum Part {
    /// The MCP server agents speak through.
    Speech,
    /// The key that types what you say.
    Dictation,
}

impl Part {
    /// Both parts, speech first.
    pub const BOTH: [Part; 2] = [Part::Speech, Part::Dictation];
}

/// The parts a command named: `part`, or both when it named none.
pub fn chosen(part: Option<Part>) -> Vec<Part> {
    match part {
        Some(part) => vec![part],
        None => Part::BOTH.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_named_in_lower_case_on_the_command_line() {
        assert_eq!(Part::from_str("speech", false), Ok(Part::Speech));
        assert_eq!(Part::from_str("dictation", false), Ok(Part::Dictation));
        assert!(Part::from_str("Speech", false).is_err());
        assert!(Part::from_str("both", false).is_err());
        for old in ["say", "listen"] {
            assert!(Part::from_str(old, false).is_err(), "{old}");
        }
    }

    #[test]
    fn no_part_named_means_both_speech_first() {
        assert_eq!(chosen(None), [Part::Speech, Part::Dictation]);
        assert_eq!(chosen(None), Part::BOTH);
        assert_eq!(chosen(Some(Part::Dictation)), [Part::Dictation]);
        assert_eq!(chosen(Some(Part::Speech)), [Part::Speech]);
    }
}
