//! What `callbox status` says: callbox, running or not, with speech (say)
//! under it as the daemon reports it, and of speech on what `psst status`
//! read from `/health`: state, muted, each agent by name, voice and
//! project, and the config file; then dictation (listen). The words the
//! settings screen shares with it are here too: `part_word`,
//! `listen_word`, `listen_lines` and `mute_label`.

use crate::daemon::protocol::{DaemonStatus, PartState, PartStatus};
use say::mcp::{self, Probe};
use serde_json::Value;
use std::time::{Duration, UNIX_EPOCH};

/// callbox and speech, then dictation: `daemon` as its socket answers,
/// `None` when nothing does, and `say` what answers on speech's port.
pub fn summary(daemon: Option<&DaemonStatus>, say: &Probe) -> String {
    let mut lines = match daemon {
        Some(daemon) => callbox_lines(daemon, say),
        None => stopped_lines(say),
    };
    match daemon {
        Some(daemon) => {
            lines.push(format!("dictation: {}", listen_word(&daemon.listen)));
            lines.extend(listen_lines(&daemon.listen));
        }
        None => lines.push("dictation: off".to_string()),
    }
    lines.join("\n")
}

/// dictation's state as `callbox status` words it: one waiting for a grant
/// is on, saying which and how to give it; any other, as `part_word` has
/// it.
pub fn listen_word(listen: &PartStatus) -> String {
    match waiting_for(listen) {
        Some(missing) => format!(
            "on, waiting for {missing}; `callbox dictation on` asks for {}",
            pronoun(missing)
        ),
        None => part_word(listen),
    }
}

/// What listen waits for, from its detail, when it waits for a grant:
/// `Accessibility`, `the Microphone and Accessibility`.
pub fn waiting_for(listen: &PartStatus) -> Option<&str> {
    if listen.state != PartState::Waiting {
        return None;
    }
    listen.detail.as_deref()?.strip_prefix("waiting for ")
}

/// What stands for `missing` after it is named: `them` for both grants,
/// `it` for one.
pub fn pronoun(missing: &str) -> &'static str {
    if missing.contains(" and ") {
        "them"
    } else {
        "it"
    }
}

/// A part's state as the daemon words it, then what it is doing or why it
/// failed, if it says: `off`, `starting: loading the models`.
pub fn part_word(part: &PartStatus) -> String {
    match &part.detail {
        Some(detail) => format!("{}: {detail}", part.state.word()),
        None => part.state.word().to_string(),
    }
}

/// dictation's rows under `dictation: on`, indented: the recogniser, the key,
/// blocked while secure input lasts, what it is doing, live mode if on, how
/// many dictations, and the last error if any.
/// None for a listen that is not on.
pub fn listen_lines(listen: &PartStatus) -> Vec<String> {
    let mut rows = Vec::new();
    if let Some(recogniser) = &listen.recogniser {
        rows.push(format!("recogniser  {recogniser}"));
    }
    if let Some(key) = &listen.key {
        match &listen.secure_input {
            Some(held) => rows.push(format!("key         {key}, blocked: {held}")),
            None => rows.push(format!("key         {key}")),
        }
    }
    if let Some(recording) = listen.recording {
        let now = if recording { "recording" } else { "idle" };
        rows.push(format!("now         {now}"));
    }
    if listen.live == Some(true) {
        rows.push("live mode   on: each turn said is sent".to_string());
    }
    if let Some(dictations) = listen.dictations {
        rows.push(format!("dictations  {dictations}"));
    }
    if let Some(error) = &listen.last_error {
        rows.push(format!("last error  {error}"));
    }
    rows.into_iter().map(|row| format!("  {row}")).collect()
}

/// "Muted", "Muted, `<n>` left", "Muted until `<until>`" or "Quiet hours
/// until `<until>`", for `callbox status`, and beside the settings screen's
/// title and in its State row; `None` when not muted. A mute until a time
/// of day shows the time, as `clock` reads it, and so do quiet hours,
/// named when `quiet`, as they are what mutes; a span, under a minute
/// left in seconds, else rounded up to whole minutes; a mute with no
/// timer at all, with neither.
pub fn mute_label(
    muted: bool,
    quiet: bool,
    unmute_in_secs: Option<u64>,
    until: Option<&str>,
) -> Option<String> {
    if !muted {
        return None;
    }
    Some(match (until, unmute_in_secs) {
        (Some(until), _) if quiet => format!("Quiet hours until {until}"),
        (Some(until), _) => format!("Muted until {until}"),
        (None, None) => "Muted".to_string(),
        (None, Some(secs)) if secs < 60 => format!("Muted, {secs}s left"),
        (None, Some(secs)) => format!("Muted, {} min left", secs.div_ceil(60)),
    })
}

/// `/health`'s `unmute_at`, the end of a mute until a time of day in
/// seconds since 1970, as the local clock reads it: `07:00`.
pub fn clock(unmute_at: Option<u64>) -> Option<String> {
    let end = UNIX_EPOCH.checked_add(Duration::from_secs(unmute_at?))?;
    Some(say::mute::clock(end))
}

/// callbox running, and speech under it: starting, with what it is doing,
/// in callbox's own line; on, with `psst status`'s summary indented when
/// `/health` answers; failed, with why; or off, in a run of dictation
/// alone.
fn callbox_lines(daemon: &DaemonStatus, probe: &Probe) -> Vec<String> {
    let say = &daemon.say;
    if say.state == PartState::Starting {
        let doing = say.detail.as_deref().map(|doing| format!(": {doing}"));
        let doing = doing.unwrap_or_default();
        return vec![format!("callbox: starting, pid {}{doing}", daemon.pid)];
    }
    let mut lines = vec![format!(
        "callbox: running, v{}, pid {}",
        daemon.version, daemon.pid
    )];
    match (say.state, probe) {
        (PartState::On, Probe::Running(health)) => lines.extend(health_lines(health)),
        (PartState::On, Probe::Free | Probe::Foreign) => {}
        _ => lines.push(format!("  speech: {}", part_word(say))),
    }
    lines
}

/// callbox not running, and what holds speech's port meanwhile, if
/// anything: another service, which `callbox start` would be refused over,
/// or speech outside callbox, by its pid and, while it starts, what it is
/// doing.
fn stopped_lines(probe: &Probe) -> Vec<String> {
    let mut lines = vec!["callbox: not running; `callbox start` starts it".to_string()];
    let port = common::port();
    match probe {
        Probe::Free => {}
        Probe::Foreign => lines.push(format!(
            "port {port} is held by another service; stop it before callbox start"
        )),
        Probe::Running(health) => {
            let doing = mcp::starting(health).map(|doing| format!(": {doing}"));
            lines.push(format!(
                "speech answers on port {port} (pid {}) outside callbox{}",
                health["pid"],
                doing.unwrap_or_default()
            ));
        }
    }
    lines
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

/// "Muted" (with how long is left, or until when, if timed) or "Not
/// muted", the same words `callbox config`'s Status tab uses.
fn mute_line(health: &Value) -> String {
    let muted = health["muted"].as_bool().unwrap_or(false);
    let unmute_in_secs = health["unmute_in_secs"].as_u64();
    let until = clock(health["unmute_at"].as_u64());
    let quiet = health["quiet_hours"].as_bool().unwrap_or(false);
    mute_label(muted, quiet, unmute_in_secs, until.as_deref()).unwrap_or_else(|| "Not muted".into())
}

/// Each connected agent, indented, by name and the label it gives itself,
/// if any, voice and project directory if any; "none connected" alone
/// when there are none.
fn agent_lines(health: &Value) -> Vec<String> {
    let agents = health["agents"].as_array().cloned().unwrap_or_default();
    if agents.is_empty() {
        return vec!["  none connected".to_string()];
    }
    agents
        .iter()
        .map(|a| {
            let mut name = a["name"].as_str().unwrap_or("?").to_string();
            if let Some(label) = a["label"].as_str() {
                name += &format!(" ({label})");
            }
            let voice_id = a["voice"].as_str().unwrap_or("?");
            let voice = say::voices::find(voice_id)
                .map(|v| v.name.to_string())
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

    /// An idle say with nothing connected, as `/health` reports one.
    fn idle() -> Value {
        serde_json::json!({
            "name": "callbox",
            "version": "0.1.0",
            "pid": 4242,
            "state": "idle",
            "speaking": false,
            "muted": false,
            "voice": "charles",
            "vocabulary_terms": 3,
            "vocabulary_pronunciations": 1,
            "config": "/Users/x/.config/callbox/config.toml",
            "hosts": [],
            "agents": [],
        })
    }

    /// A say still downloading its model, as `/health` reports one.
    fn downloading() -> Value {
        serde_json::json!({
            "name": "callbox",
            "version": "0.1.0",
            "pid": 4242,
            "state": "starting",
            "downloading": { "model": "Pocket TTS, English", "done": 100u64 << 20, "total": 310u64 << 20 },
        })
    }

    /// callbox running with `say` and `listen` as given.
    fn running(say: PartStatus, listen: PartStatus) -> DaemonStatus {
        DaemonStatus {
            version: "0.1.0".into(),
            pid: 4242,
            say,
            listen,
            grants: None,
        }
    }

    fn part(state: PartState, detail: Option<&str>) -> PartStatus {
        PartStatus {
            state,
            detail: detail.map(str::to_string),
            ..PartStatus::default()
        }
    }

    /// listen on and idle, three dictations in.
    fn listening() -> PartStatus {
        PartStatus {
            state: PartState::On,
            recogniser: Some("Core ML".into()),
            key: Some("right-command".into()),
            recording: Some(false),
            dictations: Some(3),
            ..PartStatus::default()
        }
    }

    #[test]
    fn a_running_callbox_lists_say_s_health_under_it() {
        let daemon = running(part(PartState::On, None), PartStatus::default());
        assert_eq!(
            summary(Some(&daemon), &Probe::Running(idle())),
            "callbox: running, v0.1.0, pid 4242\n\
             \x20\x20State: idle\n\
             \x20\x20Not muted\n\
             \x20\x20Agents:\n\
             \x20\x20\x20\x20none connected\n\
             \x20\x20Config: /Users/x/.config/callbox/config.toml\n\
             dictation: off"
        );
    }

    #[test]
    fn listen_on_lists_its_rows_under_it() {
        let mut daemon = running(part(PartState::On, None), listening());
        daemon.listen.recording = Some(true);
        daemon.listen.last_error = Some("the key is not watched".into());
        // say on, its `/health` not answering yet.
        assert_eq!(
            summary(Some(&daemon), &Probe::Free),
            "callbox: running, v0.1.0, pid 4242\n\
             dictation: on\n\
             \x20\x20recogniser  Core ML\n\
             \x20\x20key         right-command\n\
             \x20\x20now         recording\n\
             \x20\x20dictations  3\n\
             \x20\x20last error  the key is not watched"
        );
        assert_eq!(listen_lines(&PartStatus::default()), Vec::<String>::new());
    }

    /// While secure input lasts the key starts nothing, and its row says
    /// so, and who holds it.
    #[test]
    fn the_key_says_when_secure_input_blocks_it() {
        let mut listen = listening();
        listen.secure_input = Some("iTerm2 has Secure Keyboard Entry on".into());
        assert_eq!(
            listen_lines(&listen)[1],
            "  key         right-command, blocked: iTerm2 has Secure Keyboard Entry on"
        );
    }

    /// Live mode, when on, says so under what dictation is doing.
    #[test]
    fn live_mode_is_listed_when_on() {
        let mut listen = listening();
        listen.live = Some(false);
        assert!(!listen_lines(&listen).iter().any(|row| row.contains("live")));
        listen.live = Some(true);
        assert_eq!(
            listen_lines(&listen),
            [
                "  recogniser  Core ML",
                "  key         right-command",
                "  now         idle",
                "  live mode   on: each turn said is sent",
                "  dictations  3",
            ]
        );
    }

    /// listen waiting for a grant is on, as saved, and says which grant,
    /// and how to give it.
    #[test]
    fn a_listen_waiting_for_a_grant_says_which() {
        let waiting = |detail| {
            running(
                part(PartState::On, None),
                part(PartState::Waiting, Some(detail)),
            )
        };
        assert_eq!(
            summary(Some(&waiting("waiting for Accessibility")), &Probe::Free),
            "callbox: running, v0.1.0, pid 4242\n\
             dictation: on, waiting for Accessibility; `callbox dictation on` asks for it"
        );
        let both = waiting("waiting for the Microphone and Accessibility");
        assert_eq!(
            listen_word(&both.listen),
            "on, waiting for the Microphone and Accessibility; `callbox dictation on` asks for them"
        );
        assert_eq!(listen_word(&part(PartState::Off, None)), "off");
    }

    #[test]
    fn a_starting_callbox_says_how_far_say_has_got() {
        let starting = part(
            PartState::Starting,
            Some("downloading Pocket TTS, English (100 of 310 MB)"),
        );
        let daemon = running(starting, PartStatus::default());
        assert_eq!(
            summary(Some(&daemon), &Probe::Running(downloading())),
            "callbox: starting, pid 4242: downloading Pocket TTS, English (100 of 310 MB)\n\
             dictation: off"
        );
    }

    #[test]
    fn a_say_that_failed_says_why_under_callbox() {
        let held = "port 2255 is held by another service; stop it first";
        let daemon = running(
            part(PartState::Failed, Some(held)),
            part(PartState::Failed, Some("dictation panicked: boom")),
        );
        assert_eq!(
            summary(Some(&daemon), &Probe::Foreign),
            format!(
                "callbox: running, v0.1.0, pid 4242\n\
                 \x20\x20speech: failed: {held}\n\
                 dictation: failed: dictation panicked: boom"
            )
        );
    }

    /// A `callbox run dictation` developer run has no speech.
    #[test]
    fn a_run_of_dictation_alone_has_speech_off() {
        let daemon = running(PartStatus::default(), part(PartState::On, None));
        assert_eq!(
            summary(Some(&daemon), &Probe::Free),
            "callbox: running, v0.1.0, pid 4242\n\
             \x20\x20speech: off\n\
             dictation: on"
        );
    }

    #[test]
    fn a_stopped_callbox_says_so() {
        assert_eq!(
            summary(None, &Probe::Free),
            "callbox: not running; `callbox start` starts it\ndictation: off"
        );
    }

    #[test]
    fn a_port_held_by_another_service_is_named_while_callbox_is_stopped() {
        assert_eq!(
            summary(None, &Probe::Foreign),
            format!(
                "callbox: not running; `callbox start` starts it\n\
                 port {} is held by another service; stop it before callbox start\n\
                 dictation: off",
                common::port()
            )
        );
    }

    /// Speech on the port with no callbox answering, such as a `callbox run
    /// speech --serve-only` or another home's: named by its port and pid, and
    /// what it is doing while it starts.
    #[test]
    fn a_say_outside_callbox_is_named_by_its_port_and_pid() {
        let port = common::port();
        assert_eq!(
            summary(None, &Probe::Running(idle())),
            format!(
                "callbox: not running; `callbox start` starts it\n\
                 speech answers on port {port} (pid 4242) outside callbox\n\
                 dictation: off"
            )
        );
        assert_eq!(
            summary(None, &Probe::Running(downloading())),
            format!(
                "callbox: not running; `callbox start` starts it\n\
                 speech answers on port {port} (pid 4242) outside callbox: downloading Pocket TTS, English (100 of 310 MB)\n\
                 dictation: off"
            )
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
                {"name": "claude-code", "voice": "michael", "project": "~/code/psst"},
                {"name": "codex", "voice": "charles"},
                {"name": "claude-code", "voice": "charles", "project": null, "label": "rig/t3"},
            ],
        });
        let daemon = running(part(PartState::On, None), PartStatus::default());
        assert_eq!(
            summary(Some(&daemon), &Probe::Running(health)),
            "callbox: running, v0.1.0, pid 4242\n\
             \x20\x20State: speaking\n\
             \x20\x20Muted, 25 min left\n\
             \x20\x20Agents:\n\
             \x20\x20\x20\x20claude-code — Michael in ~/code/psst\n\
             \x20\x20\x20\x20codex — Charles\n\
             \x20\x20\x20\x20claude-code (rig/t3) — Charles\n\
             \x20\x20Config: none\n\
             dictation: off"
        );
    }

    #[test]
    fn a_part_reads_as_its_state_then_what_it_is_doing() {
        assert_eq!(part_word(&PartStatus::default()), "off");
        let starting = part(PartState::Starting, Some("loading the models"));
        assert_eq!(part_word(&starting), "starting: loading the models");
    }

    #[test]
    fn mute_label_until_a_time_names_the_time() {
        assert_eq!(
            mute_label(true, false, Some(32_400), Some("07:00")),
            Some("Muted until 07:00".to_string())
        );
        assert_eq!(mute_label(false, false, Some(32_400), Some("07:00")), None);
    }

    #[test]
    fn mute_label_names_quiet_hours_while_they_are_what_mutes() {
        assert_eq!(
            mute_label(true, true, Some(32_400), Some("07:00")),
            Some("Quiet hours until 07:00".to_string())
        );
        assert_eq!(mute_label(false, true, Some(32_400), Some("07:00")), None);
        let health = serde_json::json!({
            "muted": true, "quiet_hours": true,
            "unmute_in_secs": 60, "unmute_at": 1_793_163_600,
        });
        let line = mute_line(&health);
        assert!(line.starts_with("Quiet hours until "), "{line}");
    }

    #[test]
    fn mute_label_is_none_unless_muted() {
        assert_eq!(mute_label(false, false, None, None), None);
        assert_eq!(
            mute_label(false, false, Some(30), None),
            None,
            "ignored while not muted"
        );
    }

    #[test]
    fn mute_label_with_no_timer_just_says_muted() {
        assert_eq!(
            mute_label(true, false, None, None),
            Some("Muted".to_string())
        );
    }

    #[test]
    fn mute_label_under_a_minute_is_in_seconds() {
        assert_eq!(
            mute_label(true, false, Some(1), None),
            Some("Muted, 1s left".to_string())
        );
        assert_eq!(
            mute_label(true, false, Some(45), None),
            Some("Muted, 45s left".to_string())
        );
    }

    #[test]
    fn mute_label_a_minute_or_more_rounds_up_to_whole_minutes() {
        assert_eq!(
            mute_label(true, false, Some(60), None),
            Some("Muted, 1 min left".to_string())
        );
        assert_eq!(
            mute_label(true, false, Some(61), None),
            Some("Muted, 2 min left".to_string())
        );
        assert_eq!(
            mute_label(true, false, Some(1500), None),
            Some("Muted, 25 min left".to_string())
        );
    }
}
