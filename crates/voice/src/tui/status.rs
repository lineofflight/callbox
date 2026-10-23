//! What `/health` and the daemon's socket say, parsed down to what `voice
//! config` shows: the "Muted" note beside the title on every tab, the
//! Status tab's own Daemon and Agents sections, and the Listen tab's
//! daemon rows. No I/O: `mod.rs` polls both off the UI thread and hands
//! the body to `health`; `view.rs` renders what comes back. Model
//! presence is checked straight from `say::models`, since that works
//! without the daemon.

use crate::daemon::protocol::{DaemonStatus, PartState, PartStatus};
use say::models::{self, ModelFile};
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
    /// Its voice's id, such as `bf_emma`.
    pub voice: String,
}

/// The daemon's `/health`, parsed down to what `voice config` shows.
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
    #[serde(default)]
    pub agents: Vec<AgentRow>,
}

/// A model downloading while the daemon starts, as `Startup::health` in
/// `mcp.rs` reports it: its name, and how far it has got.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Downloading {
    pub model: String,
    pub done: u64,
    #[serde(default)]
    pub total: Option<u64>,
}

/// What `/health` last said, or that the daemon could not be reached.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Health {
    #[default]
    Unreachable,
    /// Something that is not say answers on the port, a PSST say: its
    /// `/health` names another service. Shown as not running, with who
    /// holds the port, and previews are kept from playing through it.
    Held,
    /// The models are still downloading or loading; `None` once nothing
    /// is downloading, meaning they are loading into memory.
    Starting(Option<Downloading>),
    Reachable(Info),
}

/// Parses a `/health` response body into `Health`: `Held` for one naming
/// another service, as `mcp::probe` has it; `Starting` while `Startup`
/// in `mcp.rs` answers for it, `Reachable` once the full router has
/// taken over, or `Unreachable` for anything not shaped like either.
pub fn health(body: &str) -> Health {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return Health::Unreachable;
    };
    match value["name"].as_str() {
        Some("voice") => {}
        Some(_) => return Health::Held,
        None => return Health::Unreachable,
    }
    if value["state"] == "starting" {
        let downloading = serde_json::from_value(value["downloading"].clone()).ok();
        return Health::Starting(downloading);
    }
    serde_json::from_value(value)
        .map(Health::Reachable)
        .unwrap_or(Health::Unreachable)
}

/// "Muted" or "Muted, `<n>` left" beside the title, and on the Status
/// tab's own daemon row; `None` when not muted. Under a minute left
/// shows in seconds, else rounded up to whole minutes; a mute with no
/// timer at all shows with neither.
pub fn mute_label(muted: bool, unmute_in_secs: Option<u64>) -> Option<String> {
    if !muted {
        return None;
    }
    Some(match unmute_in_secs {
        None => "Muted".to_string(),
        Some(secs) if secs < 60 => format!("Muted, {secs}s left"),
        Some(secs) => format!("Muted, {} min left", secs.div_ceil(60)),
    })
}

/// A part's state as the daemon words it, then what it is doing or why it
/// failed, if it says: `off`, `starting: loading the models`.
pub fn part_word(part: &PartStatus) -> String {
    match &part.detail {
        Some(detail) => format!("{}: {detail}", part.state.word()),
        None => part.state.word().to_string(),
    }
}

/// The Listen tab's rows under its Daemon row: listen's, as `voice
/// status` lists them, without their indent; `None` when the daemon does
/// not answer or listen is off.
pub fn listen_daemon(daemon: Option<&DaemonStatus>) -> Option<Vec<String>> {
    let listen = &daemon?.listen;
    if listen.state == PartState::Off {
        return None;
    }
    let rows = crate::status::listen_lines(listen).into_iter();
    Some(rows.map(|row| row.trim_start().to_string()).collect())
}

/// Whether a required model is cached.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelRow {
    pub label: String,
    pub present: bool,
}

/// Every model `voice` needs to speak, and whether each is cached in
/// `dir`; every row reads missing without a cache directory.
pub fn model_rows(voice: &Voice, dir: Option<&Path>) -> Vec<ModelRow> {
    models::required(voice)
        .into_iter()
        .map(|model| ModelRow {
            label: model_label(&model, voice),
            present: dir.is_some_and(|dir| dir.join(model.file.as_ref()).is_file()),
        })
        .collect()
}

/// `kokoro` by its own name, capitalised; the voice file named for the
/// voice it is.
fn model_label(model: &ModelFile, voice: &Voice) -> String {
    match model.name {
        "voice" => format!("Voice ({})", voice.name()),
        name => {
            let mut chars = name.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => name.to_string(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use say::voices;

    fn parse(body: &str) -> Option<Info> {
        serde_json::from_str(body).ok()
    }

    fn health_json(overrides: &str) -> String {
        format!(
            r#"{{
                "name": "voice",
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
    fn parse_reads_each_connected_agent() {
        let body = r#"{
            "pid": 1, "version": "1", "state": "speaking", "speaking": true,
            "muted": true,
            "agents": [
                {"name": "claude-code", "voice": "am_fenrir", "project": "~/code/psst"},
                {"name": "codex", "voice": "bf_emma"}
            ]
        }"#;
        let info = parse(body).unwrap();
        assert_eq!(
            info.agents,
            vec![
                AgentRow {
                    name: "claude-code".into(),
                    project: Some("~/code/psst".into()),
                    voice: "am_fenrir".into(),
                },
                AgentRow {
                    name: "codex".into(),
                    project: None,
                    voice: "bf_emma".into(),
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

    #[test]
    fn health_reads_startup_s_download_progress_as_starting() {
        let body = r#"{
            "name": "voice", "version": "0.1.0", "pid": 1, "state": "starting",
            "downloading": {"model": "kokoro", "done": 123, "total": 456}
        }"#;
        assert_eq!(
            health(body),
            Health::Starting(Some(Downloading {
                model: "kokoro".into(),
                done: 123,
                total: Some(456),
            }))
        );
    }

    #[test]
    fn health_reads_startup_loading_with_nothing_downloading_as_starting() {
        let body = r#"{"name": "voice", "version": "0.1.0", "pid": 1, "state": "starting"}"#;
        assert_eq!(health(body), Health::Starting(None));
    }

    #[test]
    fn health_reads_a_download_with_no_known_total_as_starting() {
        let body = r#"{
            "name": "voice", "version": "0.1.0", "pid": 1, "state": "starting",
            "downloading": {"model": "kokoro", "done": 10}
        }"#;
        assert_eq!(
            health(body),
            Health::Starting(Some(Downloading {
                model: "kokoro".into(),
                done: 10,
                total: None,
            }))
        );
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

    #[test]
    fn mute_label_is_none_unless_muted() {
        assert_eq!(mute_label(false, None), None);
        assert_eq!(mute_label(false, Some(30)), None, "ignored while not muted");
    }

    #[test]
    fn mute_label_with_no_timer_just_says_muted() {
        assert_eq!(mute_label(true, None), Some("Muted".to_string()));
    }

    #[test]
    fn mute_label_under_a_minute_is_in_seconds() {
        assert_eq!(
            mute_label(true, Some(1)),
            Some("Muted, 1s left".to_string())
        );
        assert_eq!(
            mute_label(true, Some(45)),
            Some("Muted, 45s left".to_string())
        );
    }

    #[test]
    fn mute_label_a_minute_or_more_rounds_up_to_whole_minutes() {
        assert_eq!(
            mute_label(true, Some(60)),
            Some("Muted, 1 min left".to_string())
        );
        assert_eq!(
            mute_label(true, Some(61)),
            Some("Muted, 2 min left".to_string())
        );
        assert_eq!(
            mute_label(true, Some(1500)),
            Some("Muted, 25 min left".to_string())
        );
    }

    #[test]
    fn a_part_reads_as_its_state_then_what_it_is_doing() {
        assert_eq!(part_word(&PartStatus::default()), "off");
        let starting = PartStatus {
            state: PartState::Starting,
            detail: Some("loading the models".into()),
            ..PartStatus::default()
        };
        assert_eq!(part_word(&starting), "starting: loading the models");
    }

    /// The daemon answering with listen as given.
    fn with_listen(listen: PartStatus) -> DaemonStatus {
        DaemonStatus {
            version: "0.1.0".into(),
            pid: 4242,
            say: PartStatus::default(),
            listen,
        }
    }

    /// The Listen tab's own rows sit under its Daemon row: `voice
    /// status`'s, without their indent.
    #[test]
    fn the_listen_tab_lists_listen_s_rows_unless_listen_is_off() {
        assert_eq!(listen_daemon(None), None, "no daemon");
        let off = with_listen(PartStatus::default());
        assert_eq!(listen_daemon(Some(&off)), None);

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
                "recogniser  Core ML",
                "dictations  3",
                "last error  the key is not watched"
            ]
        );
    }

    fn heart() -> &'static Voice {
        voices::find("af_heart").unwrap()
    }

    #[test]
    fn without_a_cache_directory_every_model_reads_missing() {
        let rows = model_rows(heart(), None);
        assert_eq!(rows.len(), 2, "kokoro, voice");
        assert!(rows.iter().all(|r| !r.present), "{rows:?}");
        assert_eq!(rows[0].label, "Kokoro");
        assert_eq!(rows[1].label, "Voice (Heart)");
    }

    #[test]
    fn a_model_reads_present_once_its_file_is_in_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let required = models::required(heart());
        std::fs::write(dir.path().join(required[0].file.as_ref()), b"x").unwrap();

        let rows = model_rows(heart(), Some(dir.path()));
        assert!(rows[0].present, "kokoro is there");
        assert!(!rows[1].present, "the voice is not");
    }
}
