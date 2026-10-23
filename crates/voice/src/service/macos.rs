//! `voice start` and `voice stop` on macOS: each part's LaunchAgent
//! plist, launchd through a small trait so the sequencing can run against
//! a fake, and the pure decisions of what to do given what's found.
//! `start`, `stop` and `restart` at the bottom are the only impure entry
//! points; everything above them takes what it needs as arguments instead
//! of reading the real home directory or shelling out, so it is
//! unit-tested directly.

use super::{escape, passed_on, run, said, stop_say, unescape, wait_for_health};
use crate::part::Part;
use say::mcp::{self, Probe};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Where a part's LaunchAgent plist and the daemons' logs live under a
/// home directory.
pub struct Paths {
    /// `~/Library/LaunchAgents/<label>.plist`.
    pub plist: PathBuf,
    /// `~/Library/Logs/voice`: the daily rotating tracing logs
    /// (`logging::writer`), plus each part's `launchd.log` beside them.
    pub logs: PathBuf,
}

impl Paths {
    pub fn under(home: &Path, part: Part) -> Self {
        Self {
            plist: home
                .join("Library/LaunchAgents")
                .join(format!("{}.plist", part.label())),
            logs: home.join("Library/Logs/voice"),
        }
    }
}

/// launchd's `StandardOutPath`/`StandardErrorPath` for `part`, in `logs`.
/// Tracing writes the daemon's real output straight to `logs`'s daily
/// files, so this only ever catches a panic or something printed before
/// tracing starts, and stays small.
fn launchd_log(logs: &Path, part: Part) -> PathBuf {
    logs.join(format!("{}.launchd.log", part.name()))
}

/// The plist, rendered here: `exe run <part> --log-files`, restarted by
/// launchd until `voice stop` shuts it down cleanly, with `env` passed
/// on, if there is any, since launchd starts it with none of this
/// shell's. Its output goes to `launchd_log(logs, part)`, not where the
/// daemon's own tracing output goes.
pub fn plist(part: Part, exe: &Path, logs: &Path, env: &[(&str, String)]) -> String {
    let environment = if env.is_empty() {
        String::new()
    } else {
        let variables: String = env
            .iter()
            .map(|(key, value)| {
                format!(
                    "\t\t<key>{key}</key>\n\t\t<string>{}</string>\n",
                    escape(value)
                )
            })
            .collect();
        format!("\t<key>EnvironmentVariables</key>\n\t<dict>\n{variables}\t</dict>\n")
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>Label</key>\n\t<string>{label}</string>\n\t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>{exe}</string>\n\t\t<string>run</string>\n\t\t<string>{part}</string>\n\t\t<string>--log-files</string>\n\t</array>\n\t<key>RunAtLoad</key>\n\t<true/>\n\t<key>KeepAlive</key>\n\t<dict>\n\t\t<key>SuccessfulExit</key>\n\t\t<false/>\n\t</dict>\n\t<key>ProcessType</key>\n\t<string>Interactive</string>\n{environment}\t<key>StandardOutPath</key>\n\t<string>{log}</string>\n\t<key>StandardErrorPath</key>\n\t<string>{log}</string>\n</dict>\n</plist>\n",
        label = part.label(),
        part = part.name(),
        exe = escape(&exe.display().to_string()),
        log = escape(&launchd_log(logs, part).display().to_string()),
    )
}

/// Writes `xml` to `paths.plist`, creating the LaunchAgents and Logs
/// directories if either is missing.
fn write_plist_file(paths: &Paths, xml: &str) -> std::io::Result<()> {
    if let Some(dir) = paths.plist.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::create_dir_all(&paths.logs)?;
    std::fs::write(&paths.plist, xml)
}

/// The first `<string>` after `<key>{key}</key>` in a plist voice wrote.
/// Good enough for a fixed, self-authored format; `None` if `key` or the
/// string that should follow it is missing.
fn string_after_key(xml: &str, key: &str) -> Option<String> {
    let after_key = xml.split_once(&format!("<key>{key}</key>"))?.1;
    let after_open = after_key.split_once("<string>")?.1;
    let (value, _) = after_open.split_once("</string>")?;
    Some(unescape(value.trim()))
}

/// The binary a plist's `ProgramArguments` names, if it parses.
fn registered_binary(xml: &str) -> Option<PathBuf> {
    string_after_key(xml, "ProgramArguments").map(PathBuf::from)
}

/// What `voice start` should do, decided up front from facts gathered by
/// its caller so the decision itself needs no I/O.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// The part's daemon already answers; nothing to do.
    AlreadyRunning,
    /// Something that is not say holds its port. A say started over it
    /// would exit at once, and launchd start it again every 10 s for
    /// good, so nothing is registered: `apply` refuses, as `voice run`
    /// does.
    Held,
    Start {
        /// The plist runs a different binary than this one; don't touch
        /// it, but still bring its job up and say so.
        foreign: Option<PathBuf>,
        write_plist: bool,
        /// The job is loaded from a plist that is being rewritten:
        /// launchd keeps a loaded job as it was given it, so it is
        /// booted out first.
        bootout: bool,
        bootstrap: bool,
    },
}

/// `probed`: what answers on say's port, a daemon of ours, something
/// else, or nothing, as it does for listen. `plist`: the XML in
/// `~/Library/LaunchAgents/<label>.plist`, if the file is there, and
/// `wanted`: what this binary would write. `current`: this binary,
/// canonicalised. `loaded`: whether launchd already has the job
/// (`launchctl print` succeeding), which can be true even while the
/// daemon isn't running.
///
/// The file is written unless it is another binary's or already as
/// wanted, so this binary's own agent follows a change to what `plist`
/// renders, or to what this shell passes on; and the job is bootstrapped
/// again whenever the file is. A job is only this home's when its plist
/// is under this home: `loaded` without `plist` is another home's job,
/// never booted out, and bootstrapping over it fails with launchd's own
/// word, as it should for a plist deleted by hand too.
pub fn decide(
    probed: &Probe,
    plist: Option<&str>,
    wanted: &str,
    current: &Path,
    loaded: bool,
) -> Plan {
    match probed {
        Probe::Running(_) => return Plan::AlreadyRunning,
        Probe::Foreign => return Plan::Held,
        Probe::Free => {}
    }
    let foreign = plist
        .and_then(registered_binary)
        .filter(|bin| bin != current);
    let write_plist = foreign.is_none() && plist != Some(wanted);
    Plan::Start {
        foreign,
        write_plist,
        // A loaded job is only this home's to boot out when its plist is
        // under this home: with none here, the job is another home's.
        bootout: write_plist && loaded && plist.is_some(),
        bootstrap: write_plist || !loaded,
    }
}

/// launchd, for one part's job, behind a trait so `apply`'s sequencing
/// runs against a fake in tests.
pub trait Launchctl {
    /// Whether the job is loaded in this user's GUI domain.
    fn is_loaded(&self) -> bool;
    /// `launchctl bootstrap gui/<uid> plist`.
    fn bootstrap(&self, plist: &Path) -> Result<(), String>;
    /// `launchctl kickstart gui/<uid>/<label>`: starts the job if it is
    /// not running.
    fn kickstart(&self) -> Result<(), String>;
    /// `launchctl kickstart -k gui/<uid>/<label>`: ends the job if it is
    /// running, and starts it.
    fn restart(&self) -> Result<(), String>;
    /// `launchctl bootout gui/<uid>/<label>`.
    fn bootout(&self) -> Result<(), String>;
}

/// `launchctl bootstrap`, retried once after `sleep`s: a job just booted
/// out may still be going away.
fn bootstrap_with_retry(
    launchctl: &impl Launchctl,
    plist: &Path,
    sleep: &impl Fn(Duration),
) -> anyhow::Result<()> {
    let Err(first) = launchctl.bootstrap(plist) else {
        return Ok(());
    };
    sleep(Duration::from_secs(1));
    launchctl
        .bootstrap(plist)
        .map_err(|second| anyhow::anyhow!("launchctl bootstrap failed: {first}; retry: {second}"))
}

/// Carries out `plan` against `launchctl` and `paths`: nothing for a
/// daemon already running, and an error, before anything is written or
/// asked of launchd, for a port something else holds; for a start, boots
/// the job out if told to, writes `wanted` to the plist if told to,
/// bootstraps if told to, then always kickstarts. Returns the warning to
/// print, if the plist runs a different binary.
pub fn apply(
    plan: &Plan,
    launchctl: &impl Launchctl,
    paths: &Paths,
    current_exe: &Path,
    wanted: &str,
    sleep: impl Fn(Duration),
) -> anyhow::Result<Option<String>> {
    let (foreign, write_plist, bootout, bootstrap) = match plan {
        Plan::AlreadyRunning => return Ok(None),
        Plan::Held => anyhow::bail!(
            "port {} is held by another service; stop it first",
            common::port()
        ),
        Plan::Start {
            foreign,
            write_plist,
            bootout,
            bootstrap,
        } => (foreign, write_plist, bootout, bootstrap),
    };
    let warning = foreign.as_ref().map(|other| {
        format!(
            "{} runs {}, not {}; starting the registered binary",
            paths.plist.display(),
            other.display(),
            current_exe.display()
        )
    });
    if *bootout {
        launchctl
            .bootout()
            .map_err(|e| anyhow::anyhow!("launchctl bootout failed: {e}"))?;
    }
    if *write_plist {
        write_plist_file(paths, wanted)?;
    }
    if *bootstrap {
        bootstrap_with_retry(launchctl, &paths.plist, &sleep)?;
    }
    launchctl
        .kickstart()
        .map_err(|e| anyhow::anyhow!("launchctl kickstart failed: {e}"))?;
    Ok(warning)
}

/// What `voice stop` should do, decided up front from facts gathered by
/// its caller, the same way `Plan` is for `start`.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    /// Nothing runs, and no plist of this home's is on disk: stop has
    /// nothing to do, and says so. A job loaded with no plist here is
    /// another home's, left alone.
    Nothing,
    /// listen answers on its socket, but not from this home's job: a
    /// `voice run listen` the user started, theirs to stop.
    TheirOwn,
    Remove {
        /// A daemon answers, launchd-managed or not; ask it to shut
        /// down before touching launchd.
        shutdown: bool,
        /// The job is loaded; boot it out.
        bootout: bool,
        /// The plist is on disk; remove it.
        remove_plist: bool,
    },
}

/// `running`: `part`'s daemon answers, however it was started.
/// `loaded`: launchd has the job. `plist_present`: its plist exists
/// under this home. A job is only this home's when its plist is: one
/// loaded with no plist here is another home's, and left alone, so a
/// test under a temporary home never unloads the user's own agent. say
/// is asked to shut down whoever started it; listen has no such request,
/// so one running outside this home's job is the user's to stop.
pub fn decide_stop(part: Part, running: bool, loaded: bool, plist_present: bool) -> Stop {
    let bootout = loaded && plist_present;
    if part == Part::Listen && running && !bootout {
        return Stop::TheirOwn;
    }
    if !running && !bootout && !plist_present {
        return Stop::Nothing;
    }
    Stop::Remove {
        shutdown: part == Part::Say && running,
        bootout,
        remove_plist: plist_present,
    }
}

/// Carries out a `Stop::Remove`'s `bootout` and `remove_plist`: asking
/// the daemon to shut down is the caller's job, the same way `apply`
/// leaves waiting for the daemon to come up to its caller.
pub fn apply_stop(
    bootout: bool,
    remove_plist: bool,
    launchctl: &impl Launchctl,
    plist: &Path,
) -> anyhow::Result<()> {
    if bootout {
        launchctl
            .bootout()
            .map_err(|e| anyhow::anyhow!("launchctl bootout failed: {e}"))?;
    }
    if remove_plist {
        std::fs::remove_file(plist)?;
    }
    Ok(())
}

/// `restart`, against `launchctl`: starts the job again if it is loaded
/// from this home's plist, and says so, or says what to do instead. As
/// `decide_stop` has it, a job is only this home's when its plist is
/// under this home (`plist_present`): with none here, the job is another
/// home's, and launchd is not asked anything, so `voice config` run
/// under a temporary home never restarts the user's own listen.
fn restart_under(
    part: Part,
    launchctl: &impl Launchctl,
    plist_present: bool,
) -> anyhow::Result<String> {
    let part = part.name();
    if !plist_present || !launchctl.is_loaded() {
        return Ok(format!(
            "{part} is not running under launchd; restart a `voice run {part}` yourself to apply the change"
        ));
    }
    launchctl
        .restart()
        .map_err(|e| anyhow::anyhow!("launchctl kickstart failed: {e}"))?;
    Ok(format!("{part} restarted to apply the change"))
}

fn uid() -> u32 {
    // SAFETY: getuid cannot fail.
    unsafe { libc::getuid() }
}

/// The real launchd, run through `launchctl`, for one part's job.
struct System(Part);

impl System {
    /// The job's name in this user's GUI domain.
    fn target(&self) -> String {
        format!("gui/{}/{}", uid(), self.0.label())
    }
}

impl Launchctl for System {
    fn is_loaded(&self) -> bool {
        Command::new("launchctl")
            .args(["print", &self.target()])
            .output()
            .is_ok_and(|o| o.status.success())
    }

    fn bootstrap(&self, plist: &Path) -> Result<(), String> {
        run(Command::new("launchctl")
            .args(["bootstrap", &format!("gui/{}", uid())])
            .arg(plist))
    }

    fn kickstart(&self) -> Result<(), String> {
        run(Command::new("launchctl").args(["kickstart", &self.target()]))
    }

    fn restart(&self) -> Result<(), String> {
        run(Command::new("launchctl").args(["kickstart", "-k", &self.target()]))
    }

    fn bootout(&self) -> Result<(), String> {
        run(Command::new("launchctl").args(["bootout", &self.target()]))
    }
}

/// Registers `part` with launchd if needed, then starts it. For say,
/// waits until it answers; for listen, fetches its model first, in the
/// foreground, as `dictation start` did, so the first start is not a
/// silent download under launchd.
pub async fn start(part: Part) -> anyhow::Result<()> {
    let probed = match part {
        Part::Say => mcp::probe(common::port()).await,
        Part::Listen => Probe::Free,
    };
    if let Probe::Running(v) = &probed
        && mcp::starting(v).is_none()
    {
        println!("say running (pid {}).", v["pid"]);
        return Ok(());
    }
    if part == Part::Listen {
        listen::models::ensure(&common::paths::cache_dir())?;
    }

    let paths = Paths::under(&common::paths::home(), part);
    // Already starting: just wait for it.
    if matches!(probed, Probe::Running(_)) {
        return wait_for_health(&paths.logs).await;
    }

    let current_exe = std::env::current_exe()?.canonicalize()?;
    let launchctl = System(part);
    let env = passed_on(|name| std::env::var_os(name));
    let wanted = plist(part, &current_exe, &paths.logs, &env);
    let written = std::fs::read_to_string(&paths.plist).ok();
    // A running daemon is already handled above; `decide` still takes
    // the probe so it can be tested as one complete, general decision.
    let plan = decide(
        &probed,
        written.as_deref(),
        &wanted,
        &current_exe,
        launchctl.is_loaded(),
    );
    if let Some(warning) = apply(
        &plan,
        &launchctl,
        &paths,
        &current_exe,
        &wanted,
        std::thread::sleep,
    )? {
        eprintln!("warning: {warning}");
    }

    match part {
        Part::Say => wait_for_health(&paths.logs).await,
        Part::Listen => {
            println!("listen started; it starts again at login");
            Ok(())
        }
    }
}

/// Stops `part` and removes it from launchd: asks say to shut down if it
/// answers, boots the job out if loaded from this home's plist, and
/// removes the plist if present. listen has no such request: booting its
/// job out ends it, and one running outside that job is the user's to
/// stop. Never touches the models, the database, the config or the logs.
pub async fn stop(part: Part) -> anyhow::Result<()> {
    let paths = Paths::under(&common::paths::home(), part);
    let launchctl = System(part);

    let running = match part {
        Part::Say => matches!(mcp::probe(common::port()).await, Probe::Running(_)),
        Part::Listen => crate::daemon::protocol::status(&common::paths::socket())
            .is_some_and(|daemon| daemon.listen.state != crate::daemon::protocol::PartState::Off),
    };
    let loaded = launchctl.is_loaded();
    let plist_present = paths.plist.exists();

    match decide_stop(part, running, loaded, plist_present) {
        Stop::Nothing => println!("{}", said(part, false, false)),
        Stop::TheirOwn => anyhow::bail!("stop the `voice run {}` you started", part.name()),
        Stop::Remove {
            shutdown,
            bootout,
            remove_plist,
        } => {
            if shutdown {
                stop_say().await?;
            }
            apply_stop(bootout, remove_plist, &launchctl, &paths.plist)?;
            let stopped = shutdown || (part == Part::Listen && bootout);
            println!("{}", said(part, stopped, bootout || remove_plist));
        }
    }
    Ok(())
}

/// Starts `part` again if launchd runs it from this home's plist, so a
/// changed setting applies. Says what happened.
pub fn restart(part: Part) -> anyhow::Result<String> {
    let paths = Paths::under(&common::paths::home(), part);
    restart_under(part, &System(part), paths.plist.exists())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const CURRENT: &str = "/Users/me/.local/bin/voice";
    const OTHER: &str = "/opt/homebrew/bin/voice";

    #[test]
    fn paths_sit_under_home() {
        let home = Path::new("/Users/me");
        let say = Paths::under(home, Part::Say);
        assert_eq!(
            say.plist,
            Path::new("/Users/me/Library/LaunchAgents/ht.lineofflig.voice.say.plist")
        );
        assert_eq!(say.logs, Path::new("/Users/me/Library/Logs/voice"));
        let listen = Paths::under(home, Part::Listen);
        assert_eq!(
            listen.plist,
            Path::new("/Users/me/Library/LaunchAgents/ht.lineofflig.voice.listen.plist")
        );
        assert_eq!(listen.logs, say.logs, "one log directory for both");
        assert_eq!(
            launchd_log(&say.logs, Part::Say),
            Path::new("/Users/me/Library/Logs/voice/say.launchd.log")
        );
    }

    #[test]
    fn each_part_has_its_own_agent_that_runs_it_as_this_shell_would() {
        let logs = Path::new("/Users/me/Library/Logs/voice");
        let env = [("VOICE_PORT", "9000".to_string())];
        let text = plist(
            Part::Listen,
            Path::new("/Users/me/Applications/Voice.app/Contents/MacOS/voice"),
            logs,
            &env,
        );
        for want in [
            "<string>ht.lineofflig.voice.listen</string>",
            "<string>/Users/me/Applications/Voice.app/Contents/MacOS/voice</string>\n\t\t<string>run</string>\n\t\t<string>listen</string>\n\t\t<string>--log-files</string>",
            "<key>VOICE_PORT</key>\n\t\t<string>9000</string>",
            "<key>SuccessfulExit</key>\n\t\t<false/>",
            "<string>Interactive</string>",
            "<string>/Users/me/Library/Logs/voice/listen.launchd.log</string>",
        ] {
            assert!(text.contains(want), "no {want:?} in\n{text}");
        }
        let say = plist(Part::Say, Path::new("/v"), logs, &[]);
        assert!(say.contains("<string>ht.lineofflig.voice.say</string>"));
        assert!(!say.contains("EnvironmentVariables"), "{say}");
    }

    #[test]
    fn the_plist_is_what_launchd_runs() {
        let exe = Path::new("/Users/me/.local/bin/voice");
        let logs = Path::new("/Users/me/Library/Logs/voice");
        assert_eq!(
            plist(Part::Say, exe, logs, &[]),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
\t<key>Label</key>\n\
\t<string>ht.lineofflig.voice.say</string>\n\
\t<key>ProgramArguments</key>\n\
\t<array>\n\
\t\t<string>/Users/me/.local/bin/voice</string>\n\
\t\t<string>run</string>\n\
\t\t<string>say</string>\n\
\t\t<string>--log-files</string>\n\
\t</array>\n\
\t<key>RunAtLoad</key>\n\
\t<true/>\n\
\t<key>KeepAlive</key>\n\
\t<dict>\n\
\t\t<key>SuccessfulExit</key>\n\
\t\t<false/>\n\
\t</dict>\n\
\t<key>ProcessType</key>\n\
\t<string>Interactive</string>\n\
\t<key>StandardOutPath</key>\n\
\t<string>/Users/me/Library/Logs/voice/say.launchd.log</string>\n\
\t<key>StandardErrorPath</key>\n\
\t<string>/Users/me/Library/Logs/voice/say.launchd.log</string>\n\
</dict>\n\
</plist>\n"
        );
    }

    #[test]
    fn a_path_xml_would_misread_is_escaped_and_read_back_whole() {
        let exe = Path::new("/Users/Tom & Jerry/voice");
        let xml = plist(
            Part::Say,
            exe,
            Path::new("/Users/Tom & Jerry/Library/Logs/voice"),
            &[("XDG_CONFIG_HOME", "/x/<config>".to_string())],
        );
        assert!(xml.contains("<string>/Users/Tom &amp; Jerry/voice</string>"));
        assert!(xml.contains("<string>/x/&lt;config&gt;</string>"));
        assert_eq!(registered_binary(&xml), Some(exe.to_path_buf()));
    }

    #[test]
    fn write_plist_file_creates_the_launchagents_and_logs_directories() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::under(home.path(), Part::Say);
        let xml = plist(Part::Say, Path::new(CURRENT), &paths.logs, &[]);
        write_plist_file(&paths, &xml).unwrap();
        assert_eq!(std::fs::read_to_string(&paths.plist).unwrap(), xml);
        // The log directory is created too: launchd needs it to exist to
        // open `StandardOutPath`.
        assert!(paths.logs.is_dir());
    }

    #[test]
    fn registered_binary_reads_the_first_program_argument() {
        let xml = plist(
            Part::Say,
            Path::new("/opt/voice"),
            Path::new("/var/log"),
            &[],
        );
        assert_eq!(registered_binary(&xml), Some(PathBuf::from("/opt/voice")));
    }

    #[test]
    fn registered_binary_is_none_when_unparseable() {
        assert_eq!(registered_binary("not a plist"), None);
        assert_eq!(registered_binary("<key>ProgramArguments</key>"), None);
    }

    /// What the probe says of a daemon that answers.
    fn running() -> Probe {
        Probe::Running(serde_json::json!({ "name": "voice", "pid": 1 }))
    }

    /// The plist `exe` would write for `part`, with nothing passed on.
    fn plist_of(part: Part, exe: &str) -> String {
        plist(
            part,
            Path::new(exe),
            Path::new("/Users/me/Library/Logs/voice"),
            &[],
        )
    }

    #[test]
    fn a_running_daemon_means_nothing_else_to_do() {
        let wanted = plist_of(Part::Say, CURRENT);
        for plist in [None, Some(wanted.as_str())] {
            for loaded in [false, true] {
                assert_eq!(
                    decide(&running(), plist, &wanted, Path::new(CURRENT), loaded),
                    Plan::AlreadyRunning
                );
            }
        }
    }

    #[test]
    fn no_plist_means_write_one_and_bootstrap() {
        // Even with a job loaded: with no plist under this home it is
        // another home's, never booted out; bootstrapping over it fails
        // with launchd's own word.
        for loaded in [false, true] {
            assert_eq!(
                decide(
                    &Probe::Free,
                    None,
                    &plist_of(Part::Say, CURRENT),
                    Path::new(CURRENT),
                    loaded
                ),
                Plan::Start {
                    foreign: None,
                    write_plist: true,
                    bootout: false,
                    bootstrap: true,
                }
            );
        }
    }

    /// PSST's `an_unreadable_plist_is_treated_as_not_foreign`: `start`
    /// reads the plist with `read_to_string(..).ok()`, so one it cannot
    /// read is as good as none, written over, and the loaded job, whose
    /// it is unknown, is not booted out. PSST's `log_path` test has no
    /// successor: voice derives launchd's log path from the part
    /// (`launchd_log`, in `paths_sit_under_home`) instead of reading it
    /// back out of the plist.
    #[test]
    fn an_unreadable_plist_is_written_over_and_the_loaded_job_left_alone() {
        let wanted = plist_of(Part::Say, CURRENT);
        assert_eq!(
            decide(&Probe::Free, None, &wanted, Path::new(CURRENT), true),
            start(None, true, false, true)
        );
    }

    /// Something that is not say answers on the port, a PSST say: a say
    /// started over it would exit at once, and launchd start it again
    /// every 10 s for good, so nothing is registered.
    #[test]
    fn a_held_port_means_nothing_is_registered() {
        let wanted = plist_of(Part::Say, CURRENT);
        for plist in [None, Some(wanted.as_str()), Some("not a plist")] {
            for loaded in [false, true] {
                assert_eq!(
                    decide(&Probe::Foreign, plist, &wanted, Path::new(CURRENT), loaded),
                    Plan::Held
                );
            }
        }

        let home = tempfile::tempdir().unwrap();
        let paths = Paths::under(home.path(), Part::Say);
        let launchctl = FakeLaunchctl {
            loaded: true,
            ..Default::default()
        };
        let err = apply(
            &Plan::Held,
            &launchctl,
            &paths,
            Path::new(CURRENT),
            &wanted,
            no_sleep,
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("is held by another service"),
            "{err}"
        );
        assert!(
            launchctl.calls.borrow().is_empty(),
            "launchd is not touched"
        );
        assert!(!paths.plist.exists(), "no plist is written");
    }

    #[test]
    fn a_matching_plist_already_loaded_means_just_kickstart() {
        let wanted = plist_of(Part::Say, CURRENT);
        assert_eq!(
            decide(
                &Probe::Free,
                Some(&wanted),
                &wanted,
                Path::new(CURRENT),
                true
            ),
            Plan::Start {
                foreign: None,
                write_plist: false,
                bootout: false,
                bootstrap: false,
            }
        );
    }

    #[test]
    fn a_matching_plist_not_loaded_means_bootstrap_too() {
        let wanted = plist_of(Part::Say, CURRENT);
        assert_eq!(
            decide(
                &Probe::Free,
                Some(&wanted),
                &wanted,
                Path::new(CURRENT),
                false
            ),
            Plan::Start {
                foreign: None,
                write_plist: false,
                bootout: false,
                bootstrap: true,
            }
        );
    }

    #[test]
    fn this_binarys_plist_from_before_the_agent_changed_is_written_and_loaded_again() {
        let stale = plist(
            Part::Say,
            Path::new(CURRENT),
            Path::new("/Users/me/Library/Logs/voice"),
            &[("VOICE_PORT", "9000".to_string())],
        );
        for loaded in [false, true] {
            assert_eq!(
                decide(
                    &Probe::Free,
                    Some(&stale),
                    &plist_of(Part::Say, CURRENT),
                    Path::new(CURRENT),
                    loaded
                ),
                Plan::Start {
                    foreign: None,
                    write_plist: true,
                    // launchd keeps a loaded job as it was given it.
                    bootout: loaded,
                    bootstrap: true,
                }
            );
        }
    }

    #[test]
    fn a_different_registered_binary_is_never_rewritten_but_warned_about() {
        for loaded in [false, true] {
            assert_eq!(
                decide(
                    &Probe::Free,
                    Some(&plist_of(Part::Say, OTHER)),
                    &plist_of(Part::Say, CURRENT),
                    Path::new(CURRENT),
                    loaded
                ),
                Plan::Start {
                    foreign: Some(PathBuf::from(OTHER)),
                    write_plist: false,
                    bootout: false,
                    bootstrap: !loaded,
                }
            );
        }
    }

    #[test]
    fn a_file_that_is_no_agent_of_voices_is_written_over() {
        assert_eq!(
            decide(
                &Probe::Free,
                Some("not a plist"),
                &plist_of(Part::Say, CURRENT),
                Path::new(CURRENT),
                true
            ),
            Plan::Start {
                foreign: None,
                write_plist: true,
                bootout: true,
                bootstrap: true,
            }
        );
    }

    /// Records what was asked of it instead of touching real launchd.
    #[derive(Default)]
    struct FakeLaunchctl {
        loaded: bool,
        /// How many times `bootstrap` should fail before it succeeds.
        fails: RefCell<u32>,
        /// What was asked, in order.
        calls: RefCell<Vec<&'static str>>,
        bootstrap_calls: RefCell<Vec<PathBuf>>,
    }

    impl FakeLaunchctl {
        fn call(&self, verb: &'static str) -> Result<(), String> {
            self.calls.borrow_mut().push(verb);
            Ok(())
        }
    }

    impl Launchctl for FakeLaunchctl {
        fn is_loaded(&self) -> bool {
            self.loaded
        }

        fn bootstrap(&self, plist: &Path) -> Result<(), String> {
            self.bootstrap_calls.borrow_mut().push(plist.to_path_buf());
            self.call("bootstrap")?;
            let mut fails = self.fails.borrow_mut();
            if *fails > 0 {
                *fails -= 1;
                return Err("boom".into());
            }
            Ok(())
        }

        fn kickstart(&self) -> Result<(), String> {
            self.call("kickstart")
        }

        fn restart(&self) -> Result<(), String> {
            self.call("restart")
        }

        fn bootout(&self) -> Result<(), String> {
            self.call("bootout")
        }
    }

    /// A `Plan::Start`.
    fn start(foreign: Option<&str>, write_plist: bool, bootout: bool, bootstrap: bool) -> Plan {
        Plan::Start {
            foreign: foreign.map(PathBuf::from),
            write_plist,
            bootout,
            bootstrap,
        }
    }

    fn no_sleep(_: Duration) {}

    #[test]
    fn fresh_install_writes_the_plist_bootstraps_and_kickstarts() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::under(home.path(), Part::Say);
        let launchctl = FakeLaunchctl::default();
        let current = Path::new(CURRENT);
        let wanted = plist(Part::Say, current, &paths.logs, &[]);

        let plan = start(None, true, false, true);
        let warning = apply(&plan, &launchctl, &paths, current, &wanted, no_sleep).unwrap();

        assert_eq!(warning, None);
        assert_eq!(std::fs::read_to_string(&paths.plist).unwrap(), wanted);
        assert_eq!(
            *launchctl.bootstrap_calls.borrow(),
            vec![paths.plist.clone()]
        );
        assert_eq!(*launchctl.calls.borrow(), ["bootstrap", "kickstart"]);
    }

    #[test]
    fn already_registered_and_loaded_only_kickstarts() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::under(home.path(), Part::Say);
        let launchctl = FakeLaunchctl {
            loaded: true,
            ..Default::default()
        };
        let current = Path::new(CURRENT);
        let wanted = plist(Part::Say, current, &paths.logs, &[]);

        let plan = start(None, false, false, false);
        let warning = apply(&plan, &launchctl, &paths, current, &wanted, no_sleep).unwrap();

        assert_eq!(warning, None);
        assert!(
            !paths.plist.exists(),
            "an already-registered plist is never rewritten"
        );
        assert_eq!(*launchctl.calls.borrow(), ["kickstart"]);
    }

    #[test]
    fn a_stale_plist_is_replaced_and_its_job_booted_out_before_the_new_one_is_bootstrapped() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::under(home.path(), Part::Say);
        let launchctl = FakeLaunchctl {
            loaded: true,
            ..Default::default()
        };
        let current = Path::new(CURRENT);
        let wanted = plist(Part::Say, current, &paths.logs, &[]);

        let plan = start(None, true, true, true);
        apply(&plan, &launchctl, &paths, current, &wanted, no_sleep).unwrap();

        assert_eq!(std::fs::read_to_string(&paths.plist).unwrap(), wanted);
        assert_eq!(
            *launchctl.calls.borrow(),
            ["bootout", "bootstrap", "kickstart"]
        );
    }

    #[test]
    fn a_foreign_binary_is_warned_about_and_started_anyway() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::under(home.path(), Part::Say);
        let launchctl = FakeLaunchctl::default();
        let current = Path::new(CURRENT);
        let wanted = plist(Part::Say, current, &paths.logs, &[]);

        let plan = start(Some(OTHER), false, false, true);
        let warning = apply(&plan, &launchctl, &paths, current, &wanted, no_sleep).unwrap();

        assert!(warning.unwrap().contains(OTHER));
        assert!(!paths.plist.exists());
        assert_eq!(*launchctl.calls.borrow(), ["bootstrap", "kickstart"]);
    }

    #[test]
    fn bootstrap_is_retried_once_after_a_failure() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::under(home.path(), Part::Say);
        let launchctl = FakeLaunchctl {
            fails: RefCell::new(1),
            ..Default::default()
        };
        let current = Path::new(CURRENT);
        let wanted = plist(Part::Say, current, &paths.logs, &[]);
        let slept = RefCell::new(Vec::new());

        let plan = start(None, true, false, true);
        let warning = apply(&plan, &launchctl, &paths, current, &wanted, |d| {
            slept.borrow_mut().push(d)
        })
        .unwrap();

        assert_eq!(warning, None);
        assert_eq!(
            *launchctl.calls.borrow(),
            ["bootstrap", "bootstrap", "kickstart"]
        );
        assert_eq!(*slept.borrow(), vec![Duration::from_secs(1)]);
    }

    #[test]
    fn bootstrap_failing_twice_is_an_error_and_never_kickstarts() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::under(home.path(), Part::Say);
        let launchctl = FakeLaunchctl {
            fails: RefCell::new(2),
            ..Default::default()
        };
        let current = Path::new(CURRENT);
        let wanted = plist(Part::Say, current, &paths.logs, &[]);

        let plan = start(None, true, false, true);
        let err = apply(&plan, &launchctl, &paths, current, &wanted, no_sleep).unwrap_err();

        assert!(err.to_string().contains("boom"));
        assert_eq!(*launchctl.calls.borrow(), ["bootstrap", "bootstrap"]);
    }

    #[test]
    fn nothing_running_loaded_or_on_disk_means_nothing_to_stop() {
        for part in Part::BOTH {
            assert_eq!(decide_stop(part, false, false, false), Stop::Nothing);
        }
    }

    #[test]
    fn running_or_a_plist_under_this_home_means_something_to_stop() {
        assert_eq!(
            decide_stop(Part::Say, true, false, false),
            Stop::Remove {
                shutdown: true,
                bootout: false,
                remove_plist: false,
            }
        );
        assert_eq!(
            decide_stop(Part::Say, false, true, true),
            Stop::Remove {
                shutdown: false,
                bootout: true,
                remove_plist: true,
            }
        );
        assert_eq!(
            decide_stop(Part::Say, false, false, true),
            Stop::Remove {
                shutdown: false,
                bootout: false,
                remove_plist: true,
            }
        );
        assert_eq!(
            decide_stop(Part::Say, true, true, true),
            Stop::Remove {
                shutdown: true,
                bootout: true,
                remove_plist: true,
            }
        );
    }

    /// listen has no shutdown request: booting its job out ends it. One
    /// that answers on its socket but is not this home's launchd job is a
    /// `voice run listen` the user started, theirs to stop, as Linux has
    /// it; one that does not answer is not running.
    #[test]
    fn a_listen_started_by_hand_is_the_users_to_stop() {
        assert_eq!(
            decide_stop(Part::Listen, true, false, false),
            Stop::TheirOwn
        );
        assert_eq!(
            decide_stop(Part::Listen, true, true, false),
            Stop::TheirOwn,
            "loaded from another home's plist"
        );
        assert_eq!(
            decide_stop(Part::Listen, true, true, true),
            Stop::Remove {
                shutdown: false,
                bootout: true,
                remove_plist: true,
            },
            "this home's job: booted out, never asked to shut down"
        );
        assert_eq!(
            decide_stop(Part::Listen, false, false, false),
            Stop::Nothing
        );
        assert_eq!(
            decide_stop(Part::Listen, false, false, true),
            Stop::Remove {
                shutdown: false,
                bootout: false,
                remove_plist: true,
            }
        );
    }

    /// What keeps a test under a temporary home, or a shell whose `HOME`
    /// is elsewhere, from unloading the user's own agent: a job loaded
    /// from a plist that is not under this home is not this home's.
    #[test]
    fn a_job_loaded_from_another_homes_plist_is_left_alone() {
        assert_eq!(
            decide_stop(Part::Say, true, true, false),
            Stop::Remove {
                shutdown: true,
                bootout: false,
                remove_plist: false,
            },
            "the daemon is asked to stop; the job is not touched"
        );
        assert_eq!(decide_stop(Part::Say, false, true, false), Stop::Nothing);
    }

    /// A plist on disk, whatever is in it.
    fn stub_plist(home: &Path) -> Paths {
        let paths = Paths::under(home, Part::Say);
        std::fs::create_dir_all(paths.plist.parent().unwrap()).unwrap();
        std::fs::write(&paths.plist, "stub").unwrap();
        paths
    }

    #[test]
    fn apply_stop_boots_out_and_removes_the_plist_when_asked() {
        let home = tempfile::tempdir().unwrap();
        let paths = stub_plist(home.path());
        let launchctl = FakeLaunchctl::default();

        apply_stop(true, true, &launchctl, &paths.plist).unwrap();

        assert_eq!(*launchctl.calls.borrow(), ["bootout"]);
        assert!(!paths.plist.exists());
    }

    #[test]
    fn apply_stop_skips_what_it_was_not_asked_to_do() {
        let home = tempfile::tempdir().unwrap();
        let paths = stub_plist(home.path());
        let launchctl = FakeLaunchctl::default();

        apply_stop(false, false, &launchctl, &paths.plist).unwrap();

        assert!(launchctl.calls.borrow().is_empty());
        assert!(paths.plist.exists(), "not asked to remove it");
    }

    #[test]
    fn restart_kickstarts_a_loaded_job_and_says_so() {
        let loaded = FakeLaunchctl {
            loaded: true,
            ..Default::default()
        };
        assert_eq!(
            restart_under(Part::Listen, &loaded, true).unwrap(),
            "listen restarted to apply the change"
        );
        assert_eq!(*loaded.calls.borrow(), ["restart"]);

        let unloaded = FakeLaunchctl::default();
        assert_eq!(
            restart_under(Part::Listen, &unloaded, true).unwrap(),
            "listen is not running under launchd; restart a `voice run listen` yourself to apply the change"
        );
        assert!(unloaded.calls.borrow().is_empty());
    }

    /// What keeps `voice config`, run under a temporary home or a shell
    /// whose `HOME` is elsewhere, from restarting the user's own listen
    /// after a save: a job loaded from a plist that is not under this
    /// home is not this home's.
    #[test]
    fn a_job_loaded_from_another_homes_plist_is_not_restarted() {
        let loaded = FakeLaunchctl {
            loaded: true,
            ..Default::default()
        };
        assert_eq!(
            restart_under(Part::Listen, &loaded, false).unwrap(),
            "listen is not running under launchd; restart a `voice run listen` yourself to apply the change"
        );
        assert!(loaded.calls.borrow().is_empty(), "launchd is not touched");
    }
}
