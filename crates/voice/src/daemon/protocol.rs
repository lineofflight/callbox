//! What is asked and answered over the daemon's socket: one line a
//! request, one line a reply (`ok`, `stopped`, `not running` or `error:
//! …`), but for `status`, whose reply is one line of JSON.

use crate::part::Part;
use clap::ValueEnum;
use listen::keys::KeyEvent;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

/// What `voice key` does to listen's key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "lower")]
pub enum Verb {
    /// Press the key.
    Press,
    /// Release the key.
    Release,
    /// Tap the key: start a dictation, or stop the one running.
    Toggle,
    /// Cancel the dictation running, as Esc does.
    Cancel,
}

impl Verb {
    /// What the key does: a toggle presses it, and is then released.
    pub fn key_event(self) -> KeyEvent {
        match self {
            Verb::Press | Verb::Toggle => KeyEvent::Down,
            Verb::Release => KeyEvent::Up,
            Verb::Cancel => KeyEvent::Escape,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Verb::Press => "press",
            Verb::Release => "release",
            Verb::Toggle => "toggle",
            Verb::Cancel => "cancel",
        }
    }
}

/// What a client asks of the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Status,
    On(Part),
    Off(Part),
    Key(Verb),
    /// A dictation whose words come back to the client.
    Hear,
}

impl Request {
    /// The line that asks it.
    pub fn line(&self) -> String {
        match self {
            Request::Status => "status".into(),
            Request::On(part) => format!("on {}", part.name()),
            Request::Off(part) => format!("off {}", part.name()),
            Request::Key(verb) => verb.word().into(),
            Request::Hear => "hear".into(),
        }
    }

    /// The request `line` asks, if it is one.
    pub fn parse(line: &str) -> Option<Request> {
        let parts = Part::BOTH.into_iter();
        let verbs = Verb::value_variants().iter().copied();
        [Request::Status, Request::Hear]
            .into_iter()
            .chain(parts.clone().map(Request::On))
            .chain(parts.map(Request::Off))
            .chain(verbs.map(Request::Key))
            .find(|request| request.line() == line)
    }
}

/// The reply refusing a request, and why.
pub fn error(why: &str) -> String {
    format!("error: {why}")
}

/// `reply` as a command takes it: an error for a refusal, else the reply.
pub fn outcome(reply: &str) -> anyhow::Result<String> {
    match reply.strip_prefix("error: ") {
        Some(why) => Err(anyhow::anyhow!("{why}")),
        None => Ok(reply.to_string()),
    }
}

/// The daemon and each part, as `status` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub version: String,
    pub pid: u32,
    pub say: PartStatus,
    pub listen: PartStatus,
}

/// How a part is doing; for listen on, what `voice status` lists of it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PartStatus {
    pub state: PartState,
    /// What a part starting is doing, or why one failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recogniser: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dictations: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartState {
    #[default]
    Off,
    Starting,
    On,
    /// On, but for a grant macOS has yet to give.
    Waiting,
    /// Off, for the reason in `detail`.
    Failed,
}

impl PartState {
    /// The state as `voice status` words it.
    pub fn word(self) -> &'static str {
        match self {
            PartState::Off => "off",
            PartState::Starting => "starting",
            PartState::On => "on",
            PartState::Waiting => "waiting",
            PartState::Failed => "failed",
        }
    }
}

/// The running daemon's status; `None` when nothing answers on `socket`
/// or what answers is no daemon's status.
pub fn status(socket: &Path) -> Option<DaemonStatus> {
    let reply = common::ipc::send(socket, &Request::Status.line()).ok()?;
    serde_json::from_str(&reply).ok()
}

/// The daemon's reply to `request`, waited for as long as it may take.
pub fn ask(socket: &Path, request: &Request) -> anyhow::Result<String> {
    common::ipc::send_within(socket, &request.line(), reply_within(request))
}

/// How long the daemon may take over `request`: an off waits for the
/// part to stop, say up to 12 s and listen up to 5; the rest are at once.
fn reply_within(request: &Request) -> Duration {
    match request {
        Request::Off(_) => Duration::from_secs(15),
        _ => common::ipc::TIMEOUT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_request_has_one_line_and_parses_back() {
        let all = [
            Request::Status,
            Request::On(Part::Say),
            Request::On(Part::Listen),
            Request::Off(Part::Say),
            Request::Off(Part::Listen),
            Request::Key(Verb::Press),
            Request::Key(Verb::Release),
            Request::Key(Verb::Toggle),
            Request::Key(Verb::Cancel),
            Request::Hear,
        ];
        let lines: Vec<String> = all.iter().map(Request::line).collect();
        assert_eq!(
            lines,
            [
                "status",
                "on say",
                "on listen",
                "off say",
                "off listen",
                "press",
                "release",
                "toggle",
                "cancel",
                "hear"
            ]
        );
        for request in all {
            assert_eq!(Request::parse(&request.line()), Some(request.clone()));
        }
        for line in ["on both", "", "status now"] {
            assert_eq!(Request::parse(line), None, "{line:?}");
        }
    }

    #[test]
    fn each_key_verb_is_a_key_event() {
        assert_eq!(Verb::Press.key_event(), KeyEvent::Down);
        assert_eq!(Verb::Release.key_event(), KeyEvent::Up);
        assert_eq!(Verb::Cancel.key_event(), KeyEvent::Escape);
        assert_eq!(Verb::Toggle.key_event(), KeyEvent::Down, "then a release");
    }

    /// Turning a part off waits for it to stop: say up to 12 s, listen 5.
    #[test]
    fn an_off_is_waited_for_longer_than_the_rest() {
        assert_eq!(
            reply_within(&Request::Off(Part::Say)),
            Duration::from_secs(15)
        );
        assert_eq!(
            reply_within(&Request::Off(Part::Listen)),
            Duration::from_secs(15)
        );
        assert_eq!(reply_within(&Request::Status), Duration::from_secs(2));
        assert_eq!(reply_within(&Request::On(Part::Say)), common::ipc::TIMEOUT);
    }

    #[test]
    fn an_outcome_is_the_reply_or_its_error() {
        assert_eq!(outcome("ok").unwrap(), "ok");
        assert_eq!(outcome("stopped").unwrap(), "stopped");
        let e = outcome("error: listen is off").unwrap_err();
        assert_eq!(e.to_string(), "listen is off");
        assert_eq!(error("listen is off"), "error: listen is off");
    }

    #[test]
    fn a_status_round_trips_as_json() {
        let status = DaemonStatus {
            version: "0.1.0".into(),
            pid: 4242,
            say: PartStatus::default(),
            listen: PartStatus {
                state: PartState::On,
                recogniser: Some("Core ML".into()),
                key: Some("right-command".into()),
                recording: Some(false),
                dictations: Some(3),
                ..PartStatus::default()
            },
        };
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "version": "0.1.0",
                "pid": 4242,
                "say": { "state": "off" },
                "listen": {
                    "state": "on",
                    "recogniser": "Core ML",
                    "key": "right-command",
                    "recording": false,
                    "dictations": 3,
                },
            })
        );
        assert_eq!(
            serde_json::from_value::<DaemonStatus>(json).unwrap(),
            status
        );
    }
}
