//! What `voice status` says: the daemon, running or not, then each part
//! as the daemon reports it, and of say on what `psst status` read from
//! `/health`: state, muted, each agent by name, voice and project, and
//! the config file.

use crate::daemon::protocol::{DaemonStatus, PartState, PartStatus};
use say::mcp::Probe;
use serde_json::Value;

/// The daemon and both parts, say first: `daemon` as its socket answers,
/// `None` when nothing does, and `say` what answers on say's port.
pub fn summary(daemon: Option<&DaemonStatus>, say: &Probe) -> String {
    let mut lines = vec![match daemon {
        Some(daemon) => format!("voice: running, v{}, pid {}", daemon.version, daemon.pid),
        None => "voice: not running; `voice start` starts it".to_string(),
    }];
    lines.extend(say_lines(daemon.map(|daemon| &daemon.say), say));
    match daemon {
        Some(daemon) => {
            lines.push(word("listen", &daemon.listen));
            lines.extend(listen_lines(&daemon.listen));
        }
        None => lines.push("listen: off".to_string()),
    }
    lines.join("\n")
}

/// listen's rows under `listen: on`, indented: the recogniser, the key,
/// what it is doing, how many dictations, and the last error if any.
/// None for a listen that is not on.
pub fn listen_lines(listen: &PartStatus) -> Vec<String> {
    let mut rows = Vec::new();
    if let Some(recogniser) = &listen.recogniser {
        rows.push(format!("recogniser  {recogniser}"));
    }
    if let Some(key) = &listen.key {
        rows.push(format!("key         {key}"));
    }
    if let Some(recording) = listen.recording {
        let now = if recording { "recording" } else { "idle" };
        rows.push(format!("now         {now}"));
    }
    if let Some(dictations) = listen.dictations {
        rows.push(format!("dictations  {dictations}"));
    }
    if let Some(error) = &listen.last_error {
        rows.push(format!("last error  {error}"));
    }
    rows.into_iter().map(|row| format!("  {row}")).collect()
}

/// `{name}: {state}`, and its detail after another colon if it has one.
fn word(name: &str, part: &PartStatus) -> String {
    match &part.detail {
        Some(detail) => format!("{name}: {}: {detail}", part.state.word()),
        None => format!("{name}: {}", part.state.word()),
    }
}

/// say's lines: the daemon's word for it when the daemon answers, else
/// what its port says; on, with `psst status`'s summary indented under it
/// when `/health` answers.
fn say_lines(daemon: Option<&PartStatus>, probe: &Probe) -> Vec<String> {
    let health = match probe {
        Probe::Running(health) => Some(health),
        Probe::Free | Probe::Foreign => None,
    };
    if let Some(part) = daemon {
        let mut lines = vec![word("say", part)];
        if part.state == PartState::On
            && let Some(health) = health
        {
            lines.extend(health_lines(health));
        }
        return lines;
    }
    match probe {
        Probe::Free => vec!["say: off".to_string()],
        Probe::Foreign => vec![format!(
            "say: port {} is held by another service",
            common::port()
        )],
        Probe::Running(health) => match say::mcp::starting(health) {
            Some(doing) => vec![format!("say: starting: {doing}")],
            None => {
                let mut lines = vec!["say: on".to_string()];
                lines.extend(health_lines(health));
                lines
            }
        },
    }
}

/// `/health` as `psst status` summarised it, indented.
fn health_lines(health: &Value) -> Vec<String> {
    let mut body = vec![
        format!("State: {}", state_word(health)),
        mute_line(health),
        "Agents:".to_string(),
    ];
    body.extend(agent_lines(health));
    body.push(format!(
        "Config: {}",
        health["config"].as_str().unwrap_or("none")
    ));
    body.into_iter().map(|line| format!("  {line}")).collect()
}

/// "State": "speaking" while anything is queued or playing, else "idle".
fn state_word(health: &Value) -> &str {
    health["state"].as_str().unwrap_or("unknown")
}

/// "Muted" (with how long is left, if timed) or "Not muted", the same
/// words `voice config`'s Status tab uses.
fn mute_line(health: &Value) -> String {
    let muted = health["muted"].as_bool().unwrap_or(false);
    let unmute_in_secs = health["unmute_in_secs"].as_u64();
    crate::tui::status::mute_label(muted, unmute_in_secs).unwrap_or_else(|| "Not muted".into())
}

/// Each connected agent, indented, by name, voice and project directory
/// if any; "none connected" alone when there are none.
fn agent_lines(health: &Value) -> Vec<String> {
    let agents = health["agents"].as_array().cloned().unwrap_or_default();
    if agents.is_empty() {
        return vec!["  none connected".to_string()];
    }
    agents
        .iter()
        .map(|a| {
            let name = a["name"].as_str().unwrap_or("?");
            let voice_id = a["voice"].as_str().unwrap_or("?");
            let voice = say::voices::find(voice_id)
                .map(|v| v.name())
                .unwrap_or_else(|| voice_id.to_string());
            match a["project"].as_str() {
                Some(dir) => format!("  {name} — {voice} in {dir}"),
                None => format!("  {name} — {voice}"),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An idle daemon with nothing connected, as `/health` reports one.
    fn idle() -> Value {
        serde_json::json!({
            "name": "voice",
            "version": "0.1.0",
            "pid": 4242,
            "state": "idle",
            "speaking": false,
            "muted": false,
            "voice": "bf_emma",
            "speed": 1.0,
            "vocabulary_terms": 3,
            "vocabulary_pronunciations": 1,
            "config": "/Users/x/.config/voice/config.toml",
            "hosts": [],
            "agents": [],
        })
    }

    /// A daemon with listen on and idle, three dictations in.
    fn running(say: PartStatus) -> DaemonStatus {
        DaemonStatus {
            version: "0.1.0".into(),
            pid: 4242,
            say,
            listen: PartStatus {
                state: PartState::On,
                recogniser: Some("Core ML".into()),
                key: Some("right-command".into()),
                recording: Some(false),
                dictations: Some(3),
                ..PartStatus::default()
            },
        }
    }

    fn part(state: PartState, detail: &str) -> PartStatus {
        PartStatus {
            state,
            detail: Some(detail.into()),
            ..PartStatus::default()
        }
    }

    #[test]
    fn a_stopped_daemon_says_so() {
        assert_eq!(
            summary(None, &Probe::Free),
            "voice: not running; `voice start` starts it\nsay: off\nlisten: off"
        );
    }

    #[test]
    fn a_running_daemon_lists_both_parts() {
        let on = PartStatus {
            state: PartState::On,
            ..PartStatus::default()
        };
        assert_eq!(
            summary(Some(&running(on.clone())), &Probe::Running(idle())),
            "voice: running, v0.1.0, pid 4242\n\
             say: on\n\
             \x20\x20State: idle\n\
             \x20\x20Not muted\n\
             \x20\x20Agents:\n\
             \x20\x20\x20\x20none connected\n\
             \x20\x20Config: /Users/x/.config/voice/config.toml\n\
             listen: on\n\
             \x20\x20recogniser  Core ML\n\
             \x20\x20key         right-command\n\
             \x20\x20now         idle\n\
             \x20\x20dictations  3"
        );

        let mut daemon = running(PartStatus::default());
        daemon.listen.recording = Some(true);
        daemon.listen.last_error = Some("the key is not watched".into());
        assert_eq!(
            summary(Some(&daemon), &Probe::Free),
            "voice: running, v0.1.0, pid 4242\n\
             say: off\n\
             listen: on\n\
             \x20\x20recogniser  Core ML\n\
             \x20\x20key         right-command\n\
             \x20\x20now         recording\n\
             \x20\x20dictations  3\n\
             \x20\x20last error  the key is not watched"
        );
        assert_eq!(listen_lines(&PartStatus::default()), Vec::<String>::new());
    }

    #[test]
    fn a_say_the_daemon_is_starting_says_how_far() {
        let starting = part(
            PartState::Starting,
            "downloading the kokoro model, 100 of 310 MB",
        );
        let mut daemon = running(starting);
        daemon.listen = PartStatus::default();
        let health = serde_json::json!({
            "name": "voice",
            "version": "0.1.0",
            "pid": 4242,
            "state": "starting",
            "downloading": { "model": "kokoro", "done": 100u64 << 20, "total": 310u64 << 20 },
        });
        assert_eq!(
            summary(Some(&daemon), &Probe::Running(health)),
            "voice: running, v0.1.0, pid 4242\n\
             say: starting: downloading the kokoro model, 100 of 310 MB\n\
             listen: off"
        );
    }

    #[test]
    fn a_failed_part_says_why() {
        let held = "port 8642 is held by another service; stop it first";
        let daemon = DaemonStatus {
            listen: part(PartState::Failed, "listen panicked: boom"),
            ..running(part(PartState::Failed, held))
        };
        assert_eq!(
            summary(Some(&daemon), &Probe::Foreign),
            format!(
                "voice: running, v0.1.0, pid 4242\n\
                 say: failed: {held}\n\
                 listen: failed: listen panicked: boom"
            )
        );
    }

    #[test]
    fn a_port_held_by_another_service_is_never_a_running_say() {
        assert_eq!(
            summary(None, &Probe::Foreign),
            format!(
                "voice: not running; `voice start` starts it\n\
                 say: port {} is held by another service\n\
                 listen: off",
                common::port()
            )
        );
    }

    #[test]
    fn without_the_daemon_the_port_speaks_for_say() {
        assert_eq!(
            summary(None, &Probe::Running(idle())),
            "voice: not running; `voice start` starts it\n\
             say: on\n\
             \x20\x20State: idle\n\
             \x20\x20Not muted\n\
             \x20\x20Agents:\n\
             \x20\x20\x20\x20none connected\n\
             \x20\x20Config: /Users/x/.config/voice/config.toml\n\
             listen: off"
        );
        let health = serde_json::json!({
            "state": "starting",
            "downloading": { "model": "kokoro", "done": 100u64 << 20, "total": 310u64 << 20 },
        });
        assert_eq!(
            summary(None, &Probe::Running(health)),
            "voice: not running; `voice start` starts it\n\
             say: starting: downloading the kokoro model, 100 of 310 MB\n\
             listen: off"
        );
    }

    #[test]
    fn summary_reads_speaking_muted_and_connected_agents() {
        let health = serde_json::json!({
            "version": "0.1.0",
            "pid": 1,
            "state": "speaking",
            "speaking": true,
            "muted": true,
            "unmute_in_secs": 1500,
            "config": null,
            "agents": [
                {"name": "claude-code", "voice": "am_fenrir", "project": "~/code/psst"},
                {"name": "codex", "voice": "bf_emma"},
            ],
        });
        assert_eq!(
            summary(None, &Probe::Running(health)),
            "voice: not running; `voice start` starts it\n\
             say: on\n\
             \x20\x20State: speaking\n\
             \x20\x20Muted, 25 min left\n\
             \x20\x20Agents:\n\
             \x20\x20\x20\x20claude-code — Fenrir in ~/code/psst\n\
             \x20\x20\x20\x20codex — Emma\n\
             \x20\x20Config: none\n\
             listen: off"
        );
    }
}
