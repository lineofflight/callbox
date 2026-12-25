//! What is asked and answered over the daemon's socket: one line a
//! request, one line a reply (`ok`, `stopped`, `not running`, `stopping`
//! or `error: …`), but for `status` and `now`, whose reply is one line of
//! JSON, `now after <n>`, whose reply waits until what woofer is doing has
//! changed since change `n`, or `WAIT` has passed, and
//! `hear`, whose `ok` is followed by the words as they are heard, then
//! the close. Its client may write `stop`, which ends the dictation as a
//! tap would; going away does the same. `record`'s `ok` is followed by
//! `RECORD_SECONDS` of the microphone at `RECORD_RATE`, as little-endian
//! f32 samples as they come, or less if the microphone stops, then the
//! close.

use clap::ValueEnum;
use listen::grants::Grants;
use listen::keys::KeyEvent;
pub use listen::notice::{Notice, Why};
pub use say::speech::Speaker;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

/// What `woofer key` does to listen's key.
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

/// How long `record` records for `woofer clone`.
pub const RECORD_SECONDS: u32 = 10;
/// The rate `record` records at: a voice cloned of listen's 16 kHz would
/// sound dull.
pub const RECORD_RATE: u32 = 24_000;

/// What `woofer dictation on` and the menu bar have the daemon ask macOS
/// for: the daemon asks, so the grant is its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "lower")]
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
    /// End woofer: both parts off, then the daemon exits.
    Stop,
    Key(Verb),
    /// A dictation whose words come back to the client.
    Hear,
    /// Show macOS's prompt for a grant listen waits for.
    Grant(Grant),
    /// A recording for `woofer clone`, whose samples come back to the
    /// client.
    Record,
    /// What woofer is doing: at once, or once it has changed since the
    /// change numbered.
    Now(Option<u64>),
    /// Live mode on, off, or, with `None`, flipped.
    Live(Option<bool>),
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
            Request::Now(None) => "now".into(),
            Request::Now(Some(n)) => format!("now after {n}"),
            Request::Live(None) => "live".into(),
            Request::Live(Some(true)) => "live on".into(),
            Request::Live(Some(false)) => "live off".into(),
        }
    }

    /// The request `line` asks, if it is one.
    pub fn parse(line: &str) -> Option<Request> {
        if let Some(n) = line.strip_prefix("now after ") {
            return n.parse().ok().map(|n| Request::Now(Some(n)));
        }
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
            Request::Now(None),
            Request::Live(None),
            Request::Live(Some(true)),
            Request::Live(Some(false)),
        ]
        .into_iter()
        .chain(verbs.map(Request::Key))
        .find(|request| request.line() == line)
    }
}

/// Why `record` is refused on a Mac without the Microphone, and why
/// `woofer clone` will not count down there.
pub const NO_MICROPHONE: &str = "woofer has no Microphone grant; `woofer dictation on` asks for it";

/// Why `on say` and `off say` are refused.
pub const SAY_ALWAYS: &str =
    "say is on whenever woofer runs; `woofer mute` silences it, `woofer stop` stops woofer";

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

/// How a part is doing; for listen on, what `woofer status` lists of it.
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
    /// Live mode is on: each turn said is typed and sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dictations: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// Who holds secure input, while it lasts and the key starts nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secure_input: Option<String>,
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
    /// The state as `woofer status` words it.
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

/// The longest `now after <n>` waits for a change: then it answers with
/// what woofer is doing all the same, its `n` as it was, so a client that
/// loops asks again, and one run by a program with a time limit, such as
/// a Herdr mod's 10 minutes, ends within it.
pub const WAIT: Duration = Duration::from_secs(300);

/// What woofer is doing, as `now` answers. `n` counts the changes to the
/// rest since the daemon started. `dictating` is listen's `recording`,
/// `speaking` anything queued or playing, and `speaker` the agent whose
/// reply is heard: none for `/say`, nor while a dictation holds speech.
/// `muted` is whether agent speech is, and `live` whether live mode is
/// on, so the microphone is open between turns. `notice` says why the
/// last dictation typed nothing, until the next starts.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Now {
    pub n: u64,
    pub dictating: bool,
    pub speaking: bool,
    pub speaker: Option<Speaker>,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub live: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<Notice>,
}

impl Now {
    /// What `woofer now` prints: a dictation first, as what agents say
    /// waits for it, then the agent speaking, with its label and project.
    pub fn words(&self) -> String {
        match (self.dictating, self.speaking, &self.speaker) {
            (true, true, _) => "dictating, speech waiting".into(),
            (true, false, _) => "dictating".into(),
            (false, _, Some(speaker)) => {
                let mut words = format!("speaking: {}", speaker.name);
                if let Some(label) = &speaker.label {
                    words += &format!(" ({label})");
                }
                if let Some(project) = &speaker.project {
                    words += &format!(" in {project}");
                }
                words
            }
            (false, true, None) => "speaking".into(),
            (false, false, None) if self.live => "listening".into(),
            (false, false, None) => "idle".into(),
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
/// 12 s; a `now after` up to `WAIT`, and the daemon's tick to notice; the
/// rest are at once.
fn reply_within(request: &Request) -> Duration {
    match request {
        Request::Off | Request::Stop => Duration::from_secs(20),
        Request::Now(Some(_)) => WAIT + Duration::from_secs(10),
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
            Request::Now(None),
            Request::Now(Some(43)),
            Request::Live(None),
            Request::Live(Some(true)),
            Request::Live(Some(false)),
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
                "record",
                "now",
                "now after 43",
                "live",
                "live on",
                "live off"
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
            "now after",
            "now after x",
            "now after -1",
            "now 43",
            "live now",
        ] {
            assert_eq!(Request::parse(line), None, "{line:?}");
        }
    }

    /// say is on whenever woofer runs: its two lines are refused, saying
    /// how to silence say or stop woofer; any other line is unknown.
    #[test]
    fn say_s_lines_are_refused_and_any_other_is_unknown() {
        assert_eq!(
            SAY_ALWAYS,
            "say is on whenever woofer runs; `woofer mute` silences it, `woofer stop` stops woofer"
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

    /// A `now after` waits for the change, which may be a while.
    #[test]
    fn a_now_that_waits_is_waited_for_past_its_longest_wait() {
        assert_eq!(reply_within(&Request::Now(None)), common::ipc::TIMEOUT);
        assert!(reply_within(&Request::Now(Some(3))) > WAIT);
    }

    #[test]
    fn now_is_one_small_line_of_json() {
        let now = Now {
            n: 43,
            dictating: false,
            speaking: true,
            speaker: Some(Speaker {
                pid: 22192,
                name: "claude".into(),
                project: Some("/path".into()),
                label: None,
                folder: None,
            }),
            muted: false,
            live: false,
            notice: None,
        };
        let line = serde_json::to_string(&now).unwrap();
        assert_eq!(
            line,
            r#"{"n":43,"dictating":false,"speaking":true,"speaker":{"pid":22192,"name":"claude","project":"/path"},"muted":false,"live":false}"#
        );
        assert_eq!(serde_json::from_str::<Now>(&line).unwrap(), now);
        let labelled = Now {
            speaker: Some(Speaker {
                pid: 22192,
                name: "claude-code".into(),
                project: None,
                label: Some("rig/t3".into()),
                folder: None,
            }),
            ..now
        };
        let line = serde_json::to_string(&labelled).unwrap();
        assert_eq!(
            line,
            r#"{"n":43,"dictating":false,"speaking":true,"speaker":{"pid":22192,"name":"claude-code","project":null,"label":"rig/t3"},"muted":false,"live":false}"#
        );
        assert_eq!(serde_json::from_str::<Now>(&line).unwrap(), labelled);
        let folder = Now {
            speaker: Some(Speaker {
                pid: 22192,
                name: "claude".into(),
                project: None,
                label: None,
                folder: Some("/path".into()),
            }),
            ..labelled
        };
        let line = serde_json::to_string(&folder).unwrap();
        assert_eq!(
            line,
            r#"{"n":43,"dictating":false,"speaking":true,"speaker":{"pid":22192,"name":"claude","project":null,"folder":"/path"},"muted":false,"live":false}"#
        );
        assert_eq!(serde_json::from_str::<Now>(&line).unwrap(), folder);
        let idle = serde_json::to_string(&Now::default()).unwrap();
        assert_eq!(
            idle,
            r#"{"n":0,"dictating":false,"speaking":false,"speaker":null,"muted":false,"live":false}"#
        );
        // From a daemon before live mode.
        let old = r#"{"n":0,"dictating":false,"speaking":false,"speaker":null}"#;
        assert_eq!(serde_json::from_str::<Now>(old).unwrap(), Now::default());
    }

    /// Why the last dictation typed nothing, while it is news: a reason,
    /// never the words.
    #[test]
    fn now_says_why_the_last_dictation_typed_nothing() {
        let now = Now {
            notice: Some(Notice {
                n: 2,
                why: Why::Window,
                kept: true,
                held: None,
            }),
            ..Now::default()
        };
        let line = serde_json::to_string(&now).unwrap();
        assert_eq!(
            line,
            r#"{"n":0,"dictating":false,"speaking":false,"speaker":null,"muted":false,"live":false,"notice":{"n":2,"why":"window","kept":true}}"#
        );
        assert_eq!(serde_json::from_str::<Now>(&line).unwrap(), now);
    }

    /// What `woofer now` prints: a dictation first, as what agents say
    /// waits for it; then the agent speaking, by name and project.
    #[test]
    fn now_reads_as_plain_words() {
        let claude = |project: Option<&str>| Speaker {
            pid: 1,
            name: "claude".into(),
            project: project.map(str::to_string),
            label: None,
            folder: None,
        };
        let labelled = |project: Option<&str>| Speaker {
            name: "claude-code".into(),
            label: Some("rig/t3".into()),
            ..claude(project)
        };
        let now = |dictating, speaking, speaker| Now {
            n: 1,
            dictating,
            speaking,
            speaker,
            muted: false,
            live: false,
            notice: None,
        };
        assert_eq!(now(false, false, None).words(), "idle");
        let live = |dictating| Now {
            live: true,
            ..now(dictating, false, None)
        };
        assert_eq!(live(false).words(), "listening");
        assert_eq!(live(true).words(), "dictating");
        assert_eq!(now(true, false, None).words(), "dictating");
        assert_eq!(now(true, true, None).words(), "dictating, speech waiting");
        assert_eq!(
            now(false, true, Some(claude(Some("~/code/woofer")))).words(),
            "speaking: claude in ~/code/woofer"
        );
        assert_eq!(
            now(false, true, Some(claude(None))).words(),
            "speaking: claude"
        );
        assert_eq!(now(false, true, None).words(), "speaking");
        assert_eq!(
            now(false, true, Some(labelled(None))).words(),
            "speaking: claude-code (rig/t3)"
        );
        assert_eq!(
            now(false, true, Some(labelled(Some("~/code/woofer")))).words(),
            "speaking: claude-code (rig/t3) in ~/code/woofer"
        );
        assert_eq!(
            now(true, true, Some(claude(None))).words(),
            "dictating, speech waiting"
        );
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
