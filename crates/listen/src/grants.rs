//! What macOS grants listen before it can run: Accessibility, to watch
//! the key and to type, and the Microphone. The daemon checks both
//! without asking whenever listen is to turn on, and asks only when `woofer
//! listen on` tells it to; elsewhere there is nothing to grant.
//!
//! A process keeps the grants it had when it started, so one given since
//! shows only in a fresh process: woofer's own binary, run with `TRUSTED`,
//! which prints both.

#[cfg(target_os = "macos")]
mod macos;

use crate::part;
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, PoisonError};

/// The hidden command woofer checks the grants with in a fresh process:
/// run with it, woofer prints them as JSON.
pub const TRUSTED: &str = "trusted";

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
    /// The grants as a fresh process finds them, never prompting: on
    /// macOS `check` may answer as it did when this process started. An
    /// error when no such process answers.
    fn fresh(&self) -> anyhow::Result<Grants>;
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

    fn fresh(&self) -> anyhow::Result<Grants> {
        Ok(Grants::BOTH)
    }

    fn ask_microphone(&self) {}

    fn ask_accessibility(&self) {}
}

/// How long the fresh process has to answer, which it does in tens of
/// milliseconds.
#[cfg(target_os = "macos")]
const FRESH: std::time::Duration = std::time::Duration::from_secs(2);

/// The grants as this program, started again with `TRUSTED`, finds them:
/// a child of woofer answers for woofer, as macOS counts the app that
/// started it.
#[cfg(target_os = "macos")]
fn fresh() -> anyhow::Result<Grants> {
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command.arg(TRUSTED);
    answered(command, FRESH)
}

/// The grants `command` prints, exiting 0 within `limit`: any other end,
/// no start, or no end in time, when it is killed, is an error.
#[cfg(any(target_os = "macos", all(unix, test)))]
fn answered(
    mut command: std::process::Command,
    limit: std::time::Duration,
) -> anyhow::Result<Grants> {
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait()? {
            anyhow::ensure!(status.success(), "it ended with {status}");
            return Ok(serde_json::from_slice(&child.wait_with_output()?.stdout)?);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("no answer within {} ms", limit.as_millis());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Grants as a test sets them, which remembers what it was asked for:
/// for tests, this crate's and the daemon's. It never prompts.
pub struct Fake {
    grants: Mutex<Grants>,
    /// What a fresh process finds; `None` as when none can be run.
    fresh: Mutex<Option<Grants>>,
    fresh_checks: Mutex<usize>,
    asked: Mutex<Vec<&'static str>>,
}

impl Fake {
    /// `grants`, which a fresh process finds too until `set_fresh`.
    pub fn new(grants: Grants) -> Fake {
        Fake {
            grants: Mutex::new(grants),
            fresh: Mutex::new(Some(grants)),
            fresh_checks: Mutex::default(),
            asked: Mutex::default(),
        }
    }

    /// The grants `check` answers from now on.
    pub fn set(&self, grants: Grants) {
        *self.grants.lock().unwrap_or_else(PoisonError::into_inner) = grants;
    }

    /// What `fresh` answers from now on: `None`, an error.
    pub fn set_fresh(&self, fresh: Option<Grants>) {
        *self.fresh.lock().unwrap_or_else(PoisonError::into_inner) = fresh;
    }

    /// How many times a fresh process was asked.
    pub fn fresh_checks(&self) -> usize {
        *self
            .fresh_checks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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

    fn fresh(&self) -> anyhow::Result<Grants> {
        *self
            .fresh_checks
            .lock()
            .unwrap_or_else(PoisonError::into_inner) += 1;
        let fresh = *self.fresh.lock().unwrap_or_else(PoisonError::into_inner);
        fresh.ok_or_else(|| anyhow::anyhow!("no fresh process"))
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

    /// A fresh process's answer is set apart from this one's, which macOS
    /// keeps as it was when the process started.
    #[test]
    fn a_fake_answers_a_fresh_check_as_set_and_counts_them() {
        let neither = Grants {
            accessibility: false,
            microphone: Microphone::NotAsked,
        };
        let fake = Fake::new(neither);
        assert_eq!(fake.fresh().unwrap(), neither, "as at the start");
        fake.set_fresh(Some(Grants::BOTH));
        assert_eq!(fake.fresh().unwrap(), Grants::BOTH);
        assert_eq!(fake.check(), neither, "this process's own answer");
        fake.set_fresh(None);
        assert!(fake.fresh().is_err(), "none could be run");
        assert_eq!(fake.fresh_checks(), 3);
    }

    /// The answer is the grants the child prints as it exits 0; anything
    /// else, as a child that cannot be run or one that takes too long,
    /// which is killed, is an error.
    #[cfg(unix)]
    #[test]
    fn a_fresh_process_answers_with_the_grants_it_prints_in_time() {
        use std::time::{Duration, Instant};
        let run = |program: &str, args: &[&str], limit: Duration| {
            let mut command = std::process::Command::new(program);
            command.args(args);
            answered(command, limit)
        };
        let limit = Duration::from_secs(10);
        let grants = Grants {
            accessibility: false,
            microphone: Microphone::Granted,
        };
        let json = serde_json::to_string(&grants).unwrap();
        assert_eq!(run("echo", &[&json], limit).unwrap(), grants);
        assert!(run("true", &[], limit).is_err(), "nothing printed");
        let failed = format!("echo '{json}'; exit 2");
        let other = run("sh", &["-c", &failed], limit).unwrap_err();
        assert!(other.to_string().contains("exit status: 2"), "{other}");
        assert!(run("/nonexistent/woofer", &[], limit).is_err());

        let started = Instant::now();
        let slow = run("sleep", &["10"], Duration::from_millis(200)).unwrap_err();
        assert_eq!(slow.to_string(), "no answer within 200 ms");
        assert!(started.elapsed() < Duration::from_secs(5), "killed");
    }
}
