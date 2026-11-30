//! `callbox start` and `callbox stop` on macOS: the daemon's LaunchAgent
//! plist, launchd through a small trait so the sequencing can run against
//! a fake, and the pure decisions of what to do given what's found.
//! `register` and `unregister` at the bottom are the only impure entry
//! points; everything above them takes what it needs as arguments instead
//! of reading the real home directory or shelling out, so it is
//! unit-tested directly.

use super::{LABEL, escape, passed_on, run, unescape};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Where the daemon's LaunchAgent plist and its logs live under a home
/// directory.
pub struct Paths {
    /// `~/Library/LaunchAgents/<label>.plist`.
    pub plist: PathBuf,
    /// `~/Library/Logs/callbox`: the daily rotating tracing logs
    /// (`logging::writer`), plus `callbox.launchd.log` beside them.
    pub logs: PathBuf,
}

impl Paths {
    pub fn under(home: &Path) -> Self {
        Self {
            plist: home
                .join("Library/LaunchAgents")
                .join(format!("{LABEL}.plist")),
            logs: home.join("Library/Logs/callbox"),
        }
    }
}

/// launchd's `StandardOutPath`/`StandardErrorPath`, in `logs`. Tracing
/// writes the daemon's real output straight to `logs`'s daily files, so
/// this only ever catches a panic or something printed before tracing
/// starts, and stays small.
fn launchd_log(logs: &Path) -> PathBuf {
    logs.join("callbox.launchd.log")
}

/// The plist, rendered here: `exe run --log-files`, restarted by launchd
/// whenever it ends any way but cleanly, with `env` passed on, if there
/// is any, since launchd starts it with none of this shell's. Its output
/// goes to `launchd_log(logs)`, not where the daemon's own tracing output
/// goes.
pub fn plist(exe: &Path, logs: &Path, env: &[(&str, String)]) -> String {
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
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>Label</key>\n\t<string>{LABEL}</string>\n\t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>{exe}</string>\n\t\t<string>run</string>\n\t\t<string>--log-files</string>\n\t</array>\n\t<key>RunAtLoad</key>\n\t<true/>\n\t<key>KeepAlive</key>\n\t<dict>\n\t\t<key>SuccessfulExit</key>\n\t\t<false/>\n\t</dict>\n\t<key>ProcessType</key>\n\t<string>Interactive</string>\n{environment}\t<key>StandardOutPath</key>\n\t<string>{log}</string>\n\t<key>StandardErrorPath</key>\n\t<string>{log}</string>\n</dict>\n</plist>\n",
        exe = escape(&exe.display().to_string()),
        log = escape(&launchd_log(logs).display().to_string()),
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

/// The first `<string>` after `<key>{key}</key>` in a plist callbox wrote.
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

/// What starting the daemon should do, decided up front from facts
/// gathered by its caller so the decision itself needs no I/O.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// The daemon already answers; nothing to do.
    AlreadyRunning,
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

/// `answering`: the daemon answers on its socket, however it was
/// started. `plist`: the XML in `~/Library/LaunchAgents/<label>.plist`,
/// if the file is there, and `wanted`: what this binary would write.
/// `current`: this binary, canonicalised. `loaded`: whether launchd
/// already has the job (`launchctl print` succeeding), which can be true
/// even while the daemon isn't running.
///
/// The file is written unless it is another binary's or already as
/// wanted, so this binary's own agent follows a change to what `plist`
/// renders, or to what this shell passes on; and the job is bootstrapped
/// again whenever the file is. A job is only this home's when its plist
/// is under this home: `loaded` without `plist` is another home's job,
/// never booted out, and bootstrapping over it fails with launchd's own
/// word, as it should for a plist deleted by hand too.
pub fn decide(
    answering: bool,
    plist: Option<&str>,
    wanted: &str,
    current: &Path,
    loaded: bool,
) -> Plan {
    if answering {
        return Plan::AlreadyRunning;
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

/// launchd, for the daemon's job, behind a trait so `apply`'s sequencing
/// runs against a fake in tests.
pub trait Launchctl {
    /// Whether the job is loaded in this user's GUI domain.
    fn is_loaded(&self) -> bool;
    /// `launchctl bootstrap gui/<uid> plist`.
    fn bootstrap(&self, plist: &Path) -> Result<(), String>;
    /// `launchctl kickstart gui/<uid>/<label>`: starts the job if it is
    /// not running.
    fn kickstart(&self) -> Result<(), String>;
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
/// daemon already running; for a start, boots the job out if told to,
/// writes `wanted` to the plist if told to, bootstraps if told to, then
/// always kickstarts. Returns the warning to print, if the plist runs a
/// different binary.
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

/// What `callbox stop` should do once callbox has stopped, decided up front
/// from facts gathered by its caller, the same way `Plan` is for `start`.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    /// Nothing ran, and no plist of this home's is on disk: stop has
    /// nothing to do, and says so. A job loaded with no plist here is
    /// another home's, left alone.
    Nothing,
    Remove {
        /// The job is loaded from this home's plist; boot it out.
        bootout: bool,
        /// The plist is on disk; remove it.
        remove_plist: bool,
    },
}

/// `answering`: callbox answered and was stopped, however it was started.
/// `loaded`: launchd has the job. `plist_present`: its plist exists under
/// this home. A job is only this home's when its plist is: one loaded with
/// no plist here is another home's, and left alone, so a test under a
/// temporary home never unloads the user's own agent.
pub fn decide_stop(answering: bool, loaded: bool, plist_present: bool) -> Stop {
    if !answering && !plist_present {
        return Stop::Nothing;
    }
    Stop::Remove {
        bootout: loaded && plist_present,
        remove_plist: plist_present,
    }
}

/// Carries out a `Stop::Remove`'s `bootout` and `remove_plist`: asking
/// callbox to stop is the caller's job, the same way `apply` leaves waiting
/// for the daemon to come up to its caller. A daemon that stopped exited
/// cleanly, so launchd has left it down; booting out a job still running
/// ends it.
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

fn uid() -> u32 {
    // SAFETY: getuid cannot fail.
    unsafe { libc::getuid() }
}

/// The real launchd, run through `launchctl`, for the daemon's job.
struct System;

impl System {
    /// The job's name in this user's GUI domain.
    fn target(&self) -> String {
        format!("gui/{}/{LABEL}", uid())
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

    fn bootout(&self) -> Result<(), String> {
        run(Command::new("launchctl").args(["bootout", &self.target()]))
    }
}

/// Registers the daemon with launchd if needed, then starts it, unless it
/// already answers on its socket. Waiting for it to answer is the
/// caller's.
pub fn register() -> anyhow::Result<()> {
    let paths = Paths::under(&common::paths::home());
    let current_exe = std::env::current_exe()?.canonicalize()?;
    let env = passed_on(|name| std::env::var_os(name));
    let wanted = plist(&current_exe, &paths.logs, &env);
    let written = std::fs::read_to_string(&paths.plist).ok();
    let answering = crate::daemon::protocol::status(&common::paths::socket()).is_some();
    let plan = decide(
        answering,
        written.as_deref(),
        &wanted,
        &current_exe,
        System.is_loaded(),
    );
    if let Some(warning) = apply(
        &plan,
        &System,
        &paths,
        &current_exe,
        &wanted,
        std::thread::sleep,
    )? {
        eprintln!("warning: {warning}");
    }
    Ok(())
}

/// Takes the daemon out of launchd once `callbox stop` has `stopped` it, or
/// found it not running: boots this home's job out and removes its
/// plist. Whether there was anything of this home's to take out.
pub fn unregister(stopped: bool) -> anyhow::Result<bool> {
    let paths = Paths::under(&common::paths::home());
    let plist_present = paths.plist.exists();
    match decide_stop(stopped, System.is_loaded(), plist_present) {
        Stop::Nothing => Ok(false),
        Stop::Remove {
            bootout,
            remove_plist,
        } => {
            apply_stop(bootout, remove_plist, &System, &paths.plist)?;
            Ok(bootout || remove_plist)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const CURRENT: &str = "/Users/me/.local/bin/callbox";
    const OTHER: &str = "/opt/homebrew/bin/callbox";

    #[test]
    fn paths_sit_under_home() {
        let paths = Paths::under(Path::new("/Users/me"));
        assert_eq!(
            paths.plist,
            Path::new("/Users/me/Library/LaunchAgents/ht.lineofflig.callbox.plist")
        );
        assert_eq!(paths.logs, Path::new("/Users/me/Library/Logs/callbox"));
        assert_eq!(
            launchd_log(&paths.logs),
            Path::new("/Users/me/Library/Logs/callbox/callbox.launchd.log")
        );
    }

    #[test]
    fn the_agent_runs_the_daemon_as_this_shell_would() {
        let logs = Path::new("/Users/me/Library/Logs/callbox");
        let env = [("CALLBOX_PORT", "9000".to_string())];
        let text = plist(
            Path::new("/Users/me/Applications/Callbox.app/Contents/MacOS/callbox"),
            logs,
            &env,
        );
        for want in [
            "<string>/Users/me/Applications/Callbox.app/Contents/MacOS/callbox</string>\n\t\t<string>run</string>\n\t\t<string>--log-files</string>\n\t</array>",
            "<key>CALLBOX_PORT</key>\n\t\t<string>9000</string>",
        ] {
            assert!(text.contains(want), "no {want:?} in\n{text}");
        }
        let bare = plist(Path::new("/v"), logs, &[]);
        assert!(!bare.contains("EnvironmentVariables"), "{bare}");
    }

    #[test]
    fn the_plist_is_what_launchd_runs() {
        let exe = Path::new("/Users/me/.local/bin/callbox");
        let logs = Path::new("/Users/me/Library/Logs/callbox");
        assert_eq!(
            plist(exe, logs, &[]),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
\t<key>Label</key>\n\
\t<string>ht.lineofflig.callbox</string>\n\
\t<key>ProgramArguments</key>\n\
\t<array>\n\
\t\t<string>/Users/me/.local/bin/callbox</string>\n\
\t\t<string>run</string>\n\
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
\t<string>/Users/me/Library/Logs/callbox/callbox.launchd.log</string>\n\
\t<key>StandardErrorPath</key>\n\
\t<string>/Users/me/Library/Logs/callbox/callbox.launchd.log</string>\n\
</dict>\n\
</plist>\n"
        );
    }

    #[test]
    fn a_path_xml_would_misread_is_escaped_and_read_back_whole() {
        let exe = Path::new("/Users/Tom & Jerry/callbox");
        let xml = plist(
            exe,
            Path::new("/Users/Tom & Jerry/Library/Logs/callbox"),
            &[("XDG_CONFIG_HOME", "/x/<config>".to_string())],
        );
        assert!(xml.contains("<string>/Users/Tom &amp; Jerry/callbox</string>"));
        assert!(xml.contains("<string>/x/&lt;config&gt;</string>"));
        assert_eq!(registered_binary(&xml), Some(exe.to_path_buf()));
    }

    #[test]
    fn write_plist_file_creates_the_launchagents_and_logs_directories() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::under(home.path());
        let xml = plist(Path::new(CURRENT), &paths.logs, &[]);
        write_plist_file(&paths, &xml).unwrap();
        assert_eq!(std::fs::read_to_string(&paths.plist).unwrap(), xml);
        // The log directory is created too: launchd needs it to exist to
        // open `StandardOutPath`.
        assert!(paths.logs.is_dir());
    }

    #[test]
    fn registered_binary_reads_the_first_program_argument() {
        let xml = plist(Path::new("/opt/callbox"), Path::new("/var/log"), &[]);
        assert_eq!(registered_binary(&xml), Some(PathBuf::from("/opt/callbox")));
    }

    #[test]
    fn registered_binary_is_none_when_unparseable() {
        assert_eq!(registered_binary("not a plist"), None);
        assert_eq!(registered_binary("<key>ProgramArguments</key>"), None);
    }

    /// The plist `exe` would write, with nothing passed on.
    fn plist_of(exe: &str) -> String {
        plist(
            Path::new(exe),
            Path::new("/Users/me/Library/Logs/callbox"),
            &[],
        )
    }

    #[test]
    fn a_daemon_that_answers_means_nothing_else_to_do() {
        let wanted = plist_of(CURRENT);
        for plist in [None, Some(wanted.as_str()), Some("not a plist")] {
            for loaded in [false, true] {
                assert_eq!(
                    decide(true, plist, &wanted, Path::new(CURRENT), loaded),
                    Plan::AlreadyRunning
                );
            }
        }

        let home = tempfile::tempdir().unwrap();
        let paths = Paths::under(home.path());
        let launchctl = FakeLaunchctl::default();
        let current = Path::new(CURRENT);
        let plan = Plan::AlreadyRunning;
        let warning = apply(&plan, &launchctl, &paths, current, &wanted, no_sleep).unwrap();
        assert_eq!(warning, None);
        assert!(
            launchctl.calls.borrow().is_empty(),
            "launchd is not touched"
        );
        assert!(!paths.plist.exists(), "no plist is written");
    }

    #[test]
    fn no_plist_means_write_one_and_bootstrap() {
        // Even with a job loaded: with no plist under this home it is
        // another home's, never booted out; bootstrapping over it fails
        // with launchd's own word.
        for loaded in [false, true] {
            assert_eq!(
                decide(false, None, &plist_of(CURRENT), Path::new(CURRENT), loaded),
                start(None, true, false, true)
            );
        }
    }

    /// PSST's `an_unreadable_plist_is_treated_as_not_foreign`: `register`
    /// reads the plist with `read_to_string(..).ok()`, so one it cannot
    /// read is as good as none, written over, and the loaded job, whose
    /// it is unknown, is not booted out. PSST's `log_path` test has no
    /// successor: callbox derives launchd's log path (`launchd_log`, in
    /// `paths_sit_under_home`) instead of reading it back out of the
    /// plist.
    #[test]
    fn an_unreadable_plist_is_written_over_and_the_loaded_job_left_alone() {
        let wanted = plist_of(CURRENT);
        assert_eq!(
            decide(false, None, &wanted, Path::new(CURRENT), true),
            start(None, true, false, true)
        );
    }

    #[test]
    fn a_matching_plist_already_loaded_means_just_kickstart() {
        let wanted = plist_of(CURRENT);
        assert_eq!(
            decide(false, Some(&wanted), &wanted, Path::new(CURRENT), true),
            start(None, false, false, false)
        );
    }

    #[test]
    fn a_matching_plist_not_loaded_means_bootstrap_too() {
        let wanted = plist_of(CURRENT);
        assert_eq!(
            decide(false, Some(&wanted), &wanted, Path::new(CURRENT), false),
            start(None, false, false, true)
        );
    }

    #[test]
    fn this_binarys_plist_from_before_the_agent_changed_is_written_and_loaded_again() {
        let stale = plist(
            Path::new(CURRENT),
            Path::new("/Users/me/Library/Logs/callbox"),
            &[("CALLBOX_PORT", "9000".to_string())],
        );
        for loaded in [false, true] {
            assert_eq!(
                decide(
                    false,
                    Some(&stale),
                    &plist_of(CURRENT),
                    Path::new(CURRENT),
                    loaded
                ),
                // launchd keeps a loaded job as it was given it.
                start(None, true, loaded, true)
            );
        }
    }

    #[test]
    fn a_different_registered_binary_is_never_rewritten_but_warned_about() {
        for loaded in [false, true] {
            assert_eq!(
                decide(
                    false,
                    Some(&plist_of(OTHER)),
                    &plist_of(CURRENT),
                    Path::new(CURRENT),
                    loaded
                ),
                start(Some(OTHER), false, false, !loaded)
            );
        }
    }

    #[test]
    fn a_file_that_is_no_agent_of_callbox_s_is_written_over() {
        assert_eq!(
            decide(
                false,
                Some("not a plist"),
                &plist_of(CURRENT),
                Path::new(CURRENT),
                true
            ),
            start(None, true, true, true)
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
        let paths = Paths::under(home.path());
        let launchctl = FakeLaunchctl::default();
        let current = Path::new(CURRENT);
        let wanted = plist(current, &paths.logs, &[]);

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
        let paths = Paths::under(home.path());
        let launchctl = FakeLaunchctl {
            loaded: true,
            ..Default::default()
        };
        let current = Path::new(CURRENT);
        let wanted = plist(current, &paths.logs, &[]);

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
        let paths = Paths::under(home.path());
        let launchctl = FakeLaunchctl {
            loaded: true,
            ..Default::default()
        };
        let current = Path::new(CURRENT);
        let wanted = plist(current, &paths.logs, &[]);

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
        let paths = Paths::under(home.path());
        let launchctl = FakeLaunchctl::default();
        let current = Path::new(CURRENT);
        let wanted = plist(current, &paths.logs, &[]);

        let plan = start(Some(OTHER), false, false, true);
        let warning = apply(&plan, &launchctl, &paths, current, &wanted, no_sleep).unwrap();

        assert!(warning.unwrap().contains(OTHER));
        assert!(!paths.plist.exists());
        assert_eq!(*launchctl.calls.borrow(), ["bootstrap", "kickstart"]);
    }

    #[test]
    fn bootstrap_is_retried_once_after_a_failure() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::under(home.path());
        let launchctl = FakeLaunchctl {
            fails: RefCell::new(1),
            ..Default::default()
        };
        let current = Path::new(CURRENT);
        let wanted = plist(current, &paths.logs, &[]);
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
        let paths = Paths::under(home.path());
        let launchctl = FakeLaunchctl {
            fails: RefCell::new(2),
            ..Default::default()
        };
        let current = Path::new(CURRENT);
        let wanted = plist(current, &paths.logs, &[]);

        let plan = start(None, true, false, true);
        let err = apply(&plan, &launchctl, &paths, current, &wanted, no_sleep).unwrap_err();

        assert!(err.to_string().contains("boom"));
        assert_eq!(*launchctl.calls.borrow(), ["bootstrap", "bootstrap"]);
    }

    /// A `Stop::Remove`.
    fn remove(bootout: bool, remove_plist: bool) -> Stop {
        Stop::Remove {
            bootout,
            remove_plist,
        }
    }

    #[test]
    fn nothing_running_or_registered_means_nothing_to_stop() {
        assert_eq!(decide_stop(false, false, false), Stop::Nothing);
    }

    #[test]
    fn this_home_s_plist_is_removed_and_its_job_booted_out() {
        for answering in [false, true] {
            assert_eq!(decide_stop(answering, true, true), remove(true, true));
            assert_eq!(
                decide_stop(answering, false, true),
                remove(false, true),
                "written, never loaded"
            );
        }
        assert_eq!(
            decide_stop(true, false, false),
            remove(false, false),
            "stopped, and nothing registered"
        );
    }

    /// What keeps a test under a temporary home, or a shell whose `HOME`
    /// is elsewhere, from unloading the user's own agent: a job loaded
    /// from a plist that is not under this home is not this home's.
    #[test]
    fn a_job_loaded_from_another_homes_plist_is_left_alone() {
        assert_eq!(
            decide_stop(true, true, false),
            remove(false, false),
            "callbox stops; the job is not touched"
        );
        assert_eq!(decide_stop(false, true, false), Stop::Nothing);
    }

    /// A plist on disk, whatever is in it.
    fn stub_plist(home: &Path) -> Paths {
        let paths = Paths::under(home);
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
}
