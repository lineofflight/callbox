//! `callbox dictation on` in a terminal, on a Mac: the checklist that walks
//! you through the grants listen waits for, the Microphone first, then
//! Accessibility, until listen is on. A pure state machine, which
//! `service` drives once a second with the daemon's status, doing each
//! step it yields.

use crate::daemon::protocol::{DaemonStatus, Grant, PartState};
use crate::status::{pronoun, waiting_for};
use listen::grants::{Grants, Microphone};
use std::time::{Duration, Instant};

/// How long the daemon may go unanswering, as while it starts again to
/// watch the key, before the checklist gives up on it: say takes up to
/// 12 s to stop, then up to 7 s to find its port free as it starts.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long listen may be starting, since its state last changed, before
/// the checklist gives up on it: its model is fetched already.
const STARTING: Duration = Duration::from_secs(60);

/// What the checklist does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A line for the terminal.
    Print(String),
    /// Have the daemon show macOS's prompt for a grant.
    Ask(Grant),
    /// Open System Settings at a pane.
    Open(Pane),
    /// listen is on: the line to print, and the checklist is done.
    Ready(String),
    /// listen cannot come on: why.
    Fail(String),
}

/// A pane of System Settings' Privacy & Security.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Accessibility,
    Microphone,
}

impl Pane {
    /// The URL `open` shows the pane at.
    pub fn url(self) -> &'static str {
        match self {
            Pane::Accessibility => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
            Pane::Microphone => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
            }
        }
    }
}

/// Where `callbox dictation on` is in the grants. Each is asked for once.
pub struct Checklist {
    /// The key to hold, as the ready line names it.
    key: String,
    /// When the daemon last answered.
    answered: Instant,
    /// The waiting line has been printed.
    begun: bool,
    /// The grants as last seen, to tell one arriving.
    seen: Option<Grants>,
    /// A grant was missing at some point.
    missed: bool,
    /// listen's state as last seen, and since when.
    state: Option<(PartState, Instant)>,
    microphone_asked: bool,
    microphone_opened: bool,
    accessibility_asked: bool,
}

impl Checklist {
    /// A checklist for listen's `key_label`, the daemon having just
    /// answered at `now`.
    pub fn new(key_label: &str, now: Instant) -> Checklist {
        Checklist {
            key: key_label.to_string(),
            answered: now,
            begun: false,
            seen: None,
            missed: false,
            state: None,
            microphone_asked: false,
            microphone_opened: false,
            accessibility_asked: false,
        }
    }

    /// What to do, given the daemon's `status` at `now`, or `None` when it
    /// does not answer, as while it starts again.
    pub fn next(&mut self, status: Option<&DaemonStatus>, now: Instant) -> Vec<Step> {
        let Some(status) = status else {
            if now.duration_since(self.answered) > PATIENCE {
                return vec![Step::Fail(
                    "callbox stopped answering; see callbox status".into(),
                )];
            }
            return Vec::new();
        };
        self.answered = now;
        let listen = &status.listen;
        if self.state.is_none_or(|(was, _)| was != listen.state) {
            self.state = Some((listen.state, now));
        }
        // However listen left waiting, the grant that let it go is named.
        let mut steps = self.arrived(status.grants);
        steps.extend(match listen.state {
            PartState::On => vec![Step::Ready(format!(
                "dictation ready: hold {} to dictate",
                self.key
            ))],
            PartState::Failed => {
                let why = listen.detail.as_deref().unwrap_or("dictation failed");
                vec![Step::Fail(why.to_string())]
            }
            PartState::Off => vec![Step::Fail("dictation was turned off".into())],
            PartState::Starting => self.starting(now),
            PartState::Waiting => self.waiting(listen.detail.as_deref(), status.grants),
        });
        steps
    }

    /// What Ctrl+C leaves on the terminal: that listen stays on, once it
    /// has waited for a grant; else nothing, to end the line ^C is on.
    pub fn interrupted(&self) -> &'static str {
        if self.missed {
            "dictation stays on; the next `callbox dictation on`, or the next login, picks it up once the grants are there"
        } else {
            ""
        }
    }

    /// A line for each grant that has arrived since the last look.
    fn arrived(&mut self, grants: Option<Grants>) -> Vec<Step> {
        let Some(grants) = grants else {
            return Vec::new();
        };
        self.missed |= grants.missing().is_some();
        let Some(seen) = self.seen.replace(grants) else {
            return Vec::new();
        };
        let mut steps = Vec::new();
        if seen.microphone != Microphone::Granted && grants.microphone == Microphone::Granted {
            steps.push(print("  Microphone     granted"));
        }
        if !seen.accessibility && grants.accessibility {
            steps.push(print("  Accessibility  granted"));
        }
        steps
    }

    /// listen starting: given up on once it has been for a minute.
    fn starting(&self, now: Instant) -> Vec<Step> {
        match self.state {
            Some((_, since)) if now.duration_since(since) > STARTING => vec![Step::Fail(
                "dictation is still starting; see callbox status".into(),
            )],
            _ => Vec::new(),
        }
    }

    /// listen waiting: the line saying so, the first time; then the first
    /// grant still missing, Microphone first, unless it was taken already.
    fn waiting(&mut self, detail: Option<&str>, grants: Option<Grants>) -> Vec<Step> {
        let mut steps = Vec::new();
        if !self.begun {
            self.begun = true;
            steps.push(print(&format!(
                "dictation: {}",
                detail.unwrap_or("waiting")
            )));
        }
        let Some(grants) = grants else {
            return steps;
        };
        if grants.microphone != Microphone::Granted {
            steps.extend(self.microphone(grants.microphone));
        } else if !grants.accessibility && !self.accessibility_asked {
            self.accessibility_asked = true;
            steps.extend([
                print("  Accessibility  opening System Settings: switch Callbox on"),
                Step::Ask(Grant::Accessibility),
                Step::Open(Pane::Accessibility),
            ]);
        }
        steps
    }

    /// The Microphone's step, as macOS has it, unless it was taken.
    fn microphone(&mut self, state: Microphone) -> Vec<Step> {
        match state {
            Microphone::NotAsked if !self.microphone_asked => {
                self.microphone_asked = true;
                vec![
                    print("  Microphone     asking macOS: allow it in the dialog"),
                    Step::Ask(Grant::Microphone),
                ]
            }
            Microphone::Denied if !self.microphone_opened => {
                self.microphone_opened = true;
                vec![
                    print(
                        "  Microphone     denied: switch Callbox on in System Settings > Privacy & Security > Microphone",
                    ),
                    Step::Open(Pane::Microphone),
                ]
            }
            Microphone::Restricted => vec![Step::Fail(
                "the Microphone is restricted on this Mac; dictation cannot run".into(),
            )],
            Microphone::Granted | Microphone::NotAsked | Microphone::Denied => Vec::new(),
        }
    }
}

fn print(line: &str) -> Step {
    Step::Print(line.to_string())
}

/// What `callbox dictation on` says from a script, which no prompt can be
/// shown to, when listen waits for a grant: `None` otherwise.
pub fn scripted(status: Option<&DaemonStatus>) -> Option<String> {
    let missing = waiting_for(&status?.listen)?;
    Some(format!(
        "dictation is waiting for {missing}: run `callbox dictation on` in a terminal to grant {}",
        pronoun(missing)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::protocol::PartStatus;

    /// The daemon answering, listen as given.
    fn daemon(listen: PartStatus, grants: Grants) -> DaemonStatus {
        DaemonStatus {
            version: "0.1.0".into(),
            pid: 4242,
            say: PartStatus {
                state: PartState::On,
                ..PartStatus::default()
            },
            listen,
            grants: Some(grants),
        }
    }

    /// listen waiting for what `grants` lack.
    fn waiting(accessibility: bool, microphone: Microphone) -> DaemonStatus {
        let grants = Grants {
            accessibility,
            microphone,
        };
        let missing = grants.missing().unwrap();
        let listen = PartStatus {
            state: PartState::Waiting,
            detail: Some(format!("waiting for {missing}")),
            ..PartStatus::default()
        };
        daemon(listen, grants)
    }

    fn listen(state: PartState, detail: Option<&str>) -> DaemonStatus {
        let listen = PartStatus {
            state,
            detail: detail.map(str::to_string),
            ..PartStatus::default()
        };
        daemon(listen, Grants::BOTH)
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn the_checklist_takes_the_grants_in_turn_and_ends_ready() {
        let at = Instant::now();
        let mut checklist = Checklist::new("Right Command", at);
        let neither = waiting(false, Microphone::NotAsked);
        assert_eq!(
            checklist.next(Some(&neither), at + secs(1)),
            [
                print("dictation: waiting for the Microphone and Accessibility"),
                print("  Microphone     asking macOS: allow it in the dialog"),
                Step::Ask(Grant::Microphone),
            ]
        );
        assert_eq!(checklist.next(Some(&neither), at + secs(2)), []);
        let microphone = waiting(false, Microphone::Granted);
        assert_eq!(
            checklist.next(Some(&microphone), at + secs(3)),
            [
                print("  Microphone     granted"),
                print("  Accessibility  opening System Settings: switch Callbox on"),
                Step::Ask(Grant::Accessibility),
                Step::Open(Pane::Accessibility),
            ]
        );
        assert_eq!(checklist.next(Some(&microphone), at + secs(4)), []);
        // callbox starting again, to watch the key: Accessibility came.
        assert_eq!(checklist.next(None, at + secs(6)), []);
        let starting = listen(PartState::Starting, Some("loading the recogniser"));
        assert_eq!(
            checklist.next(Some(&starting), at + secs(7)),
            [print("  Accessibility  granted")]
        );
        assert_eq!(checklist.next(Some(&starting), at + secs(8)), []);
        assert_eq!(
            checklist.next(Some(&listen(PartState::On, None)), at + secs(9)),
            [Step::Ready(
                "dictation ready: hold Right Command to dictate".into()
            )]
        );
    }

    /// The last grant's line comes however listen leaves waiting: straight
    /// to on, between two looks at it.
    #[test]
    fn the_last_grant_is_named_when_listen_comes_on_at_once() {
        let at = Instant::now();
        let mut checklist = Checklist::new("Right Command", at);
        checklist.next(Some(&waiting(false, Microphone::Granted)), at + secs(1));
        assert_eq!(
            checklist.next(Some(&listen(PartState::On, None)), at + secs(2)),
            [
                print("  Accessibility  granted"),
                Step::Ready("dictation ready: hold Right Command to dictate".into()),
            ]
        );

        // Both granted from the start: nothing came, so nothing is named.
        let mut checklist = Checklist::new("Right Command", at);
        assert_eq!(
            checklist.next(Some(&listen(PartState::On, None)), at + secs(1)),
            [Step::Ready(
                "dictation ready: hold Right Command to dictate".into()
            )]
        );
    }

    #[test]
    fn listen_starting_for_a_minute_is_given_up_on() {
        let at = Instant::now();
        let mut checklist = Checklist::new("Right Command", at);
        let fetching = listen(PartState::Starting, Some("fetching dictation's model"));
        let loading = listen(PartState::Starting, Some("loading the recogniser"));
        checklist.next(Some(&waiting(false, Microphone::Granted)), at);
        checklist.next(Some(&fetching), at + secs(10));
        assert_eq!(checklist.next(Some(&loading), at + secs(70)), []);
        assert_eq!(
            checklist.next(Some(&loading), at + secs(71)),
            [Step::Fail(
                "dictation is still starting; see callbox status".into()
            )]
        );
    }

    /// Ctrl+C leaves listen on: it says so when listen waited for a grant,
    /// and otherwise only ends the line the ^C is on.
    #[test]
    fn ctrl_c_says_listen_stays_on_only_once_a_grant_was_missing() {
        let at = Instant::now();
        let mut checklist = Checklist::new("Right Command", at);
        let starting = listen(PartState::Starting, Some("loading the recogniser"));
        checklist.next(Some(&starting), at + secs(1));
        assert_eq!(checklist.interrupted(), "");
        checklist.next(Some(&waiting(false, Microphone::Granted)), at + secs(2));
        checklist.next(Some(&starting), at + secs(3));
        assert_eq!(
            checklist.interrupted(),
            "dictation stays on; the next `callbox dictation on`, or the next login, picks it up once the grants are there"
        );
    }

    #[test]
    fn a_denied_microphone_opens_its_pane_and_a_restricted_one_fails() {
        let at = Instant::now();
        let mut checklist = Checklist::new("Right Command", at);
        let denied = waiting(true, Microphone::Denied);
        assert_eq!(
            checklist.next(Some(&denied), at + secs(1)),
            [
                print("dictation: waiting for the Microphone"),
                print(
                    "  Microphone     denied: switch Callbox on in System Settings > Privacy & Security > Microphone"
                ),
                Step::Open(Pane::Microphone),
            ]
        );
        assert_eq!(checklist.next(Some(&denied), at + secs(2)), []);
        let granted = waiting(false, Microphone::Granted);
        assert_eq!(
            checklist.next(Some(&granted), at + secs(3))[0],
            print("  Microphone     granted")
        );

        // Asked, then refused in the dialog: the pane, and no second ask.
        let mut checklist = Checklist::new("Right Command", at);
        checklist.next(Some(&waiting(true, Microphone::NotAsked)), at + secs(1));
        assert_eq!(
            checklist.next(Some(&denied), at + secs(2))[1..],
            [Step::Open(Pane::Microphone)]
        );
        assert_eq!(checklist.next(Some(&denied), at + secs(3)), []);

        let mut checklist = Checklist::new("Right Command", at);
        assert_eq!(
            checklist.next(Some(&waiting(true, Microphone::Restricted)), at + secs(1)),
            [
                print("dictation: waiting for the Microphone"),
                Step::Fail("the Microphone is restricted on this Mac; dictation cannot run".into()),
            ]
        );
    }

    #[test]
    fn the_checklist_waits_out_the_restart() {
        let at = Instant::now();
        let mut checklist = Checklist::new("Right Command", at);
        checklist.next(Some(&waiting(false, Microphone::Granted)), at + secs(2));
        for n in 3..=32 {
            assert_eq!(checklist.next(None, at + secs(n)), [], "{n} s");
        }
        assert_eq!(
            checklist.next(None, at + secs(33)),
            [Step::Fail(
                "callbox stopped answering; see callbox status".into()
            )]
        );
    }

    #[test]
    fn a_failed_or_stopped_listen_ends_the_checklist() {
        let at = Instant::now();
        let mut checklist = Checklist::new("Right Command", at);
        let failed = listen(PartState::Failed, Some("dictation panicked: boom"));
        assert_eq!(
            checklist.next(Some(&failed), at),
            [Step::Fail("dictation panicked: boom".into())]
        );
        assert_eq!(
            checklist.next(Some(&listen(PartState::Off, None)), at),
            [Step::Fail("dictation was turned off".into())]
        );
    }

    #[test]
    fn each_pane_opens_at_its_own_url() {
        assert_eq!(
            Pane::Accessibility.url(),
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        );
        assert_eq!(
            Pane::Microphone.url(),
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
        );
    }

    #[test]
    fn a_scripted_listen_on_says_what_is_missing_and_exits_1() {
        assert_eq!(
            scripted(Some(&waiting(false, Microphone::NotAsked))).as_deref(),
            Some(
                "dictation is waiting for the Microphone and Accessibility: run `callbox dictation on` in a terminal to grant them"
            )
        );
        let one = scripted(Some(&waiting(false, Microphone::Granted))).unwrap();
        assert_eq!(
            one,
            "dictation is waiting for Accessibility: run `callbox dictation on` in a terminal to grant it"
        );
        assert_eq!(scripted(Some(&listen(PartState::On, None))), None);
        assert_eq!(scripted(None), None);
    }
}
