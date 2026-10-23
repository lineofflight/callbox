//! `voice start` and `voice stop`, clients of the one daemon: `start`
//! has the OS service manager run the daemon if its socket does not
//! answer, registering it first if it isn't yet, like `brew services
//! start`, then asks it to turn the part on; `stop` asks it to turn the
//! part off, which it remembers, and never touches the service manager.
//!
//! macOS registers one LaunchAgent (`macos`) and Windows one logon task
//! with Task Scheduler (`windows`), each behind its own `cfg`; Linux has
//! neither, and says where to run the daemon instead. What they share,
//! waiting for a part to come on, stopping a say no daemon runs, the
//! environment the daemon is handed and the one error for two parts, is
//! here. launchd starts a daemon that crashed again; on Windows voice
//! does, as the daemon's `supervise`r.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(windows, test))]
mod windows;

use crate::daemon::protocol::{self, PartState, Request};
use crate::part::Part;
use say::mcp::{self, Probe};
use std::ffi::OsString;
use std::path::Path;
#[cfg(any(target_os = "macos", windows))]
use std::process::Command;
use std::time::{Duration, Instant};

/// The daemon's label with the service manager: its launchd job on a
/// Mac.
pub const LABEL: &str = "ht.lineofflig.voice";

/// Turns `part` on in the daemon, starting the daemon first if it does
/// not answer. say is refused at once over a port something else holds,
/// and left as it is when it already runs; listen's model is fetched
/// first, in the foreground, so the first start is not a silent
/// download in the background. Then waits for the part to come on.
pub async fn start(part: Part) -> anyhow::Result<()> {
    match part {
        Part::Say => match mcp::probe(common::port()).await {
            Probe::Foreign => anyhow::bail!(
                "port {} is held by another service; stop it first",
                common::port()
            ),
            Probe::Running(v) if mcp::starting(&v).is_none() => {
                println!("say running (pid {}).", v["pid"]);
                return Ok(());
            }
            Probe::Running(_) | Probe::Free => {}
        },
        Part::Listen => listen::models::ensure(&common::paths::cache_dir())?,
    }
    ensure_daemon().await?;
    let socket = common::paths::socket();
    protocol::outcome(&protocol::ask(&socket, &Request::On(part))?)?;
    match part {
        Part::Say => wait_for_health(&common::paths::log_dir()).await,
        Part::Listen => wait_for_listen(&socket).await,
    }
}

/// Turns `part` off in the daemon, which remembers it, so it stays off at
/// the next login. With no daemon answering, a say still on its port,
/// such as a `voice run say --serve-only`, is asked to shut down as `psst
/// stop` did. The user's files are left alone.
pub async fn stop(part: Part) -> anyhow::Result<()> {
    let socket = common::paths::socket();
    if protocol::status(&socket).is_some() {
        let reply = protocol::outcome(&protocol::ask(&socket, &Request::Off(part))?)?;
        match reply.as_str() {
            "stopped" => println!("{}", said(part, true)),
            "not running" => println!("{}", said(part, false)),
            other => anyhow::bail!("the daemon answered {other:?}"),
        }
        return Ok(());
    }
    let running =
        part == Part::Say && matches!(mcp::probe(common::port()).await, Probe::Running(_));
    if running {
        stop_say().await?;
    }
    println!("{}", said(part, running));
    Ok(())
}

/// How long `voice start` waits for a daemon it started to answer.
const DAEMON_PATIENCE: Duration = Duration::from_secs(10);

/// Nothing when the daemon answers on its socket; else has the service
/// manager start it, registering it first if needed, and waits up to
/// `DAEMON_PATIENCE` for it to answer.
async fn ensure_daemon() -> anyhow::Result<()> {
    let socket = common::paths::socket();
    if protocol::status(&socket).is_some() {
        return Ok(());
    }
    start_daemon()?;
    let deadline = Instant::now() + DAEMON_PATIENCE;
    while protocol::status(&socket).is_none() {
        if Instant::now() >= deadline {
            anyhow::bail!(
                "voice did not start within {} s; see {}",
                DAEMON_PATIENCE.as_secs(),
                common::paths::log_dir().join("voice.log").display()
            );
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

/// Registers the daemon with launchd if needed, and starts it.
#[cfg(target_os = "macos")]
fn start_daemon() -> anyhow::Result<()> {
    macos::register()
}

/// Registers the daemon with Task Scheduler if needed, and runs it.
#[cfg(windows)]
fn start_daemon() -> anyhow::Result<()> {
    windows::schedule()
}

/// Where to run the daemon instead: Linux has no service manager voice
/// registers with, and listen needs the compositor's session, where
/// Wayland's variables are.
#[cfg(not(any(target_os = "macos", windows)))]
fn start_daemon() -> anyhow::Result<()> {
    anyhow::bail!(
        "voice is not running; run `voice run` from your session (`exec voice run` in sway's config)"
    )
}

/// Runs the daemon and starts it again whenever it ends any way but
/// cleanly, until it does or the task that runs this is ended.
#[cfg(windows)]
pub fn supervise() -> anyhow::Result<()> {
    windows::supervise()
}

/// The variables that move voice's files or say's port, from `var`, this
/// shell's environment: those set and not empty, in one order. The
/// service manager starts the daemon with none of them, so they are
/// handed to it, and it reads the config `voice config` edits and answers
/// where the commands look.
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
const PATIENCE: Duration = Duration::from_secs(30);

/// How often `voice start` says how a download is going, at most.
const REPORT_EVERY: Duration = Duration::from_secs(5);

/// What `voice start` prints of a say still starting: a line as it moves
/// on to another model, or to loading them, and otherwise one every
/// `REPORT_EVERY` while what it says changes.
#[derive(Default)]
struct Progress {
    /// The model last reported, or none for loading; the line; and when.
    last: Option<(Option<String>, String, Instant)>,
}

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

/// How long `voice start listen` waits for listen to come on.
const LISTEN_PATIENCE: Duration = Duration::from_secs(60);

/// Asks the daemon at `socket` how listen is doing once a second until it
/// is on, then says which key to hold; an error if it fails, and a
/// warning after `LISTEN_PATIENCE` still starting.
async fn wait_for_listen(socket: &Path) -> anyhow::Result<()> {
    let deadline = Instant::now() + LISTEN_PATIENCE;
    while Instant::now() < deadline {
        match protocol::status(socket).map(|daemon| daemon.listen) {
            Some(part) if part.state == PartState::On => {
                let (config, _) = listen::config::Config::load(&common::paths::config_file());
                println!("listen ready: hold {} to dictate", config.key.label());
                return Ok(());
            }
            Some(part) if part.state == PartState::Failed => {
                anyhow::bail!("{}", part.detail.as_deref().unwrap_or("listen failed"))
            }
            _ => {}
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    eprintln!("listen is still starting; see voice status");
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

/// What `voice stop` says of `part`, having `stopped` it or found it not
/// running. Each line names the part: `voice stop` prints one for each.
fn said(part: Part, stopped: bool) -> String {
    let part = part.name();
    if stopped {
        format!("{part} stopped")
    } else {
        format!("{part} is not running")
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
        assert_eq!(said(Part::Say, true), "say stopped");
        assert_eq!(said(Part::Listen, true), "listen stopped");
        assert_eq!(said(Part::Listen, false), "listen is not running");
    }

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
