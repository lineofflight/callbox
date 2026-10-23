//! What macOS grants listen before it can run: Accessibility, to watch
//! the key and to type, and the Microphone. The daemon checks both
//! without asking whenever listen is to turn on, and asks only when `voice
//! start listen` tells it to; elsewhere there is nothing to grant.

#[cfg(target_os = "macos")]
mod macos;

use crate::part;
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, PoisonError};

/// The Microphone's grant, as AVFoundation reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Microphone {
    Granted,
    /// macOS has not asked yet: the first ask shows its dialog.
    NotAsked,
    /// Refused: only System Settings turns it on now.
    Denied,
    /// Kept from this user, as by a profile: listen cannot run.
    Restricted,
}

/// Both grants, as checked now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grants {
    pub accessibility: bool,
    pub microphone: Microphone,
}

impl Grants {
    /// Both granted, as everywhere but the Mac.
    pub const BOTH: Grants = Grants {
        accessibility: true,
        microphone: Microphone::Granted,
    };

    /// What is not granted, the Microphone first: `None` with both.
    pub fn missing(&self) -> Option<String> {
        self.missing_for(ALL)
    }

    /// Whether what `needs` asks for is granted.
    pub fn enough_for(&self, needs: Needs) -> bool {
        self.missing_for(needs).is_none()
    }

    /// `missing`, of what `needs` asks for alone.
    pub fn missing_for(&self, needs: Needs) -> Option<String> {
        let microphone = needs.microphone && self.microphone != Microphone::Granted;
        let accessibility = needs.accessibility && !self.accessibility;
        let missing = match (microphone, accessibility) {
            (true, true) => "the Microphone and Accessibility",
            (true, false) => "the Microphone",
            (false, true) => "Accessibility",
            (false, false) => return None,
        };
        Some(missing.to_string())
    }
}

/// What a run of listen needs granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Needs {
    pub accessibility: bool,
    pub microphone: bool,
}

impl Needs {
    /// On a Mac, Accessibility unless listen neither watches the key nor
    /// types, and the Microphone unless it hears a file; off it, nothing.
    pub fn of(options: &part::Options) -> Needs {
        let mac = cfg!(target_os = "macos");
        Needs {
            accessibility: mac && !(options.no_keys && options.output.is_some()),
            microphone: mac && options.input.is_none(),
        }
    }
}

/// Both, as `missing` counts them.
const ALL: Needs = Needs {
    accessibility: true,
    microphone: true,
};

/// Checks the grants, and asks for one when told to. Behind a trait, so
/// tests never show a prompt.
pub trait Granter: Send + Sync {
    /// The grants as they are, never prompting.
    fn check(&self) -> Grants;
    /// Shows macOS's Microphone dialog, if it has not been answered.
    fn ask_microphone(&self);
    /// Shows macOS's Accessibility prompt, which leads to System Settings.
    fn ask_accessibility(&self);
}

/// This system's granter: macOS's own on a Mac, else one that grants
/// everything and asks nothing.
pub fn system() -> Box<dyn Granter> {
    #[cfg(target_os = "macos")]
    return Box::new(macos::System);
    #[cfg(not(target_os = "macos"))]
    return Box::new(Granted);
}

/// Nothing to grant, as off the Mac.
#[cfg(not(target_os = "macos"))]
struct Granted;

#[cfg(not(target_os = "macos"))]
impl Granter for Granted {
    fn check(&self) -> Grants {
        Grants::BOTH
    }

    fn ask_microphone(&self) {}

    fn ask_accessibility(&self) {}
}

/// Grants as a test sets them, which remembers what it was asked for:
/// for tests, this crate's and the daemon's. It never prompts.
pub struct Fake {
    grants: Mutex<Grants>,
    asked: Mutex<Vec<&'static str>>,
}

impl Fake {
    pub fn new(grants: Grants) -> Fake {
        Fake {
            grants: Mutex::new(grants),
            asked: Mutex::default(),
        }
    }

    /// The grants `check` answers from now on.
    pub fn set(&self, grants: Grants) {
        *self.grants.lock().unwrap_or_else(PoisonError::into_inner) = grants;
    }

    /// What it was asked for, in order: `microphone`, `accessibility`.
    pub fn asked(&self) -> Vec<&'static str> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn ask(&self, what: &'static str) {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(what);
    }
}

impl Granter for Fake {
    fn check(&self) -> Grants {
        *self.grants.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ask_microphone(&self) {
        self.ask("microphone");
    }

    fn ask_accessibility(&self) {
        self.ask("accessibility");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn missing_names_what_is_not_granted_microphone_first() {
        assert_eq!(Grants::BOTH.missing(), None);
        let without = |accessibility, microphone| Grants {
            accessibility,
            microphone,
        };
        assert_eq!(
            without(true, Microphone::NotAsked).missing().as_deref(),
            Some("the Microphone")
        );
        assert_eq!(
            without(false, Microphone::Granted).missing().as_deref(),
            Some("Accessibility")
        );
        for microphone in [
            Microphone::NotAsked,
            Microphone::Denied,
            Microphone::Restricted,
        ] {
            assert_eq!(
                without(false, microphone).missing().as_deref(),
                Some("the Microphone and Accessibility"),
                "{microphone:?}"
            );
        }

        let neither = without(false, Microphone::Denied);
        let keys = Needs {
            accessibility: true,
            microphone: false,
        };
        assert_eq!(neither.missing_for(keys).as_deref(), Some("Accessibility"));
        assert!(!neither.enough_for(keys));
        let nothing = Needs {
            accessibility: false,
            microphone: false,
        };
        assert_eq!(neither.missing_for(nothing), None);
        assert!(neither.enough_for(nothing));
    }

    #[test]
    fn needs_follow_the_developer_flags() {
        let options = |no_keys, output: bool, input: bool| part::Options {
            input: input.then(|| PathBuf::from("in.wav")),
            output: output.then(|| PathBuf::from("out.txt")),
            no_keys,
        };
        let needs = |accessibility, microphone| Needs {
            accessibility,
            microphone,
        };
        let mac = cfg!(target_os = "macos");
        // The key watched, or words typed into apps: Accessibility.
        assert_eq!(
            Needs::of(&options(false, false, false)),
            needs(mac, mac),
            "a plain run"
        );
        assert_eq!(Needs::of(&options(true, false, false)), needs(mac, mac));
        assert_eq!(Needs::of(&options(false, true, false)), needs(mac, mac));
        assert_eq!(
            Needs::of(&options(true, true, true)),
            needs(false, false),
            "the end-to-end tests' run"
        );
        assert_eq!(Needs::of(&options(false, false, true)), needs(mac, false));
    }

    #[test]
    fn a_fake_remembers_what_it_was_asked() {
        let fake = Fake::new(Grants {
            accessibility: false,
            microphone: Microphone::NotAsked,
        });
        assert!(fake.asked().is_empty());
        fake.ask_microphone();
        fake.ask_accessibility();
        assert_eq!(fake.asked(), ["microphone", "accessibility"]);
        assert_eq!(
            fake.check().missing().as_deref(),
            Some("the Microphone and Accessibility")
        );
        fake.set(Grants::BOTH);
        assert_eq!(fake.check(), Grants::BOTH);
    }
}
