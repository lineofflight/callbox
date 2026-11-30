//! What `/health` and the daemon's socket say, parsed down to what `callbox
//! config` shows: the "Muted" note beside the title on every tab, the
//! Status tab's own Daemon and Agents sections, and the You tab's
//! daemon rows, in the words `callbox status` uses (`crate::status`). No
//! I/O: `mod.rs` polls both off the UI thread and hands the body to
//! `health`; `view.rs` renders what comes back. Model presence is checked
//! straight from `say::models`, since that works without the daemon.

use crate::daemon::protocol::DaemonStatus;
use say::language::Language;
use say::models;
use say::voices::Voice;
use serde::Deserialize;
use std::path::Path;

/// One agent connected to the daemon, as the tab shows it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AgentRow {
    pub name: String,
    /// The project directory it works in, as the config file names it.
    #[serde(default)]
    pub project: Option<String>,
    /// Its voice's id, such as `charles`.
    pub voice: String,
}

/// The daemon's `/health`, parsed down to what `callbox config` shows.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Info {
    pub pid: u64,
    pub version: String,
    /// `speaking` while anything is queued or playing, else `idle`.
    pub state: String,
    pub muted: bool,
    /// Seconds left on a timed mute; `None` for an untimed one, or none
    /// at all.
    #[serde(default)]
    pub unmute_in_secs: Option<u64>,
    /// When a mute until a time of day ends, in seconds since 1970.
    #[serde(default)]
    pub unmute_at: Option<u64>,
    /// Whether quiet hours are what mutes.
    #[serde(default)]
    pub quiet_hours: bool,
    #[serde(default)]
    pub agents: Vec<AgentRow>,
}

/// What `/health` last said, or that no say that has started could be
/// reached.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Health {
    /// Nothing answers, or a say still downloading or loading its
    /// models: how far it has got, the daemon says on its socket.
    #[default]
    Unreachable,
    /// Something that is not say answers on the port, a PSST say: its
    /// `/health` names another service. Shown as not running, with who
    /// holds the port, and previews are kept from playing through it.
    Held,
    Reachable(Info),
}

/// Parses a `/health` response body into `Health`: `Held` for one naming
/// another service, as `mcp::probe` has it; `Reachable` once say has
/// started; `Unreachable` while `Startup` in `mcp.rs` says it is
/// starting, and for anything not shaped like either.
pub fn health(body: &str) -> Health {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return Health::Unreachable;
    };
    match value["name"].as_str() {
        Some("callbox") => {}
        Some(_) => return Health::Held,
        None => return Health::Unreachable,
    }
    if value["state"] == "starting" {
        return Health::Unreachable;
    }
    serde_json::from_value(value)
        .map(Health::Reachable)
        .unwrap_or(Health::Unreachable)
}

/// The You tab's Daemon row and the rows under it: listen's state in
/// `callbox status`'s words, its detail with it, then its rows as `callbox
/// status` lists them, without their indent; `None` when the daemon does
/// not answer.
pub fn listen_daemon(daemon: Option<&DaemonStatus>) -> Option<Vec<String>> {
    let listen = &daemon?.listen;
    let rows = crate::status::listen_lines(listen).into_iter();
    let rows = rows.map(|row| row.trim_start().to_string());
    Some(
        std::iter::once(crate::status::listen_word(listen))
            .chain(rows)
            .collect(),
    )
}

/// Whether a required model is cached.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelRow {
    pub label: String,
    pub present: bool,
    /// Fetched the first time its language is spoken, not with what say
    /// starts with: English's pack and the voice.
    pub when_spoken: bool,
}

/// Every model `voice` needs to speak, and whether each is cached whole
/// in `dir`; every row reads missing without a cache directory.
pub fn model_rows(voice: &Voice, dir: Option<&Path>) -> Vec<ModelRow> {
    let first = models::required(Language::English, voice.id).unwrap_or_default();
    models::listed(voice, dir.unwrap_or(Path::new("")))
        .into_iter()
        .map(|(name, _, present)| ModelRow {
            label: model_label(name, voice),
            present: dir.is_some() && present,
            when_spoken: !first.iter().any(|file| file.name == name),
        })
        .collect()
}

/// A pack by its own name; the voice file named for the voice it is.
fn model_label(name: &str, voice: &Voice) -> String {
    match name {
        "voice" => format!("Voice ({})", voice.name),
        name => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::protocol::{PartState, PartStatus};
    use say::voices;

    fn parse(body: &str) -> Option<Info> {
        serde_json::from_str(body).ok()
    }

    fn health_json(overrides: &str) -> String {
        format!(
            r#"{{
                "name": "callbox",
                "pid": 123,
                "version": "0.1.0",
                "state": "idle",
                "speaking": false,
                "muted": false,
                "agents": []
                {overrides}
            }}"#
        )
    }

    #[test]
    fn parse_reads_the_daemon_s_own_fields() {
        let info = parse(&health_json("")).unwrap();
        assert_eq!(
            info,
            Info {
                pid: 123,
                version: "0.1.0".into(),
                state: "idle".into(),
                muted: false,
                unmute_in_secs: None,
                unmute_at: None,
                quiet_hours: false,
                agents: vec![],
            }
        );
    }

    #[test]
    fn parse_reads_a_timed_mute() {
        let body = r#"{
            "pid": 1, "version": "1", "state": "idle", "speaking": false,
            "muted": true, "unmute_in_secs": 1500,
            "agents": []
        }"#;
        assert_eq!(parse(body).unwrap().unmute_in_secs, Some(1500));
    }

    #[test]
    fn parse_reads_a_mute_until_a_time() {
        let body = r#"{
            "pid": 1, "version": "1", "state": "idle", "speaking": false,
            "muted": true, "unmute_in_secs": 1500, "unmute_at": 1793163600,
            "agents": []
        }"#;
        assert_eq!(parse(body).unwrap().unmute_at, Some(1_793_163_600));
    }

    #[test]
    fn parse_reads_each_connected_agent() {
        let body = r#"{
            "pid": 1, "version": "1", "state": "speaking", "speaking": true,
            "muted": true,
            "agents": [
                {"name": "claude-code", "voice": "michael", "project": "~/code/psst"},
                {"name": "codex", "voice": "charles"}
            ]
        }"#;
        let info = parse(body).unwrap();
        assert_eq!(
            info.agents,
            vec![
                AgentRow {
                    name: "claude-code".into(),
                    project: Some("~/code/psst".into()),
                    voice: "michael".into(),
                },
                AgentRow {
                    name: "codex".into(),
                    project: None,
                    voice: "charles".into(),
                },
            ]
        );
        assert!(info.muted);
        assert_eq!(info.state, "speaking");
    }

    #[test]
    fn parse_rejects_anything_not_shaped_like_health() {
        assert_eq!(parse("not json"), None);
        assert_eq!(parse("{}"), None);
        assert_eq!(parse(r#"{"pid": 1}"#), None);
    }

    #[test]
    fn health_reads_a_running_daemon_as_reachable() {
        let info = parse(&health_json("")).unwrap();
        assert_eq!(health(&health_json("")), Health::Reachable(info));
    }

    /// While the models download, and while they load, though the rest
    /// of `/health` is there.
    #[test]
    fn health_reads_a_say_still_starting_as_unreachable() {
        let downloading = r#"{
            "name": "callbox", "version": "0.1.0", "pid": 1, "state": "starting",
            "downloading": {"model": "Pocket TTS, English", "done": 123, "total": 456}
        }"#;
        assert_eq!(health(downloading), Health::Unreachable);
        let loading = r#"{
            "name": "callbox", "version": "0.1.0", "pid": 1, "state": "starting",
            "speaking": false, "muted": false, "agents": []
        }"#;
        assert_eq!(health(loading), Health::Unreachable);
    }

    /// A PSST on say's port answers `/health` in say's shape, under its
    /// own name: it is not say, and nothing of it is shown as say's.
    #[test]
    fn health_reads_another_service_s_health_as_held() {
        let body = r#"{
            "name": "psst", "pid": 1, "version": "1", "state": "idle", "speaking": false,
            "muted": false, "agents": []
        }"#;
        assert_eq!(health(body), Health::Held);
        assert_eq!(
            health(r#"{"name": "psst", "state": "starting"}"#),
            Health::Held,
            "whatever it says of itself"
        );
    }

    #[test]
    fn health_reads_garbage_as_unreachable() {
        assert_eq!(health("not json"), Health::Unreachable);
        assert_eq!(health("{}"), Health::Unreachable);
    }

    /// The daemon answering with listen as given.
    fn with_listen(listen: PartStatus) -> DaemonStatus {
        DaemonStatus {
            version: "0.1.0".into(),
            pid: 4242,
            say: PartStatus::default(),
            listen,
            grants: None,
        }
    }

    /// The You tab's Daemon row words listen by its state, as `callbox
    /// status` does, detail and all; its own rows sit under it: `callbox
    /// status`'s, without their indent.
    #[test]
    fn the_listen_tab_words_listen_by_its_state_then_lists_its_rows() {
        assert_eq!(listen_daemon(None), None, "no daemon");
        let off = with_listen(PartStatus::default());
        assert_eq!(listen_daemon(Some(&off)).unwrap(), ["off"]);
        let state = |state, detail: &str| {
            with_listen(PartStatus {
                state,
                detail: Some(detail.into()),
                ..PartStatus::default()
            })
        };
        let failed = state(PartState::Failed, "dictation panicked: boom");
        assert_eq!(
            listen_daemon(Some(&failed)).unwrap(),
            ["failed: dictation panicked: boom"]
        );
        let starting = state(PartState::Starting, "loading the recogniser");
        assert_eq!(
            listen_daemon(Some(&starting)).unwrap(),
            ["starting: loading the recogniser"]
        );
        let waiting = state(PartState::Waiting, "waiting for Accessibility");
        assert_eq!(
            listen_daemon(Some(&waiting)).unwrap(),
            ["on, waiting for Accessibility; `callbox dictation on` asks for it"]
        );

        let on = with_listen(PartStatus {
            state: PartState::On,
            recogniser: Some("Core ML".into()),
            dictations: Some(3),
            last_error: Some("the key is not watched".into()),
            ..PartStatus::default()
        });
        assert_eq!(
            listen_daemon(Some(&on)).unwrap(),
            [
                "on",
                "recogniser  Core ML",
                "dictations  3",
                "last error  the key is not watched"
            ]
        );
    }

    fn eve() -> &'static Voice {
        voices::find("eve").unwrap()
    }

    #[test]
    fn without_a_cache_directory_every_model_reads_missing() {
        let rows = model_rows(eve(), None);
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Pocket TTS, English",
                "Pocket TTS, French",
                "Pocket TTS, German",
                "Pocket TTS, Spanish",
                "Pocket TTS, Portuguese",
                "Pocket TTS, Italian",
                "Pocket TTS, Dutch",
                "Voice (Eve)",
            ]
        );
        assert!(rows.iter().all(|r| !r.present), "{rows:?}");
        let when_spoken: Vec<_> = rows.iter().map(|r| r.when_spoken).collect();
        assert_eq!(
            when_spoken,
            [false, true, true, true, true, true, true, false],
            "English's pack and the voice come first"
        );
    }

    /// A pack is one row, present once every file of it is there.
    #[test]
    fn a_model_reads_present_once_its_files_are_in_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let english = models::pack(Language::English);
        for file in &english[1..] {
            let path = dir.path().join(file.file.as_ref());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        let rows = model_rows(eve(), Some(dir.path()));
        assert!(!rows[0].present, "short of its first file");
        let first = dir.path().join(english[0].file.as_ref());
        std::fs::create_dir_all(first.parent().unwrap()).unwrap();
        std::fs::write(first, b"x").unwrap();
        let rows = model_rows(eve(), Some(dir.path()));
        assert!(rows[0].present, "English is there");
        assert!(!rows[1].present, "French is not");
        assert!(!rows[6].present, "nor the voice");
    }
}
