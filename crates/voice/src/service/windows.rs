//! `voice start` and `voice stop` on Windows: each part's logon task's
//! XML, Task Scheduler through a small trait so the sequencing can run
//! against a fake, and the pure decisions of what to do given what's
//! found, as `macos` has them for launchd. `start`, `stop`, `restart`
//! and `supervise` at the bottom are the only impure entry points and,
//! with `System` and what it asks of `whoami`, the only part compiled for
//! Windows alone; everything above them takes what it needs as arguments,
//! so it is unit-tested wherever the tests run.
//!
//! launchd starts a daemon that crashed again; Task Scheduler would too,
//! but under `HOST` it never learns of a crash. So each task runs voice as
//! its daemon's supervisor, which does what launchd does: `restart_after`.

use super::{escape, unescape};
use crate::part::Part;
use say::mcp::Probe;
use std::path::{Path, PathBuf};
use std::time::Duration;
#[cfg(windows)]
use {
    super::{run, said, stop_say, wait_for_health},
    anyhow::Context,
    say::mcp,
    std::process::Command,
    std::time::Instant,
};

/// Where a part's task XML lives under `%LOCALAPPDATA%`.
pub struct Paths {
    /// `voice\<part>.xml`: the task as Task Scheduler was last given it.
    /// Task Scheduler keeps its own copy, but `schtasks` hands that back
    /// in the console's code page, which cannot spell every path; this
    /// one reads back as it was written. Beside `cache` and `logs`.
    pub task: PathBuf,
}

impl Paths {
    pub fn under(local: &Path, part: Part) -> Self {
        Self {
            task: local.join("voice").join(format!("{}.xml", part.name())),
        }
    }
}

/// What the task runs: its `Exec`'s `Command` and `Arguments`.
#[derive(Debug, PartialEq, Eq)]
pub struct Exec {
    pub command: String,
    pub arguments: String,
}

/// `voice.exe` is a console program, so a task that runs it alone shows a
/// console window. This is what the task runs it under instead, one of
/// Windows' own programs, with the flag that has it show none: the first
/// of four candidates, none of them tried on a real Windows yet. `None`
/// runs `voice.exe` itself, for a binary whose manifest sets
/// `consoleAllocationPolicy` to `detached` (Windows 11 24H2 and later),
/// or with a windowless `voicew.exe` named in its place. The last is
/// another task altogether: `voice start` at each logon, and a `start`
/// that spawns the daemon with `CREATE_NO_WINDOW`.
pub const HOST: Option<(&str, &str)> = Some(("conhost.exe", "--headless"));

/// What the task has `voice.exe` do: the hidden command that runs a
/// part's daemon and starts it again when it ends any way but cleanly.
const SUPERVISE: &str = "supervise";

/// What the supervisor has `voice.exe` do for `part`. Its child has its
/// console, and a hidden console still counts as a terminal, which would
/// keep the daemon's logs: hence `--log-files`.
fn daemon(part: Part) -> [&'static str; 3] {
    ["run", part.name(), "--log-files"]
}

/// How often the daemon is started, at most: launchd's own limit for a
/// job, which the Mac's plist leaves as it is.
const THROTTLE: Duration = Duration::from_secs(10);

/// What to do about a daemon that ended, `clean`ly or not, `ran` after
/// it was started: nothing if it exited cleanly, as `voice stop` has it
/// do, and otherwise start it again after the wait given. The rule the
/// Mac's plist asks of launchd, `KeepAlive` unless `SuccessfulExit`: a
/// job is started again unless it exited 0, and never within `THROTTLE`
/// of its last start, so a daemon that fails as it starts does not spin.
pub fn restart_after(clean: bool, ran: Duration) -> Option<Duration> {
    (!clean).then(|| THROTTLE.saturating_sub(ran))
}

/// `program`, one of Windows' own, by its full path in `system`, the
/// directory Windows gives as its own. By name alone Windows would look
/// for it along its search path, where whoever can write to a directory
/// on it could leave their own: so without `system` this is an error,
/// never the name.
fn in_system(system: Option<&Path>, program: &str) -> anyhow::Result<PathBuf> {
    match system {
        Some(dir) => Ok(dir.join(program)),
        None => anyhow::bail!("Windows gave no system directory to run {program} from"),
    }
}

/// `program` as a task's `Command` takes it: in quotes only if it holds
/// a space, as Task Scheduler's own window writes one.
fn command(program: &Path) -> String {
    let program = program.display().to_string();
    if program.contains(' ') {
        format!("\"{program}\"")
    } else {
        program
    }
}

impl Exec {
    /// `exe` as `part`'s supervisor, under `host`, the full path of a
    /// console host and its flag, if there is one.
    pub fn daemon(exe: &Path, host: Option<(&Path, &str)>, part: Part) -> Self {
        let part = part.name();
        match host {
            Some((host, flag)) => Self {
                command: command(host),
                // A profile's name may hold a space.
                arguments: format!("{flag} \"{}\" {SUPERVISE} {part}", exe.display()),
            },
            None => Self {
                command: command(exe),
                arguments: format!("{SUPERVISE} {part}"),
            },
        }
    }
}

/// `part`'s task, rendered here: at `user`'s logon it runs `exec`, until
/// `voice stop` shuts the daemon down cleanly. `user` is their SID.
/// `exe`, the binary that writes this, goes in `Source` for
/// `registered_binary`. Four settings are there because Task Scheduler's
/// defaults suit a nightly job, not a daemon: it would not start on
/// battery, would stop when the power is unplugged, would be ended after
/// 72 hours, and would run below normal priority. There is no
/// `RestartOnFailure`: under `HOST` Task Scheduler never sees a failure,
/// which is why `exec` supervises the daemon itself.
pub fn task(part: Part, exe: &Path, user: &str, exec: &Exec) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Source>{exe}</Source>
    <Author>voice</Author>
    <Description>Starts voice's {part} when you log on. `voice stop {part}` removes it.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{command}</Command>
      <Arguments>{arguments}</Arguments>
    </Exec>
  </Actions>
</Task>
"#,
        part = part.name(),
        exe = escape(&exe.display().to_string()),
        user = escape(user),
        command = escape(&exec.command),
        arguments = escape(&exec.arguments),
    )
}

/// `xml` as the bytes of the file `schtasks` reads: UTF-16, little-endian,
/// after a byte order mark, as Task Scheduler's own exports are.
fn encode(xml: &str) -> Vec<u8> {
    std::iter::once(0xFEFF)
        .chain(xml.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// `encode`, undone; `None` for bytes that are not a file voice wrote.
fn decode(bytes: &[u8]) -> Option<String> {
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    String::from_utf16(units.strip_prefix(&[0xFEFF])?).ok()
}

/// Writes `xml` to `path`, creating its directory if it is missing.
fn write_task_file(path: &Path, xml: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, encode(xml))
}

/// The task file's XML, if the file is there and one voice wrote.
fn read_task_file(path: &Path) -> Option<String> {
    decode(&std::fs::read(path).ok()?)
}

/// The text of the first `<tag>` element in a task voice wrote. Good
/// enough for a fixed, self-authored format; `None` if it is missing.
fn element(xml: &str, tag: &str) -> Option<String> {
    let after_open = xml.split_once(&format!("<{tag}>"))?.1;
    let (value, _) = after_open.split_once(&format!("</{tag}>"))?;
    Some(unescape(value.trim()))
}

/// The binary that wrote a task, from its `Source`, if it parses.
fn registered_binary(xml: &str) -> Option<PathBuf> {
    element(xml, "Source").map(PathBuf::from)
}

/// What `voice start` should do, decided up front from facts gathered by
/// its caller so the decision itself needs no I/O.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// The part's daemon already answers; nothing to do.
    AlreadyRunning,
    /// Something that is not say holds its port. A say started over it
    /// would exit at once, and its supervisor start it again every 10 s
    /// for good, so nothing is registered: `apply` refuses, as `voice
    /// run` does.
    Held,
    /// Task Scheduler has the task, but no file of this profile's is
    /// here: another profile's, as a job loaded with no plist under this
    /// home is another home's on the Mac. `/Create /F` would re-point it
    /// without a word, so `apply` refuses instead, naming the task.
    Theirs,
    Start {
        /// The task file is another binary's; don't touch it, but still
        /// run its task and say so.
        foreign: Option<PathBuf>,
        write_task: bool,
        create: bool,
    },
}

/// `probed`: what answers on say's port, a daemon of ours, something
/// else, or nothing, as it does for listen. `task`: the XML in
/// `%LOCALAPPDATA%\voice\<part>.xml`, if the file is there, and
/// `wanted`: what this binary would write. `current`: this binary,
/// canonicalised. `installed`: whether Task Scheduler has the task,
/// which can be true even while the daemon isn't running.
///
/// The file is written unless it is another binary's or already as
/// wanted, so this binary's own task follows a change to what `task`
/// renders, and the task is created again whenever the file is. A task
/// is only this profile's when its file is under this `%LOCALAPPDATA%`:
/// `installed` without `task` is another profile's, never created over.
pub fn decide(
    probed: &Probe,
    task: Option<&str>,
    wanted: &str,
    current: &Path,
    installed: bool,
) -> Plan {
    match probed {
        Probe::Running(_) => return Plan::AlreadyRunning,
        Probe::Foreign => return Plan::Held,
        Probe::Free => {}
    }
    if task.is_none() && installed {
        return Plan::Theirs;
    }
    let foreign = task
        .and_then(registered_binary)
        .filter(|bin| bin != current);
    let write_task = foreign.is_none() && task != Some(wanted);
    Plan::Start {
        foreign,
        write_task,
        create: write_task || !installed,
    }
}

/// Task Scheduler, for one part's task, behind a trait so `apply`'s
/// sequencing runs against a fake in tests.
pub trait Scheduler {
    /// The task's name, as Task Scheduler lists it.
    fn name(&self) -> String;
    /// Whether Task Scheduler has the task.
    fn is_installed(&self) -> bool;
    /// `schtasks /Create /XML xml`, in place of any task already there.
    fn create(&self, xml: &Path) -> Result<(), String>;
    /// `schtasks /Run`.
    fn run(&self) -> Result<(), String>;
    /// `schtasks /End`.
    fn end(&self) -> Result<(), String>;
    /// `schtasks /Delete`.
    fn delete(&self) -> Result<(), String>;
}

/// Carries out `plan` against `scheduler` and `paths`: nothing for a
/// daemon already running, and an error, before anything is written or
/// asked of Task Scheduler, for a port something else holds or a task
/// that is another profile's; for a start, writes `wanted` to the task
/// file if told to, creates the task from the file if told to, then
/// always runs it. Returns the warning to print, if the task file is a
/// different binary's.
pub fn apply(
    plan: &Plan,
    scheduler: &impl Scheduler,
    paths: &Paths,
    current_exe: &Path,
    wanted: &str,
) -> anyhow::Result<Option<String>> {
    let (foreign, write_task, create) = match plan {
        Plan::AlreadyRunning => return Ok(None),
        Plan::Held => anyhow::bail!(
            "port {} is held by another service; stop it first",
            common::port()
        ),
        Plan::Theirs => anyhow::bail!(
            "Task Scheduler has {}, but no task file of this profile's is at {}: another profile's task, left alone; delete it in Task Scheduler to start from here",
            scheduler.name(),
            paths.task.display()
        ),
        Plan::Start {
            foreign,
            write_task,
            create,
        } => (foreign, write_task, create),
    };
    let warning = foreign.as_ref().map(|other| {
        format!(
            "{} runs {}, not {}; starting the registered binary",
            paths.task.display(),
            other.display(),
            current_exe.display()
        )
    });
    if *write_task {
        write_task_file(&paths.task, wanted)?;
    }
    if *create {
        scheduler
            .create(&paths.task)
            .map_err(|e| anyhow::anyhow!("schtasks /Create failed: {e}\n{ELEVATED}"))?;
    }
    scheduler
        .run()
        .map_err(|e| anyhow::anyhow!("schtasks /Run failed: {e}"))?;
    Ok(warning)
}

/// What `start` does for a `part` that is not running: renders the task
/// this binary wants for `user`, then `decide`s on `probed`, what the
/// port said, and `apply`s. `system` is Windows' system directory, where
/// the task's `HOST` is: without one this is an error, and nothing is
/// asked of `scheduler`.
pub fn register(
    part: Part,
    probed: &Probe,
    scheduler: &impl Scheduler,
    paths: &Paths,
    current_exe: &Path,
    user: &str,
    system: Option<&Path>,
) -> anyhow::Result<Option<String>> {
    let host = HOST
        .map(|(program, flag)| in_system(system, program).map(|path| (path, flag)))
        .transpose()?;
    let host = host.as_ref().map(|(path, flag)| (path.as_path(), *flag));
    let wanted = task(
        part,
        current_exe,
        user,
        &Exec::daemon(current_exe, host, part),
    );
    let written = read_task_file(&paths.task);

    // A running daemon is the caller's to rule out; `decide` still takes
    // the probe so it can be tested as one complete, general decision.
    let plan = decide(
        probed,
        written.as_deref(),
        &wanted,
        current_exe,
        scheduler.is_installed(),
    );
    apply(&plan, scheduler, paths, current_exe, &wanted)
}

/// What `voice stop` should do, decided up front from facts gathered by
/// its caller, the same way `Plan` is for `start`.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    /// Nothing runs, and no task file of this profile's is on disk: stop
    /// has nothing to do, and says so. A task installed with no file here
    /// is another profile's, left alone.
    Nothing,
    /// listen answers on its socket, but not from this profile's task: a
    /// `voice run listen` the user started, theirs to stop.
    TheirOwn,
    Remove {
        /// A daemon answers, the task's or not; ask it to shut down
        /// before touching Task Scheduler.
        shutdown: bool,
        /// Task Scheduler has the task; delete it.
        delete: bool,
        /// The task file is on disk; remove it.
        remove_task: bool,
    },
}

/// `running`: `part`'s daemon answers, however it was started.
/// `installed`: Task Scheduler has the task. `task_present`: its file
/// exists under this `%LOCALAPPDATA%`. A task is only this profile's
/// when its file is: one installed with no file here is another's, and
/// left alone, so a test under a temporary profile never ends or
/// deletes the user's own task. say is asked to shut down whoever
/// started it; listen has no such request, so one running outside this
/// profile's task is the user's to stop.
pub fn decide_stop(part: Part, running: bool, installed: bool, task_present: bool) -> Stop {
    let delete = installed && task_present;
    if part == Part::Listen && running && !delete {
        return Stop::TheirOwn;
    }
    if !running && !delete && !task_present {
        return Stop::Nothing;
    }
    Stop::Remove {
        shutdown: part == Part::Say && running,
        delete,
        remove_task: task_present,
    }
}

/// What to try when Task Scheduler will not replace or delete the task.
/// One made from a terminal run as administrator is only such a
/// terminal's to change: from an ordinary one it says access is denied,
/// in whatever language Windows speaks, so the advice goes with any
/// refusal.
const ELEVATED: &str =
    "If voice was started from a terminal run as administrator, run this from one too.";

/// Carries out a `Stop::Remove`'s `delete` and `remove_task`: asking the
/// daemon to shut down is the caller's job, the same way `apply` leaves
/// waiting for the daemon to come up to its caller.
pub fn apply_stop(
    delete: bool,
    remove_task: bool,
    scheduler: &impl Scheduler,
    task: &Path,
) -> anyhow::Result<()> {
    if delete {
        // Deleting a task leaves what it is running, a daemon too stuck
        // to have stopped when asked, or a restart still to come. With
        // nothing to end, `schtasks` may call that a failure.
        let _ = scheduler.end();
        scheduler
            .delete()
            .map_err(|e| anyhow::anyhow!("schtasks /Delete failed: {e}\n{ELEVATED}"))?;
    }
    if remove_task {
        std::fs::remove_file(task)?;
    }
    Ok(())
}

/// `restart`, against `scheduler`: ends and runs the task again if Task
/// Scheduler has it from this profile's file, and says so, or says what
/// to do instead. As `decide_stop` has it, a task is only this profile's
/// when its file is under this `%LOCALAPPDATA%` (`task_present`): with
/// none here, the task is another's, and Task Scheduler is not asked
/// anything, so `voice config` run under a temporary profile never
/// restarts the user's own listen.
fn restart_under(
    part: Part,
    scheduler: &impl Scheduler,
    task_present: bool,
) -> anyhow::Result<String> {
    let part = part.name();
    if !task_present || !scheduler.is_installed() {
        return Ok(format!(
            "{part} is not running under Task Scheduler; restart a `voice run {part}` yourself to apply the change"
        ));
    }
    // With nothing to end, `schtasks` may call that a failure.
    let _ = scheduler.end();
    scheduler
        .run()
        .map_err(|e| anyhow::anyhow!("schtasks /Run failed: {e}"))?;
    Ok(format!("{part} restarted to apply the change"))
}

/// The user's SID in what `whoami /user` prints, whatever the format:
/// the last word that reads as one. A SID spells the same in every code
/// page, which the user's name may not.
fn sid(whoami: &str) -> Option<String> {
    whoami
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .rfind(|word| {
            word.strip_prefix("S-1-").is_some_and(|rest| {
                !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit() || c == '-')
            })
        })
        .map(str::to_string)
}

/// The name in Task Scheduler of `part`'s task of the user whose SID is
/// `sid`. A name is one task for the whole machine, and a user can
/// neither see nor replace another's: under one name for all, the second
/// user of a PC to run `voice start` would be refused for good.
fn task_name(part: Part, sid: &str) -> String {
    format!("voice {} {sid}", part.name())
}

/// The real Task Scheduler, run through the system's own `schtasks`, for
/// one part's task.
#[cfg(windows)]
struct System {
    schtasks: PathBuf,
    task: String,
}

#[cfg(windows)]
impl System {
    /// For the `schtasks.exe` in `system`, Windows' system directory, and
    /// `part`'s task of the user whose SID is `sid`.
    fn new(system: Option<&Path>, part: Part, sid: &str) -> anyhow::Result<Self> {
        Ok(Self {
            schtasks: in_system(system, "schtasks.exe")?,
            task: task_name(part, sid),
        })
    }

    /// `schtasks` asked to `verb` the task.
    fn schtasks(&self, verb: &str) -> Command {
        let mut command = Command::new(&self.schtasks);
        command.args([verb, "/TN", &self.task]);
        command
    }
}

#[cfg(windows)]
impl Scheduler for System {
    fn name(&self) -> String {
        self.task.clone()
    }

    fn is_installed(&self) -> bool {
        self.schtasks("/Query")
            .output()
            .is_ok_and(|o| o.status.success())
    }

    fn create(&self, xml: &Path) -> Result<(), String> {
        run(self.schtasks("/Create").args(["/F", "/XML"]).arg(xml))
    }

    fn run(&self) -> Result<(), String> {
        run(&mut self.schtasks("/Run"))
    }

    fn end(&self) -> Result<(), String> {
        run(&mut self.schtasks("/End"))
    }

    fn delete(&self) -> Result<(), String> {
        run(self.schtasks("/Delete").arg("/F"))
    }
}

/// This user's SID, as the system's own `whoami` gives it.
#[cfg(windows)]
fn user(system: Option<&Path>) -> anyhow::Result<String> {
    let whoami = Command::new(in_system(system, "whoami.exe")?)
        .args(["/user", "/fo", "csv", "/nh"])
        .output()
        .context("running whoami")?;
    sid(&String::from_utf8_lossy(&whoami.stdout)).context("whoami gave no SID")
}

/// `%LOCALAPPDATA%`, where voice's cache and logs are too, read as
/// `common::paths` reads it.
#[cfg(windows)]
fn local() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| common::paths::home().join("AppData").join("Local"))
}

/// This binary, canonical, so one binary is one path however it was
/// run, but without the `\\?\` that puts before it: no command line
/// takes one.
#[cfg(windows)]
fn current_exe() -> anyhow::Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    Ok(say::config::plain(&exe).into_owned())
}

/// `part`'s `System` for this user, with the system directory it is in.
#[cfg(windows)]
fn scheduler(part: Part) -> anyhow::Result<System> {
    let system = say::windows::system_dir();
    System::new(system.as_deref(), part, &user(system.as_deref())?)
}

/// Registers `part` with Task Scheduler if needed, then starts it. For
/// say, waits until it answers; for listen, fetches its model first, in
/// the foreground, so the first start is not a silent download under a
/// hidden console.
#[cfg(windows)]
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

    let logs = common::paths::log_dir();
    // Already starting: just wait for it.
    if matches!(probed, Probe::Running(_)) {
        return wait_for_health(&logs).await;
    }

    let paths = Paths::under(&local(), part);
    let current_exe = current_exe()?;
    let system = say::windows::system_dir();
    let user = user(system.as_deref())?;
    let scheduler = System::new(system.as_deref(), part, &user)?;
    let warning = register(
        part,
        &probed,
        &scheduler,
        &paths,
        &current_exe,
        &user,
        system.as_deref(),
    )?;
    if let Some(warning) = warning {
        eprintln!("warning: {warning}");
    }

    match part {
        Part::Say => wait_for_health(&logs).await,
        Part::Listen => {
            println!("listen started; it starts again at login");
            Ok(())
        }
    }
}

/// Stops `part` and removes it from Task Scheduler: asks say to shut
/// down if it answers, deletes the task if installed from this profile's
/// file, and removes the file if present. listen has no such request:
/// ending its task ends it, and one running outside that task is the
/// user's to stop. Never touches the models, the database, the config or
/// the logs.
#[cfg(windows)]
pub async fn stop(part: Part) -> anyhow::Result<()> {
    let paths = Paths::under(&local(), part);
    let scheduler = scheduler(part)?;

    let running = match part {
        Part::Say => matches!(mcp::probe(common::port()).await, Probe::Running(_)),
        Part::Listen => crate::daemon::protocol::status(&common::paths::socket())
            .is_some_and(|daemon| daemon.listen.state != crate::daemon::protocol::PartState::Off),
    };
    let installed = scheduler.is_installed();
    let task_present = paths.task.exists();

    match decide_stop(part, running, installed, task_present) {
        Stop::Nothing => println!("{}", said(part, false, false)),
        Stop::TheirOwn => anyhow::bail!("stop the `voice run {}` you started", part.name()),
        Stop::Remove {
            shutdown,
            delete,
            remove_task,
        } => {
            if shutdown {
                stop_say().await?;
            }
            apply_stop(delete, remove_task, &scheduler, &paths.task)?;
            let stopped = shutdown || (part == Part::Listen && delete);
            println!("{}", said(part, stopped, delete || remove_task));
        }
    }
    Ok(())
}

/// Starts `part` again if Task Scheduler runs it from this profile's
/// file, so a changed setting applies. Says what happened.
#[cfg(windows)]
pub fn restart(part: Part) -> anyhow::Result<String> {
    let paths = Paths::under(&local(), part);
    restart_under(part, &scheduler(part)?, paths.task.exists())
}

/// How often the supervisor looks at its daemon and at its console.
#[cfg(windows)]
const TICK: Duration = Duration::from_millis(500);

/// Runs `part`'s daemon, this same binary, as a child, and again each
/// time it ends any way but cleanly: `restart_after`. Each end, and what
/// is done about it, goes in the log, beside the daemon's own.
///
/// Task Scheduler ends a task by ending the one process it started, the
/// console host, and what ran under that runs on, its console gone. So
/// this watches for that too, and then ends the daemon and returns.
#[cfg(windows)]
pub fn supervise(part: Part) -> anyhow::Result<()> {
    use std::io::IsTerminal;
    let exe = std::env::current_exe()?;
    let name = part.name();
    // Whether there is a console to lose: under `HOST` there is. With
    // none Task Scheduler would end this, and the daemon would run on.
    let hosted = std::io::stdout().is_terminal();
    let mut child: Option<std::process::Child> = None;
    let (mut started, mut due) = (Instant::now(), Instant::now());
    loop {
        if hosted && !std::io::stdout().is_terminal() {
            tracing::info!("the task was ended: ending {name}");
            if let Some(mut child) = child {
                child.kill()?;
            }
            return Ok(());
        }
        match &mut child {
            Some(running) => {
                if let Some(status) = running.try_wait()? {
                    child = None;
                    let Some(wait) = restart_after(status.success(), started.elapsed()) else {
                        tracing::info!("{name} stopped ({status}); leaving it stopped");
                        return Ok(());
                    };
                    let secs = wait.as_secs_f32();
                    tracing::warn!("{name} ended ({status}); starting it again in {secs:.1}s");
                    due = Instant::now() + wait;
                }
            }
            None if Instant::now() >= due => {
                let spawned = Command::new(&exe).args(daemon(part)).spawn()?;
                tracing::info!("started {name}, pid {}", spawned.id());
                (child, started) = (Some(spawned), Instant::now());
            }
            None => {}
        }
        std::thread::sleep(TICK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const CURRENT: &str = r"C:\Users\me\.cargo\bin\voice.exe";
    const OTHER: &str = r"C:\Program Files\voice\voice.exe";
    const SID: &str = "S-1-5-21-1004336348-1177238915-682003330-1001";
    const SYSTEM: &str = r"C:\Windows\System32";

    #[test]
    fn the_task_is_named_for_its_part_and_its_user() {
        // One name is one task for the whole machine: two users' tasks
        // must not share it, nor the two parts' of one user.
        assert_eq!(task_name(Part::Say, SID), format!("voice say {SID}"));
        assert_eq!(task_name(Part::Listen, SID), format!("voice listen {SID}"));
        assert_ne!(
            task_name(Part::Say, SID),
            task_name(Part::Say, "S-1-5-21-1-2-3-1002")
        );
    }

    /// `HOST`, where a Windows keeps it.
    fn host() -> Option<(&'static Path, &'static str)> {
        Some((Path::new(r"C:\Windows\System32\conhost.exe"), "--headless"))
    }

    #[test]
    fn the_sid_is_read_from_whoami_whatever_comes_before_it() {
        let csv = format!("\"desktop-9k2\\me\",\"{SID}\"\r\n");
        assert_eq!(sid(&csv).as_deref(), Some(SID));
        // A name the console's code page cannot spell, on a machine
        // named like the start of a SID.
        let mangled = format!("\"S-1-5\\h\u{fffd}kan\",\"{SID}\"\r\n");
        assert_eq!(sid(&mangled).as_deref(), Some(SID));
        let table =
            format!("User Name      SID\r\n============== ====\r\ndesktop-9k2\\me {SID}\r\n");
        assert_eq!(sid(&table).as_deref(), Some(SID));
    }

    #[test]
    fn there_is_no_sid_in_anything_else_whoami_might_say() {
        assert_eq!(sid(""), None);
        assert_eq!(sid("desktop-9k2\\me\r\n"), None);
        assert_eq!(sid("whoami: extra operand '/user'\n"), None);
        assert_eq!(sid("S-1-\r\n"), None);
    }

    /// What the probe says of a daemon that answers.
    fn running() -> Probe {
        Probe::Running(serde_json::json!({ "name": "voice", "pid": 1 }))
    }

    /// The task `exe` would write for `part`.
    fn task_of(part: Part, exe: &str) -> String {
        let exe = Path::new(exe);
        task(part, exe, SID, &Exec::daemon(exe, host(), part))
    }

    #[test]
    fn a_running_daemon_means_nothing_else_to_do() {
        let wanted = task_of(Part::Say, CURRENT);
        for task in [None, Some(wanted.as_str())] {
            for installed in [false, true] {
                assert_eq!(
                    decide(&running(), task, &wanted, Path::new(CURRENT), installed),
                    Plan::AlreadyRunning
                );
            }
        }
    }

    #[test]
    fn no_task_file_means_write_one_and_create_the_task() {
        assert_eq!(
            decide(
                &Probe::Free,
                None,
                &task_of(Part::Say, CURRENT),
                Path::new(CURRENT),
                false
            ),
            Plan::Start {
                foreign: None,
                write_task: true,
                create: true,
            }
        );
    }

    /// What keeps a test under a temporary profile, or a second profile
    /// on the PC, from re-pointing the user's own task: as a job loaded
    /// with no plist under this home is another home's on the Mac, a task
    /// installed with no file under this `%LOCALAPPDATA%` is another
    /// profile's. `/Create /F` would silently replace it, so nothing is
    /// created or run, and the error says which task and that no file of
    /// this profile's is here.
    #[test]
    fn a_task_installed_from_another_profiles_file_is_neither_created_over_nor_run() {
        let wanted = task_of(Part::Say, CURRENT);
        assert_eq!(
            decide(&Probe::Free, None, &wanted, Path::new(CURRENT), true),
            Plan::Theirs
        );

        let local = tempfile::tempdir().unwrap();
        let paths = Paths::under(local.path(), Part::Say);
        let scheduler = FakeScheduler {
            installed: true,
            ..Default::default()
        };
        let err = apply(
            &Plan::Theirs,
            &scheduler,
            &paths,
            Path::new(CURRENT),
            &wanted,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains(&task_name(Part::Say, SID)), "{err}");
        assert!(err.contains("no task file of this profile's"), "{err}");
        assert!(err.contains(&paths.task.display().to_string()), "{err}");
        assert!(
            scheduler.calls.borrow().is_empty(),
            "Task Scheduler is not touched"
        );
        assert!(!paths.task.exists(), "no file is written");
    }

    /// Something that is not say answers on the port, a PSST say: a say
    /// started over it would exit at once, and its supervisor start it
    /// again every 10 s for good, so nothing is registered.
    #[test]
    fn a_held_port_means_nothing_is_registered() {
        let wanted = task_of(Part::Say, CURRENT);
        for task in [None, Some(wanted.as_str()), Some("not a task")] {
            for installed in [false, true] {
                assert_eq!(
                    decide(
                        &Probe::Foreign,
                        task,
                        &wanted,
                        Path::new(CURRENT),
                        installed
                    ),
                    Plan::Held
                );
            }
        }

        let local = tempfile::tempdir().unwrap();
        let paths = Paths::under(local.path(), Part::Say);
        let scheduler = FakeScheduler::default();
        let err = register(
            Part::Say,
            &Probe::Foreign,
            &scheduler,
            &paths,
            Path::new(CURRENT),
            SID,
            Some(Path::new(SYSTEM)),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("is held by another service"),
            "{err}"
        );
        assert!(
            scheduler.calls.borrow().is_empty(),
            "Task Scheduler is not touched"
        );
        assert!(!paths.task.exists(), "no file is written");
    }

    #[test]
    fn a_current_task_already_installed_means_just_run() {
        let wanted = task_of(Part::Say, CURRENT);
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
                write_task: false,
                create: false,
            }
        );
    }

    #[test]
    fn a_current_task_not_installed_means_create_it_too() {
        let wanted = task_of(Part::Say, CURRENT);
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
                write_task: false,
                create: true,
            }
        );
    }

    #[test]
    fn this_binarys_task_from_before_the_task_changed_is_written_and_created_again() {
        let exe = Path::new(CURRENT);
        let stale = task(Part::Say, exe, SID, &Exec::daemon(exe, None, Part::Say));
        for installed in [false, true] {
            assert_eq!(
                decide(
                    &Probe::Free,
                    Some(&stale),
                    &task_of(Part::Say, CURRENT),
                    exe,
                    installed
                ),
                Plan::Start {
                    foreign: None,
                    write_task: true,
                    create: true,
                }
            );
        }
    }

    #[test]
    fn a_different_registered_binary_is_never_rewritten_but_warned_about() {
        for installed in [false, true] {
            assert_eq!(
                decide(
                    &Probe::Free,
                    Some(&task_of(Part::Say, OTHER)),
                    &task_of(Part::Say, CURRENT),
                    Path::new(CURRENT),
                    installed
                ),
                Plan::Start {
                    foreign: Some(PathBuf::from(OTHER)),
                    write_task: false,
                    create: !installed,
                }
            );
        }
    }

    #[test]
    fn a_file_that_is_no_task_of_voices_is_written_over() {
        assert_eq!(
            decide(
                &Probe::Free,
                Some("not a task"),
                &task_of(Part::Say, CURRENT),
                Path::new(CURRENT),
                true
            ),
            Plan::Start {
                foreign: None,
                write_task: true,
                create: true,
            }
        );
    }

    /// Records what was asked of it instead of touching Task Scheduler.
    #[derive(Default)]
    struct FakeScheduler {
        installed: bool,
        /// What fails, of `create`, `run`, `end` and `delete`.
        fails: &'static [&'static str],
        /// What was asked, in order.
        calls: RefCell<Vec<&'static str>>,
        created: RefCell<Vec<PathBuf>>,
    }

    impl FakeScheduler {
        fn call(&self, verb: &'static str) -> Result<(), String> {
            self.calls.borrow_mut().push(verb);
            if self.fails.contains(&verb) {
                return Err("boom".into());
            }
            Ok(())
        }
    }

    impl Scheduler for FakeScheduler {
        fn name(&self) -> String {
            task_name(Part::Say, SID)
        }

        fn is_installed(&self) -> bool {
            self.installed
        }

        fn create(&self, xml: &Path) -> Result<(), String> {
            self.created.borrow_mut().push(xml.to_path_buf());
            self.call("create")
        }

        fn run(&self) -> Result<(), String> {
            self.call("run")
        }

        fn end(&self) -> Result<(), String> {
            self.call("end")
        }

        fn delete(&self) -> Result<(), String> {
            self.call("delete")
        }
    }

    /// A `Plan::Start`.
    fn start(foreign: Option<&str>, write_task: bool, create: bool) -> Plan {
        Plan::Start {
            foreign: foreign.map(PathBuf::from),
            write_task,
            create,
        }
    }

    #[test]
    fn fresh_install_writes_the_task_creates_it_and_runs_it() {
        let local = tempfile::tempdir().unwrap();
        let paths = Paths::under(local.path(), Part::Say);
        let scheduler = FakeScheduler::default();
        let wanted = task_of(Part::Say, CURRENT);

        let plan = start(None, true, true);
        let warning = apply(&plan, &scheduler, &paths, Path::new(CURRENT), &wanted).unwrap();

        assert_eq!(warning, None);
        assert_eq!(read_task_file(&paths.task), Some(wanted));
        assert_eq!(*scheduler.created.borrow(), vec![paths.task.clone()]);
        assert_eq!(*scheduler.calls.borrow(), ["create", "run"]);
    }

    #[test]
    fn already_registered_and_installed_only_runs() {
        let local = tempfile::tempdir().unwrap();
        let paths = Paths::under(local.path(), Part::Say);
        let scheduler = FakeScheduler::default();

        let plan = start(None, false, false);
        let warning = apply(
            &plan,
            &scheduler,
            &paths,
            Path::new(CURRENT),
            &task_of(Part::Say, CURRENT),
        )
        .unwrap();

        assert_eq!(warning, None);
        assert!(
            !paths.task.exists(),
            "an already-registered task is never rewritten"
        );
        assert_eq!(*scheduler.calls.borrow(), ["run"]);
    }

    #[test]
    fn a_foreign_binary_is_warned_about_and_started_anyway() {
        let local = tempfile::tempdir().unwrap();
        let paths = Paths::under(local.path(), Part::Say);
        let scheduler = FakeScheduler::default();

        let plan = start(Some(OTHER), false, true);
        let warning = apply(
            &plan,
            &scheduler,
            &paths,
            Path::new(CURRENT),
            &task_of(Part::Say, CURRENT),
        )
        .unwrap();

        assert!(warning.unwrap().contains(OTHER));
        assert!(!paths.task.exists());
        assert_eq!(*scheduler.calls.borrow(), ["create", "run"]);
    }

    #[test]
    fn a_task_that_cannot_be_created_is_an_error_and_never_runs() {
        let local = tempfile::tempdir().unwrap();
        let paths = Paths::under(local.path(), Part::Say);
        let scheduler = FakeScheduler {
            fails: &["create"],
            ..Default::default()
        };

        let plan = start(None, true, true);
        let err = apply(
            &plan,
            &scheduler,
            &paths,
            Path::new(CURRENT),
            &task_of(Part::Say, CURRENT),
        )
        .unwrap_err();

        let said = format!("schtasks /Create failed: boom\n{ELEVATED}");
        assert_eq!(err.to_string(), said);
        assert_eq!(*scheduler.calls.borrow(), ["create"]);
    }

    #[test]
    fn a_task_that_will_not_run_is_an_error() {
        let local = tempfile::tempdir().unwrap();
        let paths = Paths::under(local.path(), Part::Say);
        let scheduler = FakeScheduler {
            fails: &["run"],
            ..Default::default()
        };

        let plan = start(None, false, false);
        let err = apply(
            &plan,
            &scheduler,
            &paths,
            Path::new(CURRENT),
            &task_of(Part::Say, CURRENT),
        )
        .unwrap_err();

        assert_eq!(err.to_string(), "schtasks /Run failed: boom");
    }

    /// `register` for this binary's say, where there is a system
    /// directory; what was asked of the scheduler.
    fn registered(scheduler: &FakeScheduler, paths: &Paths) -> Vec<&'static str> {
        let system = Path::new(SYSTEM);
        register(
            Part::Say,
            &Probe::Free,
            scheduler,
            paths,
            Path::new(CURRENT),
            SID,
            Some(system),
        )
        .unwrap();
        scheduler.calls.take()
    }

    #[test]
    fn starting_twice_creates_the_task_once_unless_task_scheduler_lost_it() {
        let local = tempfile::tempdir().unwrap();
        let paths = Paths::under(local.path(), Part::Say);
        let fresh = FakeScheduler::default();
        assert_eq!(registered(&fresh, &paths), ["create", "run"]);

        let installed = FakeScheduler {
            installed: true,
            ..Default::default()
        };
        assert_eq!(registered(&installed, &paths), ["run"]);
        assert_eq!(
            registered(&fresh, &paths),
            ["create", "run"],
            "deleted by hand"
        );
    }

    #[test]
    fn the_task_names_its_host_by_its_full_path_in_the_system_directory() {
        let local = tempfile::tempdir().unwrap();
        let paths = Paths::under(local.path(), Part::Say);
        registered(&FakeScheduler::default(), &paths);

        let xml = read_task_file(&paths.task).unwrap();
        let conhost = Path::new(SYSTEM).join("conhost.exe");
        assert_eq!(
            element(&xml, "Command"),
            Some(conhost.display().to_string())
        );
        assert_eq!(registered_binary(&xml), Some(PathBuf::from(CURRENT)));
    }

    #[test]
    fn without_a_system_directory_nothing_is_registered_or_run() {
        let local = tempfile::tempdir().unwrap();
        let paths = Paths::under(local.path(), Part::Say);
        let scheduler = FakeScheduler::default();

        let err = register(
            Part::Say,
            &Probe::Free,
            &scheduler,
            &paths,
            Path::new(CURRENT),
            SID,
            None,
        )
        .unwrap_err();

        assert_eq!(
            err.to_string(),
            "Windows gave no system directory to run conhost.exe from"
        );
        assert!(scheduler.calls.borrow().is_empty());
        assert!(!paths.task.exists(), "never the name alone");
    }

    #[test]
    fn a_program_of_windows_own_is_named_by_its_full_path_or_not_at_all() {
        let system = Path::new(SYSTEM);
        assert_eq!(
            in_system(Some(system), "schtasks.exe").unwrap(),
            system.join("schtasks.exe")
        );
        assert_eq!(
            in_system(None, "schtasks.exe").unwrap_err().to_string(),
            "Windows gave no system directory to run schtasks.exe from"
        );
    }

    #[test]
    fn a_task_whose_host_was_in_another_system_directory_is_still_this_binarys() {
        let exe = Path::new(CURRENT);
        let moved = Some((Path::new(r"D:\Windows\System32\conhost.exe"), "--headless"));
        let old = task(Part::Say, exe, SID, &Exec::daemon(exe, moved, Part::Say));
        // Not foreign: it is the daemon's path that says whose a task
        // is. Written again, for the host where it is now.
        assert_eq!(
            decide(
                &Probe::Free,
                Some(&old),
                &task_of(Part::Say, CURRENT),
                exe,
                true
            ),
            Plan::Start {
                foreign: None,
                write_task: true,
                create: true,
            }
        );
    }

    #[test]
    fn nothing_running_installed_or_on_disk_means_nothing_to_stop() {
        for part in Part::BOTH {
            assert_eq!(decide_stop(part, false, false, false), Stop::Nothing);
        }
    }

    #[test]
    fn running_or_a_task_file_under_this_profile_means_something_to_stop() {
        assert_eq!(
            decide_stop(Part::Say, true, false, false),
            Stop::Remove {
                shutdown: true,
                delete: false,
                remove_task: false,
            }
        );
        assert_eq!(
            decide_stop(Part::Say, false, true, true),
            Stop::Remove {
                shutdown: false,
                delete: true,
                remove_task: true,
            }
        );
        assert_eq!(
            decide_stop(Part::Say, false, false, true),
            Stop::Remove {
                shutdown: false,
                delete: false,
                remove_task: true,
            }
        );
        assert_eq!(
            decide_stop(Part::Say, true, true, true),
            Stop::Remove {
                shutdown: true,
                delete: true,
                remove_task: true,
            }
        );
    }

    /// listen has no shutdown request: ending its task ends it. One that
    /// answers on its socket but is not this profile's task is a `voice
    /// run listen` the user started, theirs to stop; one that does not
    /// answer is not running.
    #[test]
    fn a_listen_started_by_hand_is_the_users_to_stop() {
        assert_eq!(
            decide_stop(Part::Listen, true, false, false),
            Stop::TheirOwn
        );
        assert_eq!(
            decide_stop(Part::Listen, true, true, false),
            Stop::TheirOwn,
            "installed from another profile's file"
        );
        assert_eq!(
            decide_stop(Part::Listen, true, true, true),
            Stop::Remove {
                shutdown: false,
                delete: true,
                remove_task: true,
            },
            "this profile's task: ended, never asked to shut down"
        );
        assert_eq!(
            decide_stop(Part::Listen, false, false, false),
            Stop::Nothing
        );
    }

    /// What keeps a test under a temporary profile from ending or
    /// deleting the user's own task: one installed from a file that is
    /// not under this `%LOCALAPPDATA%` is not this profile's.
    #[test]
    fn a_task_installed_from_another_profiles_file_is_left_alone() {
        assert_eq!(
            decide_stop(Part::Say, true, true, false),
            Stop::Remove {
                shutdown: true,
                delete: false,
                remove_task: false,
            },
            "the daemon is asked to stop; the task is not touched"
        );
        assert_eq!(decide_stop(Part::Say, false, true, false), Stop::Nothing);
    }

    /// A task file on disk, whatever is in it.
    fn stub_task(local: &Path) -> PathBuf {
        let paths = Paths::under(local, Part::Say);
        std::fs::create_dir_all(paths.task.parent().unwrap()).unwrap();
        std::fs::write(&paths.task, "stub").unwrap();
        paths.task
    }

    #[test]
    fn apply_stop_ends_and_deletes_the_task_and_removes_its_file_when_asked() {
        let local = tempfile::tempdir().unwrap();
        let task = stub_task(local.path());
        let scheduler = FakeScheduler::default();

        apply_stop(true, true, &scheduler, &task).unwrap();

        assert_eq!(*scheduler.calls.borrow(), ["end", "delete"]);
        assert!(!task.exists());
    }

    #[test]
    fn a_task_with_nothing_to_end_is_deleted_all_the_same() {
        let local = tempfile::tempdir().unwrap();
        let task = stub_task(local.path());
        let scheduler = FakeScheduler {
            fails: &["end"],
            ..Default::default()
        };

        apply_stop(true, true, &scheduler, &task).unwrap();

        assert_eq!(*scheduler.calls.borrow(), ["end", "delete"]);
        assert!(!task.exists());
    }

    #[test]
    fn a_task_that_cannot_be_deleted_is_an_error_and_keeps_its_file() {
        let local = tempfile::tempdir().unwrap();
        let task = stub_task(local.path());
        let scheduler = FakeScheduler {
            fails: &["delete"],
            ..Default::default()
        };

        let err = apply_stop(true, true, &scheduler, &task).unwrap_err();

        let said = format!("schtasks /Delete failed: boom\n{ELEVATED}");
        assert_eq!(err.to_string(), said);
        assert!(task.exists(), "still the record of what is installed");
    }

    #[test]
    fn apply_stop_skips_what_it_was_not_asked_to_do() {
        let local = tempfile::tempdir().unwrap();
        let task = stub_task(local.path());
        let scheduler = FakeScheduler::default();

        apply_stop(false, false, &scheduler, &task).unwrap();

        assert!(scheduler.calls.borrow().is_empty());
        assert!(task.exists(), "not asked to remove it");
    }

    #[test]
    fn restart_ends_and_runs_an_installed_task_and_says_so() {
        let installed = FakeScheduler {
            installed: true,
            ..Default::default()
        };
        assert_eq!(
            restart_under(Part::Listen, &installed, true).unwrap(),
            "listen restarted to apply the change"
        );
        assert_eq!(*installed.calls.borrow(), ["end", "run"]);

        let missing = FakeScheduler::default();
        assert_eq!(
            restart_under(Part::Listen, &missing, true).unwrap(),
            "listen is not running under Task Scheduler; restart a `voice run listen` yourself to apply the change"
        );
        assert!(missing.calls.borrow().is_empty());
    }

    /// What keeps `voice config`, run under a temporary profile, from
    /// restarting the user's own listen after a save: a task installed
    /// from a file that is not under this `%LOCALAPPDATA%` is not this
    /// profile's.
    #[test]
    fn a_task_installed_from_another_profiles_file_is_not_restarted() {
        let installed = FakeScheduler {
            installed: true,
            ..Default::default()
        };
        assert_eq!(
            restart_under(Part::Listen, &installed, false).unwrap(),
            "listen is not running under Task Scheduler; restart a `voice run listen` yourself to apply the change"
        );
        assert!(
            installed.calls.borrow().is_empty(),
            "Task Scheduler is not touched"
        );
    }

    #[test]
    fn paths_sit_under_local_app_data() {
        let local = Path::new("/Users/me/AppData/Local");
        assert_eq!(
            Paths::under(local, Part::Say).task,
            local.join("voice").join("say.xml")
        );
        assert_eq!(
            Paths::under(local, Part::Listen).task,
            local.join("voice").join("listen.xml")
        );
    }

    #[test]
    fn a_daemon_that_exits_cleanly_stays_down() {
        // As `voice stop` has it exit, however long it had been up.
        for ran in [0, 3, 3600].map(Duration::from_secs) {
            assert_eq!(restart_after(true, ran), None);
        }
    }

    #[test]
    fn a_daemon_that_ends_any_other_way_is_started_again_but_never_twice_in_10_seconds() {
        let restart = |ran| restart_after(false, Duration::from_secs(ran));
        // Killed after an hour: at once.
        assert_eq!(restart(3600), Some(Duration::ZERO));
        assert_eq!(restart(10), Some(Duration::ZERO));
        // One that fails as it starts, its port held, does not spin.
        assert_eq!(restart(0), Some(Duration::from_secs(10)));
        assert_eq!(restart(4), Some(Duration::from_secs(6)));
    }

    #[test]
    fn the_supervisor_runs_under_a_console_host_that_shows_no_window() {
        assert_eq!(
            Exec::daemon(Path::new(CURRENT), host(), Part::Say),
            Exec {
                command: r"C:\Windows\System32\conhost.exe".into(),
                arguments: r#"--headless "C:\Users\me\.cargo\bin\voice.exe" supervise say"#.into(),
            }
        );
    }

    #[test]
    fn without_a_host_the_task_runs_the_supervisor_itself() {
        assert_eq!(
            Exec::daemon(Path::new(CURRENT), None, Part::Listen),
            Exec {
                command: CURRENT.into(),
                arguments: "supervise listen".into(),
            }
        );
    }

    #[test]
    fn the_supervisor_has_the_daemon_log_to_its_files() {
        // Its child has its hidden console, which counts as a terminal.
        assert_eq!(daemon(Part::Say), ["run", "say", "--log-files"]);
        assert_eq!(daemon(Part::Listen), ["run", "listen", "--log-files"]);
    }

    /// `task`, one voice renders now, as PSST rendered it before it
    /// supervised its own daemon.
    fn before_the_supervisor(task: &str) -> String {
        let restart = "    <RestartOnFailure>\n      <Interval>PT1M</Interval>\n      <Count>255</Count>\n    </RestartOnFailure>\n";
        let priority = "    <Priority>4</Priority>\n";
        task.replace(" supervise say<", " run say --log-files<")
            .replace(priority, &format!("{priority}{restart}"))
    }

    #[test]
    fn a_task_from_before_the_supervisor_is_written_and_created_again() {
        let local = tempfile::tempdir().unwrap();
        let paths = Paths::under(local.path(), Part::Say);
        registered(&FakeScheduler::default(), &paths);
        let now = read_task_file(&paths.task).unwrap();

        let old = before_the_supervisor(&now);
        assert!(old.contains(r#"voice.exe" run say --log-files</Arguments>"#));
        assert!(old.contains("<RestartOnFailure>"));
        write_task_file(&paths.task, &old).unwrap();
        // Task Scheduler still has the old one, as after `voice stop`.
        let installed = FakeScheduler {
            installed: true,
            ..Default::default()
        };

        assert_eq!(registered(&installed, &paths), ["create", "run"]);
        assert_eq!(read_task_file(&paths.task), Some(now));
    }

    #[test]
    fn a_command_with_a_space_in_it_is_quoted() {
        let exe = Path::new(r"C:\Users\John Smith\voice.exe");
        assert_eq!(
            Exec::daemon(exe, None, Part::Say).command,
            r#""C:\Users\John Smith\voice.exe""#
        );
        let host = Path::new(r"C:\Win dows\System32\conhost.exe");
        assert_eq!(
            Exec::daemon(exe, Some((host, "--headless")), Part::Say),
            Exec {
                command: r#""C:\Win dows\System32\conhost.exe""#.into(),
                arguments: r#"--headless "C:\Users\John Smith\voice.exe" supervise say"#.into(),
            }
        );
    }

    #[test]
    fn the_task_is_what_task_scheduler_runs() {
        let exe = Path::new(CURRENT);
        assert_eq!(
            task(Part::Say, exe, SID, &Exec::daemon(exe, host(), Part::Say)),
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Source>C:\Users\me\.cargo\bin\voice.exe</Source>
    <Author>voice</Author>
    <Description>Starts voice's say when you log on. `voice stop say` removes it.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>S-1-5-21-1004336348-1177238915-682003330-1001</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>S-1-5-21-1004336348-1177238915-682003330-1001</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>C:\Windows\System32\conhost.exe</Command>
      <Arguments>--headless "C:\Users\me\.cargo\bin\voice.exe" supervise say</Arguments>
    </Exec>
  </Actions>
</Task>
"#
        );
        let listen = task_of(Part::Listen, CURRENT);
        assert!(
            listen.contains(r#"voice.exe" supervise listen</Arguments>"#),
            "{listen}"
        );
        assert!(
            listen
                .contains("Starts voice's listen when you log on. `voice stop listen` removes it."),
            "{listen}"
        );
    }

    #[test]
    fn the_task_asks_task_scheduler_for_no_restart() {
        // It would never come: the console host exits 0 whatever became
        // of what it ran, so Task Scheduler sees no failure.
        assert!(!task_of(Part::Say, CURRENT).contains("RestartOnFailure"));
    }

    #[test]
    fn the_task_overrides_the_defaults_that_would_stop_a_daemon() {
        let xml = task_of(Part::Say, CURRENT);
        for setting in [
            // Task Scheduler's defaults are true, true, PT72H and 7.
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
            "<Priority>4</Priority>",
        ] {
            assert!(xml.contains(setting), "{setting}");
        }
    }

    #[test]
    fn a_path_xml_would_misread_is_escaped_and_read_back_whole() {
        let exe = Path::new(r"C:\Users\Tom & Jerry\voice.exe");
        let xml = task(Part::Say, exe, SID, &Exec::daemon(exe, host(), Part::Say));
        assert!(xml.contains(r"<Source>C:\Users\Tom &amp; Jerry\voice.exe</Source>"));
        assert!(xml.contains(
            r#"<Arguments>--headless "C:\Users\Tom &amp; Jerry\voice.exe" supervise say</Arguments>"#
        ));
        assert_eq!(registered_binary(&xml), Some(exe.to_path_buf()));
    }

    #[test]
    fn registered_binary_reads_the_source() {
        let exe = Path::new(CURRENT);
        let xml = task(Part::Say, exe, SID, &Exec::daemon(exe, None, Part::Say));
        assert_eq!(registered_binary(&xml), Some(exe.to_path_buf()));
    }

    #[test]
    fn registered_binary_is_none_when_unparseable() {
        assert_eq!(registered_binary("not a task"), None);
        assert_eq!(registered_binary("<Source>C:\\voice.exe"), None);
    }

    #[test]
    fn the_task_file_is_utf_16_after_a_byte_order_mark() {
        assert_eq!(
            encode("<å>"),
            [0xFF, 0xFE, b'<', 0, 0xE5, 0, b'>', 0],
            "little-endian, as Task Scheduler's own exports are"
        );
        let xml = task(
            Part::Say,
            Path::new(r"C:\Users\Håkan\voice.exe"),
            SID,
            &Exec::daemon(Path::new(r"C:\Users\田中\voice.exe"), host(), Part::Say),
        );
        assert_eq!(decode(&encode(&xml)), Some(xml));
    }

    #[test]
    fn a_file_voice_did_not_write_does_not_decode() {
        assert_eq!(decode(b"<Task/>"), None, "no byte order mark");
        assert_eq!(decode(&[0xFF, 0xFE, 0x00, 0xD8]), None, "half a pair");
        assert_eq!(decode(&[]), None);
    }

    #[test]
    fn write_task_file_creates_its_directory_and_reads_back() {
        let local = tempfile::tempdir().unwrap();
        let paths = Paths::under(local.path(), Part::Say);
        assert_eq!(read_task_file(&paths.task), None, "nothing written yet");
        let xml = task_of(Part::Say, CURRENT);
        write_task_file(&paths.task, &xml).unwrap();
        assert_eq!(std::fs::read(&paths.task).unwrap(), encode(&xml));
        assert_eq!(read_task_file(&paths.task), Some(xml));
    }
}
