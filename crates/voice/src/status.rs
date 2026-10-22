//! What `voice status` says: each part, running or not, and of say what
//! `psst status` read from `/health`: state and version, muted, each
//! agent by name, voice and project, and the config file.

use serde_json::Value;

/// Both parts, say first: `say`'s `/health` once it answers, and
/// listen's status reply, as its socket gives it; `None` for a part that
/// is not running.
pub fn summary(say: Option<&Value>, listen: Option<&str>) -> String {
    let mut lines = say_lines(say);
    lines.extend(listen_lines(listen));
    lines.join("\n")
}

/// As `summary`, with say's port held by something that is not say.
pub fn held(port: u16, listen: Option<&str>) -> String {
    let mut lines = vec![format!("say: port {port} is held by another service")];
    lines.extend(listen_lines(listen));
    lines.join("\n")
}

/// say's lines: not running; starting, with what it is doing; or
/// running, with `psst status`'s summary indented under it.
fn say_lines(health: Option<&Value>) -> Vec<String> {
    let Some(health) = health else {
        return vec!["say: not running".to_string()];
    };
    if let Some(doing) = say::mcp::starting(health) {
        return vec![format!("say: starting (pid {}): {doing}", health["pid"])];
    }
    let mut lines = vec![format!(
        "say: running, v{}, pid {}",
        health["version"].as_str().unwrap_or("?"),
        health["pid"]
    )];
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
    lines.extend(body.into_iter().map(|line| format!("  {line}")));
    lines
}

/// listen's lines: not running, or running with the rest of its reply,
/// each line indented as the daemon writes it.
fn listen_lines(reply: Option<&str>) -> Vec<String> {
    let Some(reply) = reply else {
        return vec!["listen: not running".to_string()];
    };
    let mut lines = vec!["listen: running".to_string()];
    lines.extend(reply.lines().skip(1).map(str::to_string));
    lines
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

    #[test]
    fn a_stopped_part_says_so() {
        assert_eq!(summary(None, None), "say: not running\nlisten: not running");
        assert_eq!(
            summary(None, Some("listen running")),
            "say: not running\nlisten: running"
        );
    }

    #[test]
    fn a_running_say_reads_as_psst_status_did() {
        let health = idle();
        assert_eq!(
            summary(Some(&health), Some("listen running\n  recogniser  Core ML")),
            "say: running, v0.1.0, pid 4242\n  State: idle\n  Not muted\n  Agents:\n    none connected\n  Config: /Users/x/.config/voice/config.toml\n\
             listen: running\n  recogniser  Core ML"
        );
    }

    #[test]
    fn summary_reads_an_idle_daemon_with_nothing_connected() {
        let health = idle();
        assert_eq!(
            summary(Some(&health), None),
            "say: running, v0.1.0, pid 4242\n\
             \x20\x20State: idle\n\
             \x20\x20Not muted\n\
             \x20\x20Agents:\n\
             \x20\x20\x20\x20none connected\n\
             \x20\x20Config: /Users/x/.config/voice/config.toml\n\
             listen: not running"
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
            summary(Some(&health), None),
            "say: running, v0.1.0, pid 1\n\
             \x20\x20State: speaking\n\
             \x20\x20Muted, 25 min left\n\
             \x20\x20Agents:\n\
             \x20\x20\x20\x20claude-code — Fenrir in ~/code/psst\n\
             \x20\x20\x20\x20codex — Emma\n\
             \x20\x20Config: none\n\
             listen: not running"
        );
    }

    #[test]
    fn a_say_still_starting_says_how_far_it_has_got() {
        let health = serde_json::json!({
            "name": "voice",
            "version": "0.1.0",
            "pid": 7,
            "state": "starting",
            "downloading": { "model": "kokoro", "done": 100u64 << 20, "total": 310u64 << 20 },
        });
        assert_eq!(
            summary(Some(&health), None),
            "say: starting (pid 7): downloading the kokoro model, 100 of 310 MB\n\
             listen: not running"
        );
    }

    #[test]
    fn a_port_held_by_another_service_is_never_a_running_say() {
        assert_eq!(
            held(8642, Some("listen running\n  key  Right Command")),
            "say: port 8642 is held by another service\n\
             listen: running\n\
             \x20\x20key  Right Command"
        );
    }
}
