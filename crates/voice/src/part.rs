//! voice's two parts, say and listen: named on the command line where a
//! command takes one or both, and listen alone where it is the part that
//! switches.

use clap::ValueEnum;

/// One of voice's parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "lower")]
pub enum Part {
    /// The MCP server agents speak through.
    Say,
    /// The key that types what you say.
    Listen,
}

impl Part {
    /// Both parts, say first.
    pub const BOTH: [Part; 2] = [Part::Say, Part::Listen];

    /// The part's name, as the command line and the socket use it.
    pub fn name(self) -> &'static str {
        match self {
            Part::Say => "say",
            Part::Listen => "listen",
        }
    }
}

/// What `voice start` and `voice stop` switch beside voice itself: listen,
/// since say is on whenever voice runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "lower")]
pub enum Switch {
    /// The key that types what you say.
    Listen,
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
        assert_eq!(Part::from_str("say", false), Ok(Part::Say));
        assert_eq!(Part::from_str("listen", false), Ok(Part::Listen));
        assert!(Part::from_str("Say", false).is_err());
        assert!(Part::from_str("both", false).is_err());
    }

    #[test]
    fn each_part_has_its_name() {
        assert_eq!(Part::Say.name(), "say");
        assert_eq!(Part::Listen.name(), "listen");
    }

    #[test]
    fn no_part_named_means_both_say_first() {
        assert_eq!(chosen(None), [Part::Say, Part::Listen]);
        assert_eq!(chosen(None), Part::BOTH);
        assert_eq!(chosen(Some(Part::Listen)), [Part::Listen]);
        assert_eq!(chosen(Some(Part::Say)), [Part::Say]);
    }
}
