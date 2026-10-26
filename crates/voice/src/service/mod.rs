//! `voice start` and `voice stop`, clients of the one daemon. `voice
//! start` has the OS service manager run voice if its socket does not
//! answer, registering it first if it isn't yet, like `brew services
//! start`, and starts it again when its say has failed; `voice stop` asks
//! voice to end, then takes it out of the service manager. With `listen`,
//! each asks the daemon to turn listen on or off, which it remembers:
//! `voice start listen` runs voice first if it does not answer, and
//! `voice stop listen` with no daemon saves listen off in `parts.toml`.
//! On a Mac, `voice start listen` in a terminal then walks you through
//! the grants listen waits for (`checklist`).
//!
//! macOS registers one LaunchAgent (`macos`) and Windows one logon task
//! with Task Scheduler (`windows`), each behind its own `cfg`; Linux has
//! neither, and says where to run the daemon instead. What they share,
//! waiting for say and listen to come on and for voice to end, stopping a
//! say no daemon runs and the environment the daemon is handed, is here.
//! launchd starts a daemon that crashed again; on Windows voice does, as
//! the daemon's `supervise`r.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(windows, test))]
mod windows;

#[cfg(target_os = "macos")]
use crate::checklist::{self, Checklist, Pane, Step};
use crate::daemon::parts::{self, Parts};
use crate::daemon::protocol::{self, DaemonStatus, PartState, Request};
use crate::part::Switch;
use say::mcp::{self, Probe};
use std::ffi::OsString;
use std::path::Path;
#[cfg(any(target_os = "macos", windows))]
use std::process::Command;
use std::time::{Duration, Instant};

/// The daemon's label with the service manager: its launchd job on a
/// Mac.
pub const LABEL: &str = "ht.lineofflig.voice";

/// Runs voice, now and at every login, or with `listen`, turns listen on
/// in it, running voice first if it does not answer.
pub async fn start(part: Option<Switch>) -> anyhow::Result<()> {
    match part {
        None => start_voice().await,
        Some(Switch::Listen) => start_listen().await,
    }
}

/// Stops voice, and takes it out of the service manager, so it no longer
/// starts at login; or with `listen`, turns listen off in it, which it
/// remembers. The user's files are left alone.
pub async fn stop(part: Option<Switch>) -> anyhow::Result<()> {
    match part {
        None => stop_voice().await,
        Some(Switch::Listen) => stop_listen(),
    }
}

/// What `voice start` does about voice, as `start_plan` decides it.
#[derive(Debug, PartialEq, Eq)]
enum Start {
    /// Something voice cannot get past holds say's port: why.
    Refused(String),
    /// voice runs with say on, as this pid: nothing to do.
    Running(u32),
    /// Nothing answers: register voice, start it, and wait for say.
    Register,
    /// say failed in the voice that runs, which never tries it again by
    /// itself, with why: voice is stopped, and the service manager starts
    /// it again.
    Restart(String),
    /// say is starting in the voice that runs, or never will, in a run of
    /// listen alone: wait for it, as long as `wait_for_health` does.
    Wait,
}

/// What `voice start` does, from the `daemon`'s status, if it answers,
/// what answers on say's port, and whether a service manager runs voice,
/// `managed`. Another service there, or a say no voice of this home's
/// runs, is refused: starting voice again would not get past it. Nor is
/// a failed say started again without a service manager, as on Linux,
/// where voice is the session's to run.
fn start_plan(daemon: Option<&DaemonStatus>, probe: &Probe, managed: bool) -> Start {
    let port = common::port();
    let ours = daemon
        .is_some_and(|daemon| matches!(daemon.say.state, PartState::On | PartState::Starting));
    match probe {
        Probe::Foreign => {
            return Start::Refused(format!(
                "port {port} is held by another service; stop it first"
            ));
        }
        Probe::Running(health) if !ours => {
            return Start::Refused(format!(
                "say answers on port {port} (pid {}) outside voice; stop it first",
                health["pid"]
            ));
        }
        Probe::Running(_) | Probe::Free => {}
    }
    let Some(daemon) = daemon else {
        return Start::Register;
    };
    match daemon.say.state {
        PartState::On => Start::Running(daemon.pid),
        PartState::Failed => {
            let why = daemon.say.detail.as_deref().unwrap_or("failed");
            if managed {
                Start::Restart(why.to_string())
            } else {
                Start::Refused(format!(
                    "say failed: {why}; start `voice run` again from your session"
                ))
            }
        }
        PartState::Starting | PartState::Waiting | PartState::Off => Start::Wait,
    }
}

/// Starts the daemon unless it answers, or again when its say failed,
/// then waits for say to come on.
async fn start_voice() -> anyhow::Result<()> {
    let socket = common::paths::socket();
    let probe = mcp::probe(common::port()).await;
    let mut daemon = protocol::status(&socket);
    if daemon.is_none() && matches!(probe, Probe::Running(_)) {
        // The say on the port may be this home's voice, its socket busy
        // for a moment, on an `off listen`: only a second miss says no
        // voice of this home's runs it.
        tokio::time::sleep(Duration::from_millis(500)).await;
        daemon = protocol::status(&socket);
    }
    let managed = cfg!(any(target_os = "macos", windows));
    match start_plan(daemon.as_ref(), &probe, managed) {
        Start::Refused(why) => anyhow::bail!("{why}"),
        Start::Running(pid) => {
            println!("voice running (pid {pid}).");
            return Ok(());
        }
        Start::Register => ensure_daemon().await?,
        Start::Restart(why) => {
            println!("say failed: {why}; starting voice again");
            stopping(&protocol::ask(&socket, &Request::Stop)?)?;
            wait_for_end(&socket).await?;
            ensure_daemon().await?;
        }
        Start::Wait => {}
    }
    wait_for_health(&socket, &common::paths::log_dir()).await
}

/// Turns listen on in the daemon, starting the daemon first if it does
/// not answer. listen's model is fetched first, in the foreground, so the
/// first start is not a silent download in the background. Then, on a Mac
/// in a terminal, walks through the grants listen waits for; from a
/// script, fails saying which it waits for; else waits for listen to come
/// on.
async fn start_listen() -> anyhow::Result<()> {
    let (config, _) = listen::config::Config::load(&common::paths::config_file());
    listen::models::ensure(&common::paths::cache_dir(), config.language)?;
    ensure_daemon().await?;
    let socket = common::paths::socket();
    protocol::outcome(&protocol::ask(&socket, &Request::On)?)?;
    #[cfg(target_os = "macos")]
    {
        use std::io::IsTerminal;
        if std::io::stdout().is_terminal() {
            return grant_listen(&socket).await;
        }
        if let Some(waiting) = checklist::scripted(protocol::status(&socket).as_ref()) {
            anyhow::bail!("{waiting}");
        }
    }
    wait_for_listen(&socket).await
}

/// The checklist, against the daemon on `socket`, until listen is on or
/// cannot be; Ctrl+C leaves listen on, waiting for any grant it lacks.
#[cfg(target_os = "macos")]
async fn grant_listen(socket: &Path) -> anyhow::Result<()> {
    let (config, _) = listen::config::Config::load(&common::paths::config_file());
    let mut checklist = Checklist::new(config.key.label(), Instant::now());
    let walked = tokio::select! {
        walked = walk(socket, &mut checklist) => Some(walked),
        Ok(()) = tokio::signal::ctrl_c() => None,
    };
    match walked {
        Some(walked) => walked,
        None => {
            println!("{}", checklist.interrupted());
            Ok(())
        }
    }
}

/// Asks the daemon on `socket` how listen is doing once a second, and does
/// what `checklist` makes of it.
#[cfg(target_os = "macos")]
async fn walk(socket: &Path, checklist: &mut Checklist) -> anyhow::Result<()> {
    loop {
        let status = protocol::status(socket);
        for step in checklist.next(status.as_ref(), Instant::now()) {
            match step {
                Step::Print(line) => println!("{line}"),
                Step::Ask(grant) => {
                    protocol::outcome(&protocol::ask(socket, &Request::Grant(grant))?)?;
                }
                Step::Open(pane) => open(pane),
                Step::Ready(line) => {
                    println!("{line}");
                    return Ok(());
                }
                Step::Fail(why) => anyhow::bail!("{why}"),
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Opens System Settings at `pane`.
#[cfg(target_os = "macos")]
fn open(pane: Pane) {
    if let Err(e) = Command::new("open").arg(pane.url()).status() {
        tracing::warn!("cannot open System Settings: {e}");
    }
}

/// Stops voice, then takes it out of the service manager, if this home
/// registered it there: even when voice would not stop, or not in time,
/// since booting its job out ends it.
async fn stop_voice() -> anyhow::Result<()> {
    let ended = end_voice().await;
    let unloaded = unregister(ran(&ended)).map_err(|e| match &ended {
        Err(stop) => anyhow::anyhow!("{stop:#}; {e:#}"),
        Ok(_) => e,
    })?;
    let (line, outcome) = stop_report(ended, unloaded);
    if let Some(line) = line {
        println!("{line}");
    }
    outcome
}

/// Asks the daemon to stop and waits for it to end; with no daemon
/// answering, a say still on its port, such as a `voice run say
/// --serve-only`, is asked to shut down as `psst stop` did. Whether
/// anything ran to stop, or why it would not stop.
async fn end_voice() -> anyhow::Result<bool> {
    let socket = common::paths::socket();
    if protocol::status(&socket).is_some() {
        stopping(&protocol::ask(&socket, &Request::Stop)?)?;
        wait_for_end(&socket).await?;
        return Ok(true);
    }
    if matches!(mcp::probe(common::port()).await, Probe::Running(_)) {
        stop_say().await?;
        return Ok(true);
    }
    Ok(false)
}

/// Whether voice ran, as `end_voice` found it: it did when it stopped,
/// and when it answered but would not stop.
fn ran(ended: &anyhow::Result<bool>) -> bool {
    !matches!(ended, Ok(false))
}

/// What `voice stop` prints and how it ends, from how stopping voice
/// went, `ended`, and whether its job was then taken out, `unloaded`:
/// the line for what was done, and why voice would not stop, if it would
/// not.
fn stop_report(
    ended: anyhow::Result<bool>,
    unloaded: bool,
) -> (Option<String>, anyhow::Result<()>) {
    match ended {
        Ok(stopped) => (Some(said_voice(stopped, unloaded)), Ok(())),
        Err(e) => (unloaded.then(|| said_voice(false, true)), Err(e)),
    }
}

/// Turns listen off in the daemon. With no daemon answering, listen is
/// saved off all the same, so the next start of voice leaves it off.
fn stop_listen() -> anyhow::Result<()> {
    let socket = common::paths::socket();
    if protocol::status(&socket).is_some() {
        let stopped = listen_stopped(&protocol::ask(&socket, &Request::Off)?)?;
        println!("{}", said(stopped));
        return Ok(());
    }
    let file = parts::file();
    let mut parts = Parts::load(&file);
    if parts.listen {
        parts.listen = false;
        parts.save(&file)?;
    }
    println!("{}", said(false));
    Ok(())
}

/// The daemon's reply to `stop`: `stopping`, or why not.
fn stopping(reply: &str) -> anyhow::Result<()> {
    match protocol::outcome(reply)?.as_str() {
        "stopping" => Ok(()),
        other => anyhow::bail!("the daemon answered {other:?}"),
    }
}

/// The daemon's reply to `off listen`: whether listen was running to stop.
fn listen_stopped(reply: &str) -> anyhow::Result<bool> {
    match protocol::outcome(reply)?.as_str() {
        "stopped" => Ok(true),
        "not running" => Ok(false),
        other => anyhow::bail!("the daemon answered {other:?}"),
    }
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
                common::paths::log_dir().display()
            );
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

/// How long `voice stop` waits for voice to end: listen stops within 5 s,
/// then say within 12.
const STOP_PATIENCE: Duration = Duration::from_secs(20);

/// Waits up to `STOP_PATIENCE` for the daemon on `socket` to end, when
/// nothing takes a connection there any more: one ending still takes
/// them, but answers none.
async fn wait_for_end(socket: &Path) -> anyhow::Result<()> {
    let deadline = Instant::now() + STOP_PATIENCE;
    while common::ipc::connect(socket, &Request::Status.line()).is_ok() {
        if Instant::now() >= deadline {
            anyhow::bail!("voice did not stop within {} s", STOP_PATIENCE.as_secs());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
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

/// Takes the daemon out of launchd, given whether it was running and is
/// now stopped: whether anything of this home's was there to take out.
#[cfg(target_os = "macos")]
fn unregister(stopped: bool) -> anyhow::Result<bool> {
    macos::unregister(stopped)
}

/// Takes the daemon out of Task Scheduler, as `unregister` does on a Mac.
#[cfg(windows)]
fn unregister(stopped: bool) -> anyhow::Result<bool> {
    windows::unregister(stopped)
}

/// Nothing registers voice on Linux.
#[cfg(not(any(target_os = "macos", windows)))]
fn unregister(_stopped: bool) -> anyhow::Result<bool> {
    Ok(false)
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
        let line = format!("voice is starting: {}", mcp::starting(health)?);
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
/// none of the download moving, pointing at `logs`. A say the daemon on
/// `socket` says has failed is an error at once.
async fn wait_for_health(socket: &Path, logs: &Path) -> anyhow::Result<()> {
    let port = common::port();
    let mut deadline = Instant::now() + PATIENCE;
    let (mut progress, mut download) = (Progress::default(), None);
    while Instant::now() < deadline {
        if let Some(daemon) = protocol::status(socket)
            && daemon.say.state == PartState::Failed
        {
            let why = daemon.say.detail.as_deref().unwrap_or("failed");
            anyhow::bail!("say failed: {why}");
        }
        if let Probe::Running(v) = mcp::probe(port).await {
            if mcp::starting(&v).is_none() {
                println!("voice running (pid {}).", v["pid"]);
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
        "voice is still starting, {}s without progress. See {}",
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

/// What `voice stop listen` says, having `stopped` listen or found it not
/// running.
fn said(stopped: bool) -> String {
    if stopped {
        "listen stopped".to_string()
    } else {
        "listen is not running".to_string()
    }
}

/// What `voice stop` says, having `stopped` voice or found it not
/// running, and `unloaded` it from the service manager or found nothing
/// of this home's there.
fn said_voice(stopped: bool, unloaded: bool) -> String {
    match (stopped, unloaded) {
        (true, true) => "voice stopped; it no longer starts at login",
        (true, false) => "voice stopped",
        (false, true) => "voice no longer starts at login",
        (false, false) => "voice is not running",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::protocol::{DaemonStatus, PartStatus};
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
    fn stop_says_what_it_did_to_listen() {
        assert_eq!(said(true), "listen stopped");
        assert_eq!(said(false), "listen is not running");
    }

    #[test]
    fn stop_says_what_it_did_to_voice() {
        assert_eq!(
            said_voice(true, true),
            "voice stopped; it no longer starts at login"
        );
        assert_eq!(said_voice(true, false), "voice stopped");
        assert_eq!(said_voice(false, true), "voice no longer starts at login");
        assert_eq!(said_voice(false, false), "voice is not running");
    }

    /// `stop` is answered `stopping`, and the daemon then ends.
    #[test]
    fn a_stop_is_answered_stopping_or_refused() {
        assert!(stopping("stopping").is_ok());
        let refused = stopping("error: not now").unwrap_err();
        assert_eq!(refused.to_string(), "not now");
        let odd = stopping("ok").unwrap_err();
        assert_eq!(odd.to_string(), "the daemon answered \"ok\"");
    }

    /// The daemon answering, say in `say`.
    fn answering(say: PartStatus) -> DaemonStatus {
        DaemonStatus {
            version: "0.1.0".into(),
            pid: 4242,
            say,
            listen: PartStatus::default(),
            grants: None,
        }
    }

    fn say(state: PartState, detail: Option<&str>) -> PartStatus {
        PartStatus {
            state,
            detail: detail.map(str::to_string),
            ..PartStatus::default()
        }
    }

    #[test]
    fn start_registers_voice_when_nothing_answers() {
        assert_eq!(start_plan(None, &Probe::Free, true), Start::Register);
    }

    #[test]
    fn start_leaves_a_voice_with_say_on_as_it_is() {
        let on = answering(say(PartState::On, None));
        let health = serde_json::json!({ "name": "voice", "pid": 4242, "state": "idle" });
        assert_eq!(
            start_plan(Some(&on), &Probe::Running(health), true),
            Start::Running(4242)
        );
    }

    /// The daemon never tries a say that failed again by itself: `voice
    /// start` does, by starting voice again.
    #[test]
    fn start_starts_voice_again_when_its_say_failed() {
        let failed = answering(say(PartState::Failed, Some("the model would not load")));
        assert_eq!(
            start_plan(Some(&failed), &Probe::Free, true),
            Start::Restart("the model would not load".into())
        );
    }

    /// On Linux the session runs voice, not a service manager: `voice
    /// start` could stop it, but never run it again.
    #[test]
    fn start_without_a_service_manager_says_to_run_voice_again() {
        let failed = answering(say(PartState::Failed, Some("the model would not load")));
        assert_eq!(
            start_plan(Some(&failed), &Probe::Free, false),
            Start::Refused(
                "say failed: the model would not load; start `voice run` again from your session"
                    .into()
            )
        );
        let on = answering(say(PartState::On, None));
        let health = serde_json::json!({ "name": "voice", "pid": 4242, "state": "idle" });
        assert_eq!(
            start_plan(Some(&on), &Probe::Running(health), false),
            Start::Running(4242)
        );
    }

    #[test]
    fn start_waits_for_a_say_still_starting() {
        let starting = answering(say(PartState::Starting, Some("loading the models")));
        let health = serde_json::json!({ "name": "voice", "pid": 4242, "state": "starting" });
        assert_eq!(
            start_plan(Some(&starting), &Probe::Running(health), true),
            Start::Wait
        );
    }

    /// Starting voice again would not help: what holds say's port has to
    /// go first.
    #[test]
    fn start_is_refused_over_a_port_voice_cannot_have() {
        let port = common::port();
        let held = format!("port {port} is held by another service; stop it first");
        let failed = answering(say(PartState::Failed, Some(&held)));
        for daemon in [None, Some(&failed)] {
            assert_eq!(
                start_plan(daemon, &Probe::Foreign, true),
                Start::Refused(held.clone())
            );
        }
        let outside = format!("say answers on port {port} (pid 7) outside voice; stop it first");
        for state in ["idle", "starting"] {
            let health = serde_json::json!({ "name": "voice", "pid": 7, "state": state });
            for daemon in [None, Some(&failed)] {
                assert_eq!(
                    start_plan(daemon, &Probe::Running(health.clone()), true),
                    Start::Refused(outside.clone()),
                    "{state}"
                );
            }
        }
    }

    #[test]
    fn stop_says_what_it_did_or_why_voice_would_not_stop() {
        let said = |ended, unloaded| {
            let (line, outcome) = stop_report(ended, unloaded);
            (line, outcome.map_err(|e| e.to_string()))
        };
        assert_eq!(
            said(Ok(true), true),
            (
                Some("voice stopped; it no longer starts at login".into()),
                Ok(())
            )
        );
        assert_eq!(
            said(Ok(false), false),
            (Some("voice is not running".into()), Ok(()))
        );
        // A daemon from before `stop`, or one too slow to stop: its job is
        // taken out all the same, and why it would not stop is the error.
        let refused = || Err(anyhow::anyhow!("unknown command \"stop\""));
        assert_eq!(
            said(refused(), true),
            (
                Some("voice no longer starts at login".into()),
                Err("unknown command \"stop\"".into())
            )
        );
        assert_eq!(
            said(refused(), false),
            (None, Err("unknown command \"stop\"".into()))
        );
    }

    /// voice that answered but would not stop is still taken out, as voice
    /// that stopped is: booting its job out ends it.
    #[test]
    fn voice_that_would_not_stop_is_unregistered_as_one_that_ran() {
        assert!(ran(&Ok(true)));
        assert!(!ran(&Ok(false)));
        assert!(ran(&Err(anyhow::anyhow!("voice did not stop within 20 s"))));
    }

    #[test]
    fn an_off_is_answered_stopped_or_not_running() {
        assert!(listen_stopped("stopped").unwrap());
        assert!(!listen_stopped("not running").unwrap());
        let refused = listen_stopped("error: not now").unwrap_err();
        assert_eq!(refused.to_string(), "not now");
        let odd = listen_stopped("stopping").unwrap_err();
        assert_eq!(odd.to_string(), "the daemon answered \"stopping\"");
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
            progress
                .line(&downloading("Pocket TTS, English", 1), at)
                .as_deref(),
            Some("voice is starting: downloading Pocket TTS, English (1 of 547 MB)")
        );
        let soon = at + REPORT_EVERY / 2;
        assert_eq!(
            progress.line(&downloading("Pocket TTS, English", 20), soon),
            None
        );
        let later = at + REPORT_EVERY;
        assert_eq!(
            progress
                .line(&downloading("Pocket TTS, English", 90), later)
                .as_deref(),
            Some("voice is starting: downloading Pocket TTS, English (90 of 547 MB)")
        );
        assert!(
            progress.line(&downloading("voice", 1), later).is_some(),
            "on to another model"
        );
        assert_eq!(
            progress.line(&loading, later).as_deref(),
            Some("voice is starting: loading the models")
        );
        assert_eq!(progress.line(&loading, later + REPORT_EVERY), None);
        assert_eq!(
            progress.line(&serde_json::json!({ "state": "idle" }), later),
            None
        );
    }
}
