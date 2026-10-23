//! `voice start` and `voice stop`: like `brew services start`, register a
//! part with the OS service manager if it isn't yet, then start it; stop
//! it, and no longer start it at login. `voice run <part>` stays the
//! thing the service manager actually execs.
//!
//! macOS registers a LaunchAgent a part (`macos`) and Windows a logon
//! task a part with Task Scheduler (`windows`), each behind its own
//! `cfg`; Linux has neither, and says where to start each part instead,
//! though `voice stop say` stops a running say there too, as `psst stop`
//! did.
//! What the two share, waiting for say, stopping it, the environment the
//! daemon is handed and the one error for two parts, is here. launchd
//! starts a daemon that crashed again; on Windows voice does, as the
//! daemon's `supervise`r.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(windows, test))]
mod windows;

use crate::part::Part;
use say::mcp::{self, Probe};
use std::ffi::OsString;
#[cfg(any(target_os = "macos", windows))]
use std::path::Path;
#[cfg(any(target_os = "macos", windows))]
use std::process::Command;
use std::time::{Duration, Instant};

/// Registers `part` with the OS if needed, then starts it.
#[cfg(target_os = "macos")]
pub async fn start(part: Part) -> anyhow::Result<()> {
    macos::start(part).await
}

/// Registers `part` with the OS if needed, then starts it.
#[cfg(windows)]
pub async fn start(part: Part) -> anyhow::Result<()> {
    windows::start(part).await
}

/// Where to start `part` instead: Linux has no service manager voice
/// registers with, and listen needs the compositor's session, where
/// Wayland's variables are.
#[cfg(not(any(target_os = "macos", windows)))]
pub async fn start(part: Part) -> anyhow::Result<()> {
    match part {
        Part::Say => {
            anyhow::bail!("starting at login is built for macOS and Windows; run `voice run say`")
        }
        Part::Listen => anyhow::bail!(
            "start listen from your compositor's session, e.g. `exec voice run listen` in sway's config"
        ),
    }
}

/// Stops `part`, and removes it from the OS's service manager, so it no
/// longer starts at login; the user's files are left alone.
#[cfg(target_os = "macos")]
pub async fn stop(part: Part) -> anyhow::Result<()> {
    macos::stop(part).await
}

/// Stops `part`, and removes it from the OS's service manager, so it no
/// longer starts at login; the user's files are left alone.
#[cfg(windows)]
pub async fn stop(part: Part) -> anyhow::Result<()> {
    windows::stop(part).await
}

/// Stops a running say, as `psst stop` did everywhere; listen runs in the
/// user's own session, so says what to stop instead.
#[cfg(not(any(target_os = "macos", windows)))]
pub async fn stop(part: Part) -> anyhow::Result<()> {
    let running =
        part == Part::Say && matches!(mcp::probe(common::port()).await, Probe::Running(_));
    match unmanaged_stop(part, running) {
        Unmanaged::ShutDown => {
            stop_say().await?;
            println!("{}", said(part, true, false));
        }
        Unmanaged::NotRunning => println!("{}", said(part, false, false)),
        Unmanaged::TheirOwn => {
            anyhow::bail!("stop the `voice run {}` you started", part.name())
        }
    }
    Ok(())
}

/// What `voice stop` does with a part no service manager runs.
#[cfg(any(not(any(target_os = "macos", windows)), test))]
#[derive(Debug, PartialEq, Eq)]
enum Unmanaged {
    /// Ask say to shut down.
    ShutDown,
    /// Report that nothing answers on say's port.
    NotRunning,
    /// Name the `voice run` the user started, to stop themselves.
    TheirOwn,
}

/// What `voice stop` does with `part` where no service manager runs it,
/// say `running` on its port or not.
#[cfg(any(not(any(target_os = "macos", windows)), test))]
fn unmanaged_stop(part: Part, running: bool) -> Unmanaged {
    match (part, running) {
        (Part::Say, true) => Unmanaged::ShutDown,
        (Part::Say, false) => Unmanaged::NotRunning,
        (Part::Listen, _) => Unmanaged::TheirOwn,
    }
}

/// Starts `part` again if the service manager runs it, so a changed
/// setting applies. Says what happened.
#[cfg(target_os = "macos")]
pub fn restart(part: Part) -> anyhow::Result<String> {
    macos::restart(part)
}

/// Starts `part` again if the service manager runs it, so a changed
/// setting applies. Says what happened.
#[cfg(windows)]
pub fn restart(part: Part) -> anyhow::Result<String> {
    windows::restart(part)
}

/// Nothing runs `part` for the user here: they restart it themselves.
#[cfg(not(any(target_os = "macos", windows)))]
pub fn restart(part: Part) -> anyhow::Result<String> {
    Ok(format!(
        "restart a running `voice run {}` to apply the change",
        part.name()
    ))
}

/// Runs `part`'s daemon and starts it again whenever it ends any way but
/// cleanly, until it does or the task that runs this is ended.
#[cfg(windows)]
pub fn supervise(part: Part) -> anyhow::Result<()> {
    windows::supervise(part)
}

/// The variables that move voice's files or say's port, from `var`, this
/// shell's environment: those set and not empty, in one order. The
/// service manager starts a daemon with none of them, so they are handed
/// to it, and it reads the config `voice config` edits and answers where
/// the commands look.
pub fn passed_on(var: impl Fn(&str) -> Option<OsString>) -> Vec<(&'static str, String)> {
    [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_RUNTIME_DIR",
        "VOICE_PORT",
    ]
    .into_iter()
    .filter_map(|name| {
        let value = var(name).filter(|value| !value.is_empty())?;
        Some((name, value.to_string_lossy().into_owned()))
    })
    .collect()
}

/// One result for `results`, a verb's for each part it was run for: an
/// error naming each part that failed, `<part>: <error>`, one a line,
/// and nothing of the parts that did not.
pub fn all(results: Vec<(Part, anyhow::Result<()>)>) -> anyhow::Result<()> {
    let failed: Vec<String> = results
        .into_iter()
        .filter_map(|(part, result)| {
            result
                .err()
                .map(|error| format!("{}: {error:#}", part.name()))
        })
        .collect();
    if failed.is_empty() {
        return Ok(());
    }
    anyhow::bail!("{}", failed.join("\n"))
}

/// `text` as XML character data, in a plist or a task.
#[cfg(any(target_os = "macos", windows, test))]
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// `escape`, undone.
#[cfg(any(target_os = "macos", windows, test))]
fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Runs `command`, the service manager's own tool; what it wrote to
/// stderr is the error.
#[cfg(any(target_os = "macos", windows))]
fn run(command: &mut Command) -> Result<(), String> {
    match command.output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
        Err(e) => Err(e.to_string()),
    }
}

/// How long `voice start` waits for say to answer, or for a say still
/// starting to get any further.
#[cfg(any(target_os = "macos", windows))]
const PATIENCE: Duration = Duration::from_secs(30);

/// How often `voice start` says how a download is going, at most.
#[cfg(any(target_os = "macos", windows))]
const REPORT_EVERY: Duration = Duration::from_secs(5);

/// What `voice start` prints of a say still starting: a line as it moves
/// on to another model, or to loading them, and otherwise one every
/// `REPORT_EVERY` while what it says changes.
#[cfg(any(target_os = "macos", windows))]
#[derive(Default)]
struct Progress {
    /// The model last reported, or none for loading; the line; and when.
    last: Option<(Option<String>, String, Instant)>,
}

#[cfg(any(target_os = "macos", windows))]
impl Progress {
    /// The line to print for `health` at `now`, if any; never one for a
    /// daemon that has started.
    fn line(&mut self, health: &serde_json::Value, now: Instant) -> Option<String> {
        let line = format!("say is starting: {}", mcp::starting(health)?);
        let model = health["downloading"]["model"].as_str().map(str::to_owned);
        let due = self.last.as_ref().is_none_or(|(last, said, at)| {
            *last != model || (*said != line && now.duration_since(*at) >= REPORT_EVERY)
        });
        if !due {
            return None;
        }
        self.last = Some((model, line.clone(), now));
        Some(line)
    }
}

/// Waits for say's port to answer as a daemon that has started, and
/// prints the result. While it starts, which the first time means
/// downloading the models, it says how that is going, and waits as long
/// as it gets further; it only warns after `PATIENCE` with no answer, or
/// none of the download moving, pointing at `logs`.
#[cfg(any(target_os = "macos", windows))]
async fn wait_for_health(logs: &Path) -> anyhow::Result<()> {
    let port = common::port();
    let mut deadline = Instant::now() + PATIENCE;
    let (mut progress, mut download) = (Progress::default(), None);
    while Instant::now() < deadline {
        if let Probe::Running(v) = mcp::probe(port).await {
            if mcp::starting(&v).is_none() {
                println!("say running (pid {}).", v["pid"]);
                return Ok(());
            }
            let now = Instant::now();
            if let Some(line) = progress.line(&v, now) {
                println!("{line}");
            }
            if v.get("downloading") != download.as_ref() {
                download = v.get("downloading").cloned();
                deadline = now + PATIENCE;
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    eprintln!(
        "say is still starting, {}s without progress. See {}",
        PATIENCE.as_secs(),
        logs.display()
    );
    Ok(())
}

/// Stops say as `psst stop` did: POSTs `/shutdown` and waits up to 12s
/// for the port to free up.
async fn stop_say() -> anyhow::Result<()> {
    let port = common::port();
    mcp::client(None)
        .post(format!("http://127.0.0.1:{port}/shutdown"))
        .send()
        .await?;
    let deadline = Instant::now() + Duration::from_secs(12);
    while Instant::now() < deadline {
        if mcp::probe(port).await == Probe::Free {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    anyhow::bail!("say did not stop within 12s")
}

/// What `voice stop` says of `part`, having `stopped` its daemon and
/// `unloaded` what started it at login. Each line names the part: `voice
/// stop` prints one for each.
fn said(part: Part, stopped: bool, unloaded: bool) -> String {
    let part = part.name();
    match (stopped, unloaded) {
        (true, false) => format!("{part} stopped"),
        (true, true) => format!("{part} stopped; it no longer starts at login"),
        (false, true) => format!("{part} no longer starts at login"),
        (false, false) => format!("{part} is not running"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// An environment holding only `vars`.
    fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let vars: HashMap<String, OsString> = vars
            .iter()
            .map(|&(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        move |name| vars.get(name).cloned()
    }

    #[test]
    fn only_what_moves_voice_s_files_or_port_is_passed_on() {
        let shell = env(&[
            ("XDG_CONFIG_HOME", "/x"),
            ("VOICE_PORT", ""),
            ("PATH", "/bin"),
        ]);
        assert_eq!(passed_on(shell), [("XDG_CONFIG_HOME", "/x".to_string())]);
    }

    #[test]
    fn what_is_passed_on_keeps_one_order_whatever_the_shell_s() {
        let shell = env(&[
            ("VOICE_PORT", "9000"),
            ("XDG_RUNTIME_DIR", "/run/user/1"),
            ("XDG_CACHE_HOME", "/x/cache"),
            ("XDG_DATA_HOME", "/x/data"),
            ("XDG_CONFIG_HOME", "/x/config"),
        ]);
        assert_eq!(
            passed_on(shell),
            [
                ("XDG_CONFIG_HOME", "/x/config".to_string()),
                ("XDG_DATA_HOME", "/x/data".to_string()),
                ("XDG_CACHE_HOME", "/x/cache".to_string()),
                ("XDG_RUNTIME_DIR", "/run/user/1".to_string()),
                ("VOICE_PORT", "9000".to_string()),
            ]
        );
        assert!(passed_on(env(&[])).is_empty());
    }

    #[test]
    fn with_no_service_manager_stop_shuts_down_a_running_say_and_names_listen_s_run() {
        assert_eq!(unmanaged_stop(Part::Say, true), Unmanaged::ShutDown);
        assert_eq!(unmanaged_stop(Part::Say, false), Unmanaged::NotRunning);
        for running in [true, false] {
            assert_eq!(unmanaged_stop(Part::Listen, running), Unmanaged::TheirOwn);
        }
    }

    #[test]
    fn one_part_failing_still_lets_the_other_start() {
        let both = all(vec![
            (Part::Say, Ok(())),
            (Part::Listen, Err(anyhow::anyhow!("no model"))),
        ]);
        let error = format!("{:#}", both.unwrap_err());
        assert!(error.contains("listen: no model"), "{error}");
        assert!(!error.contains("say"), "{error}");
        assert!(all(vec![(Part::Say, Ok(())), (Part::Listen, Ok(()))]).is_ok());
    }

    #[test]
    fn both_parts_failing_names_each() {
        let both = all(vec![
            (Part::Say, Err(anyhow::anyhow!("port held"))),
            (Part::Listen, Err(anyhow::anyhow!("no model"))),
        ]);
        assert_eq!(
            format!("{:#}", both.unwrap_err()),
            "say: port held\nlisten: no model"
        );
    }

    #[test]
    fn stop_says_what_it_did() {
        assert_eq!(said(Part::Say, true, false), "say stopped");
        assert_eq!(said(Part::Listen, true, false), "listen stopped");
        assert_eq!(
            said(Part::Say, true, true),
            "say stopped; it no longer starts at login"
        );
        assert_eq!(
            said(Part::Listen, false, true),
            "listen no longer starts at login"
        );
        assert_eq!(said(Part::Listen, false, false), "listen is not running");
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn start_reports_a_download_as_it_moves_on_and_otherwise_every_few_seconds() {
        let downloading = |model: &str, mb: u64| {
            serde_json::json!({
                "state": "starting",
                "downloading": { "model": model, "done": mb << 20, "total": 547u64 << 20 },
            })
        };
        let loading = serde_json::json!({ "state": "starting" });
        let at = Instant::now();
        let mut progress = Progress::default();
        assert_eq!(
            progress.line(&downloading("kokoro", 1), at).as_deref(),
            Some("say is starting: downloading the kokoro model, 1 of 547 MB")
        );
        let soon = at + REPORT_EVERY / 2;
        assert_eq!(progress.line(&downloading("kokoro", 20), soon), None);
        let later = at + REPORT_EVERY;
        assert_eq!(
            progress.line(&downloading("kokoro", 90), later).as_deref(),
            Some("say is starting: downloading the kokoro model, 90 of 547 MB")
        );
        assert!(
            progress.line(&downloading("voice", 1), later).is_some(),
            "on to another model"
        );
        assert_eq!(
            progress.line(&loading, later).as_deref(),
            Some("say is starting: loading the models")
        );
        assert_eq!(progress.line(&loading, later + REPORT_EVERY), None);
        assert_eq!(
            progress.line(&serde_json::json!({ "state": "idle" }), later),
            None
        );
    }
}
