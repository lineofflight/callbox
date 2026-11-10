//! What is asked and answered over the daemon's socket: one line a
//! request, one line a reply (`ok`, `stopped`, `not running`, `stopping`
//! or `error: …`), but for `status`, whose reply is one line of JSON, and
//! `hear`, whose `ok` is followed by the words as they are heard, then
//! the close. Its client may write `stop`, which ends the dictation as a
//! tap would; going away does the same. `record`'s `ok` is followed by
//! `RECORD_SECONDS` of the microphone at `RECORD_RATE`, as little-endian
//! f32 samples as they come, or less if the microphone stops, then the
//! close.

use clap::ValueEnum;
use listen::grants::Grants;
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

/// How long `record` records for `voice clone`.
pub const RECORD_SECONDS: u32 = 10;
/// The rate `record` records at: a voice cloned of listen's 16 kHz would
/// sound dull.
pub const RECORD_RATE: u32 = 24_000;

/// What `voice dictation on` has the daemon ask macOS for: the daemon
/// asks, so the grant is its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grant {
    Microphone,
    Accessibility,
}

/// What a client asks of the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Status,
    /// Turn listen on, and remember it.
    On,
    /// Turn listen off, and remember it.
    Off,
    /// End voice: both parts off, then the daemon exits.
    Stop,
    Key(Verb),
    /// A dictation whose words come back to the client.
    Hear,
    /// Show macOS's prompt for a grant listen waits for.
    Grant(Grant),
    /// A recording for `voice clone`, whose samples come back to the
    /// client.
    Record,
}

impl Request {
    /// The line that asks it.
    pub fn line(&self) -> String {
        match self {
            Request::Status => "status".into(),
            Request::On => "on listen".into(),
            Request::Off => "off listen".into(),
            Request::Stop => "stop".into(),
            Request::Key(verb) => verb.word().into(),
            Request::Hear => "hear".into(),
            Request::Grant(Grant::Microphone) => "grant microphone".into(),
            Request::Grant(Grant::Accessibility) => "grant accessibility".into(),
            Request::Record => "record".into(),
        }
    }

    /// The request `line` asks, if it is one.
    pub fn parse(line: &str) -> Option<Request> {
        let verbs = Verb::value_variants().iter().copied();
        [
            Request::Status,
            Request::On,
            Request::Off,
            Request::Stop,
            Request::Hear,
            Request::Grant(Grant::Microphone),
            Request::Grant(Grant::Accessibility),
            Request::Record,
        ]
        .into_iter()
        .chain(verbs.map(Request::Key))
        .find(|request| request.line() == line)
    }
}

/// Why `record` is refused on a Mac without the Microphone, and why
/// `voice clone` will not count down there.
pub const NO_MICROPHONE: &str = "voice has no Microphone grant; `voice dictation on` asks for it";

/// Why `on say` and `off say` are refused.
pub const SAY_ALWAYS: &str =
    "say is on whenever voice runs; `voice mute` silences it, `voice stop` stops voice";

/// The reply refusing a request, and why.
pub fn error(why: &str) -> String {
    format!("error: {why}")
}

/// The reply to `line`, which `parse` finds no request in: say's two lines
/// say why say cannot be switched, and any other is unknown.
pub fn refused(line: &str) -> String {
    match line {
        "on say" | "off say" => error(SAY_ALWAYS),
        _ => error(&format!("unknown command \"{line}\"")),
    }
}

/// `reply` as a command takes it: an error for a refusal, else the reply.
pub fn outcome(reply: &str) -> anyhow::Result<String> {
    match reply.strip_prefix("error: ") {
        Some(why) => Err(anyhow::anyhow!("{why}")),
        None => Ok(reply.to_string()),
    }
}

/// The daemon and each part, as `status` answers, the parts named as
/// users know them: say as speech, listen as dictation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub version: String,
    pub pid: u32,
    #[serde(rename = "speech")]
    pub say: PartStatus,
    #[serde(rename = "dictation")]
    pub listen: PartStatus,
    /// listen's grants, as checked for this answer: on a Mac only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grants: Option<Grants>,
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

/// How long the daemon may take over `request`: an off waits for listen
/// to stop, up to 5 s, and either may wait behind say stopping, up to
/// 12 s; the rest are at once.
fn reply_within(request: &Request) -> Duration {
    match request {
        Request::Off | Request::Stop => Duration::from_secs(20),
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
            Request::On,
            Request::Off,
            Request::Stop,
            Request::Key(Verb::Press),
            Request::Key(Verb::Release),
            Request::Key(Verb::Toggle),
            Request::Key(Verb::Cancel),
            Request::Hear,
            Request::Grant(Grant::Microphone),
            Request::Grant(Grant::Accessibility),
            Request::Record,
        ];
        let lines: Vec<String> = all.iter().map(Request::line).collect();
        assert_eq!(
            lines,
            [
                "status",
                "on listen",
                "off listen",
                "stop",
                "press",
                "release",
                "toggle",
                "cancel",
                "hear",
                "grant microphone",
                "grant accessibility",
                "record"
            ]
        );
        for request in all {
            assert_eq!(Request::parse(&request.line()), Some(request.clone()));
        }
        for line in [
            "on both",
            "",
            "status now",
            "on say",
            "off say",
            "on",
            "grant",
            "record now",
        ] {
            assert_eq!(Request::parse(line), None, "{line:?}");
        }
    }

    /// say is on whenever voice runs: its two lines are refused, saying
    /// how to silence say or stop voice; any other line is unknown.
    #[test]
    fn say_s_lines_are_refused_and_any_other_is_unknown() {
        assert_eq!(
            SAY_ALWAYS,
            "say is on whenever voice runs; `voice mute` silences it, `voice stop` stops voice"
        );
        for line in ["on say", "off say"] {
            assert_eq!(refused(line), format!("error: {SAY_ALWAYS}"), "{line}");
        }
        assert_eq!(refused("on both"), "error: unknown command \"on both\"");
    }

    #[test]
    fn each_key_verb_is_a_key_event() {
        assert_eq!(Verb::Press.key_event(), KeyEvent::Down);
        assert_eq!(Verb::Release.key_event(), KeyEvent::Up);
        assert_eq!(Verb::Cancel.key_event(), KeyEvent::Escape);
        assert_eq!(Verb::Toggle.key_event(), KeyEvent::Down, "then a release");
    }

    /// Turning listen off waits for it to stop, up to 5 s, and either may
    /// wait behind say stopping, up to 12 s.
    #[test]
    fn an_off_or_a_stop_is_waited_for_longer_than_the_rest() {
        assert_eq!(reply_within(&Request::Off), Duration::from_secs(20));
        assert_eq!(reply_within(&Request::Stop), Duration::from_secs(20));
        assert_eq!(reply_within(&Request::Status), Duration::from_secs(2));
        assert_eq!(reply_within(&Request::On), common::ipc::TIMEOUT);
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
            grants: None,
        };
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "version": "0.1.0",
                "pid": 4242,
                "speech": { "state": "off" },
                "dictation": {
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

    /// On a Mac the status carries listen's grants; elsewhere it has none.
    #[test]
    fn a_status_carries_the_grants_only_where_there_are_some() {
        let status = DaemonStatus {
            version: "0.1.0".into(),
            pid: 4242,
            say: PartStatus::default(),
            listen: PartStatus::default(),
            grants: Some(Grants {
                accessibility: false,
                microphone: listen::grants::Microphone::NotAsked,
            }),
        };
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(
            json["grants"],
            serde_json::json!({ "accessibility": false, "microphone": "not-asked" })
        );
        assert_eq!(
            serde_json::from_value::<DaemonStatus>(json).unwrap(),
            status
        );
    }
}
