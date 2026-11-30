//! The agents connected to say, and the apps that host them. Each MCP
//! connection is traced to the process that opened it, and the first GUI
//! app above that process is its host. An agent inside a multiplexer server
//! (tmux, zellij, herdr) has no app above it, so every app running a client
//! of that server hosts it instead. A refresher drops agents that exit and
//! follows multiplexer clients as they attach and detach. With no agent
//! connected, nothing is a host.
//!
//! An agent that names itself, with a label on its requests, is an agent
//! of its own, apart from its process's others: every agent on another
//! machine reaches say through the one `ssh`. Its process says nothing of
//! when it ends, so it is listed only while callbox hears from it.

pub mod os;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

pub type Pid = i32;

/// One process in a snapshot of the process table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proc {
    pub ppid: Pid,
    /// Short name, such as `claude` or `herdr`.
    pub name: String,
    /// Start time in microseconds; known for this user's processes.
    pub started: Option<u64>,
}

pub type Procs = HashMap<Pid, Proc>;

/// What the registry needs from the OS. Faked in tests.
pub trait System: Send + Sync + 'static {
    fn processes(&self) -> Procs;
    /// Bundle id of the GUI app running as `pid`, if it is one.
    fn app(&self, pid: Pid) -> Option<String>;
    /// The name `pid` was started as, when it differs from its file's.
    fn command_name(&self, pid: Pid) -> Option<String>;
}

struct Live;

impl System for Live {
    fn processes(&self) -> Procs {
        os::processes()
    }

    fn app(&self, pid: Pid) -> Option<String> {
        os::app(pid)
    }

    fn command_name(&self, pid: Pid) -> Option<String> {
        os::command_name(pid)
    }
}

/// The apps hosting one agent and, when it runs inside one, the
/// multiplexer server between them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hosting {
    pub hosts: BTreeSet<String>,
    pub via: Option<String>,
}

/// Deep enough for any real process tree; stops a corrupt one looping.
const MAX_DEPTH: usize = 64;

enum Climb {
    App(String),
    /// No app above: the topmost process below launchd.
    Top(Pid),
}

fn climb(procs: &Procs, app: &impl Fn(Pid) -> Option<String>, mut pid: Pid) -> Climb {
    for _ in 0..MAX_DEPTH {
        if let Some(id) = app(pid) {
            return Climb::App(id);
        }
        match procs.get(&pid).map(|p| p.ppid) {
            Some(parent) if parent > 1 => pid = parent,
            _ => break,
        }
    }
    Climb::Top(pid)
}

/// Executable names of every multiplexer this recognises. Only one of
/// these, with no app above it, may make another process's app a host
/// by running one of its clients; a plain shell such as `zsh`, shared by
/// unrelated terminals across the whole system, must not.
const MULTIPLEXERS: [&str; 3] = ["tmux", "zellij", "herdr"];

/// Which apps host `agent`. The first GUI app at or above it wins.
/// Failing that, when the topmost process below launchd is one of
/// `MULTIPLEXERS`, every app above another process of that multiplexer
/// (its clients) is a host; anything else hosts nothing. Clients are
/// known by name, not by file: one started after an upgrade runs the new
/// version's file while the server still runs the old one's.
pub fn resolve(procs: &Procs, app: impl Fn(Pid) -> Option<String>, agent: Pid) -> Hosting {
    let top = match climb(procs, &app, agent) {
        Climb::App(id) => {
            return Hosting {
                hosts: BTreeSet::from([id]),
                via: None,
            };
        }
        Climb::Top(top) => top,
    };
    let (Some(server), false) = (procs.get(&top), top == agent) else {
        return Hosting::default();
    };
    if !MULTIPLEXERS.contains(&server.name.as_str()) {
        return Hosting::default();
    }
    let hosts = procs
        .iter()
        .filter(|&(&pid, p)| pid != top && p.name == server.name)
        .filter_map(|(&pid, _)| match climb(procs, &app, pid) {
            Climb::App(id) => Some(id),
            Climb::Top(_) => None,
        })
        .collect();
    Hosting {
        hosts,
        via: Some(server.name.clone()),
    }
}

/// Executable names of the processes that only carry other machines'
/// connections: `ssh`, forwarding say's port from another machine
/// (`ssh -R`), and the server's side of a port forwarded to say from
/// there (`ssh -L`), as older and newer OpenSSH name it.
const CARRIERS: [&str; 3] = ["ssh", "sshd", "sshd-session"];

/// How long an agent on another machine stays listed after a request
/// last carried its label.
pub const LISTED_FOR: Duration = Duration::from_secs(10 * 60);

/// Which agent: the process behind its connection, and the label it
/// gives itself, if any.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id {
    pub pid: Pid,
    pub label: Option<String>,
}

/// The agent that is its process, unlabelled.
impl From<Pid> for Id {
    fn from(pid: Pid) -> Self {
        Self { pid, label: None }
    }
}

/// A connected agent. Only `pid`, `started` and `name` are saved, and only
/// for an agent with no label, as before labels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    pub pid: Pid,
    /// Guards against a reused pid being taken for the agent.
    pub started: u64,
    /// MCP client name, else the process name.
    pub name: String,
    /// What it calls itself, as its requests' `X-Callbox-Agent` header says.
    #[serde(skip)]
    pub label: Option<String>,
    /// Labelled and come through one of `CARRIERS`: an agent on another
    /// machine, whose process here says nothing of where it works.
    #[serde(skip)]
    pub elsewhere: bool,
    #[serde(skip)]
    pub hosts: BTreeSet<String>,
    #[serde(skip)]
    pub via: Option<String>,
    /// When a request last carried its label, or it was added.
    #[serde(skip, default = "Instant::now")]
    pub heard: Instant,
}

impl Agent {
    pub fn id(&self) -> Id {
        Id {
            pid: self.pid,
            label: self.label.clone(),
        }
    }

    fn describe(&self) -> String {
        let hosts = if self.hosts.is_empty() {
            "no app".to_string()
        } else {
            self.hosts.iter().cloned().collect::<Vec<_>>().join(", ")
        };
        let via = self
            .via
            .as_ref()
            .map(|m| format!(" via {m}"))
            .unwrap_or_default();
        let mut pid = format!("pid {}", self.pid);
        if let Some(label) = &self.label {
            pid += &format!(", {label}");
        }
        if self.elsewhere {
            pid += ", over ssh";
        }
        format!("agent {} ({pid}) hosted by {hosts}{via}", self.name)
    }
}

const REFRESH: Duration = Duration::from_secs(2);

/// The thread `spawn_refresher` starts. Dropping it ends the thread
/// within a moment and waits for it, letting go of the agents.
#[must_use = "the refresher stops when dropped"]
pub struct Refresher {
    stop: mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Refresher {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Live registry of connected agents and the apps that host them.
#[derive(Clone)]
pub struct AgentHosts {
    inner: Arc<Inner>,
}

struct Inner {
    system: Box<dyn System>,
    store: Option<PathBuf>,
    agents: RwLock<BTreeMap<Id, Agent>>,
    saving: Mutex<()>,
}

/// Live, unsaved, and empty.
impl Default for AgentHosts {
    fn default() -> Self {
        Self::new(Live)
    }
}

impl AgentHosts {
    pub fn new(system: impl System) -> Self {
        Self::build(system, None)
    }

    /// Live registry saved to `store`, starting with the agents saved there
    /// that still run: they only reconnect on their next request.
    pub fn open(store: PathBuf) -> Self {
        let agents = Self::build(Live, Some(store));
        agents.load();
        agents
    }

    fn build(system: impl System, store: Option<PathBuf>) -> Self {
        Self {
            inner: Arc::new(Inner {
                system: Box::new(system),
                store,
                agents: RwLock::default(),
                saving: Mutex::default(),
            }),
        }
    }

    fn read(&self) -> RwLockReadGuard<'_, BTreeMap<Id, Agent>> {
        self.inner
            .agents
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, BTreeMap<Id, Agent>> {
        self.inner
            .agents
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the app with this bundle id hosts a connected agent.
    pub fn is_host(&self, bundle_id: Option<&str>) -> bool {
        bundle_id.is_some_and(|id| self.read().values().any(|a| a.hosts.contains(id)))
    }

    /// Every host, sorted.
    pub fn hosts(&self) -> Vec<String> {
        let hosts: BTreeSet<String> = self
            .read()
            .values()
            .flat_map(|a| a.hosts.iter().cloned())
            .collect();
        hosts.into_iter().collect()
    }

    /// The connected agent's name, if it is one: what `/health` reports
    /// for it.
    pub fn name(&self, id: impl Into<Id>) -> Option<String> {
        self.read().get(&id.into()).map(|a| a.name.clone())
    }

    /// The connected agent, if it is one.
    pub fn agent(&self, id: impl Into<Id>) -> Option<Agent> {
        self.read().get(&id.into()).cloned()
    }

    /// Every agent, listed or not.
    pub fn agents(&self) -> Vec<Agent> {
        self.read().values().cloned().collect()
    }

    /// The agents `/health` lists: every one but an agent on another
    /// machine not heard from in `LISTED_FOR`, which is kept, still known
    /// and named, and listed again once it is.
    pub fn listed(&self) -> Vec<Agent> {
        self.listed_at(Instant::now())
    }

    fn listed_at(&self, now: Instant) -> Vec<Agent> {
        self.read()
            .values()
            .filter(|a| !a.elsewhere || now.saturating_duration_since(a.heard) < LISTED_FOR)
            .cloned()
            .collect()
    }

    /// A request carried this agent's label: callbox heard from it.
    pub fn heard(&self, id: impl Into<Id>) {
        self.heard_at(id, Instant::now());
    }

    fn heard_at(&self, id: impl Into<Id>, now: Instant) {
        if let Some(agent) = self.write().get_mut(&id.into()) {
            agent.heard = now;
        }
    }

    /// Every agent's process, once.
    pub fn pids(&self) -> Vec<Pid> {
        let pids: BTreeSet<Pid> = self.read().keys().map(|id| id.pid).collect();
        pids.into_iter().collect()
    }

    /// Whether `pid`'s process only carries other machines' connections,
    /// as `CARRIERS` names them; `None` where no process is `pid`. Blocks
    /// on OS calls.
    pub fn carrier(&self, pid: Pid) -> Option<bool> {
        let procs = self.inner.system.processes();
        procs.get(&pid).map(|p| CARRIERS.contains(&p.name.as_str()))
    }

    pub fn knows(&self, id: impl Into<Id>) -> bool {
        self.read().contains_key(&id.into())
    }

    /// Register the agent behind an MCP connection: its process, and the
    /// label it gives itself, if any. `client` is its MCP client name,
    /// when the request carried one. Blocks on OS calls.
    pub fn add(&self, id: impl Into<Id>, client: Option<String>) {
        let Id { pid, label } = id.into();
        let procs = self.inner.system.processes();
        let Some((proc, started)) = procs.get(&pid).and_then(|p| Some((p, p.started?))) else {
            return;
        };
        let id = Id {
            pid,
            label: label.clone(),
        };
        if self.read().get(&id).is_some_and(|a| a.started == started) {
            return;
        }
        let name = client
            .filter(|n| !n.trim().is_empty())
            .or_else(|| self.inner.system.command_name(pid))
            .unwrap_or_else(|| proc.name.clone());
        let elsewhere = label.is_some() && CARRIERS.contains(&proc.name.as_str());
        let agent = self.resolved(
            &procs,
            Agent {
                pid,
                started,
                name,
                label,
                elsewhere,
                hosts: BTreeSet::new(),
                via: None,
                heard: Instant::now(),
            },
        );
        if self.insert(vec![agent]) {
            self.save();
        }
    }

    /// Drop agents that exited and re-resolve the rest, since multiplexer
    /// clients come and go. Blocks on OS calls.
    pub fn refresh(&self) {
        let known = self.agents();
        if known.is_empty() {
            return;
        }
        let procs = self.inner.system.processes();
        let (mut gone, mut moved) = (Vec::new(), Vec::new());
        for agent in known {
            if procs.get(&agent.pid).and_then(|p| p.started) != Some(agent.started) {
                gone.push(agent);
                continue;
            }
            let fresh = self.resolved(&procs, agent.clone());
            if fresh != agent {
                moved.push(fresh);
            }
        }
        let mut agents = self.write();
        let mut removed = false;
        for agent in gone {
            if agents
                .get(&agent.id())
                .is_some_and(|a| a.started == agent.started)
            {
                agents.remove(&agent.id());
                tracing::info!("agent {} (pid {}) went away", agent.name, agent.pid);
                removed = true;
            }
        }
        for agent in moved {
            if let Some(entry) = agents.get_mut(&agent.id())
                && entry.started == agent.started
            {
                tracing::debug!("{}", agent.describe());
                (entry.hosts, entry.via) = (agent.hosts, agent.via);
            }
        }
        drop(agents);
        if removed {
            self.save();
        }
    }

    /// Refresh every 2 s until the `Refresher` is dropped.
    pub fn spawn_refresher(&self) -> Refresher {
        let agents = self.clone();
        let (stop, stopped) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("say-agents".into())
            .spawn(move || {
                while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(REFRESH) {
                    agents.refresh();
                }
            })
            .expect("spawn agent refresher");
        Refresher {
            stop,
            thread: Some(thread),
        }
    }

    fn resolved(&self, procs: &Procs, agent: Agent) -> Agent {
        let Hosting { hosts, via } = resolve(procs, |pid| self.inner.system.app(pid), agent.pid);
        Agent {
            hosts,
            via,
            ..agent
        }
    }

    /// Add agents not yet known, replacing any older process on the same
    /// pid, and every agent of it. Returns whether anything changed.
    fn insert(&self, new: Vec<Agent>) -> bool {
        let mut agents = self.write();
        let mut changed = false;
        for agent in new {
            let older = |a: &Agent| a.pid == agent.pid && a.started != agent.started;
            if agents.get(&agent.id()).is_some_and(|a| !older(a)) {
                continue;
            }
            agents.retain(|_, a| {
                if older(a) {
                    tracing::info!("agent {} (pid {}) went away", a.name, a.pid);
                }
                !older(a)
            });
            tracing::info!("{}", agent.describe());
            agents.insert(agent.id(), agent);
            changed = true;
        }
        changed
    }

    /// Restore saved agents whose process still runs with the same start
    /// time. Leaves the file alone; the next change rewrites it.
    fn load(&self) {
        let Some(path) = &self.inner.store else {
            return;
        };
        let saved: Vec<Agent> = match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                tracing::warn!("ignoring {}: {e}", path.display());
                Vec::new()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                tracing::warn!("reading {}: {e}", path.display());
                return;
            }
        };
        let procs = self.inner.system.processes();
        let alive = saved
            .into_iter()
            .filter(|a| procs.get(&a.pid).and_then(|p| p.started) == Some(a.started))
            .map(|a| self.resolved(&procs, a))
            .collect();
        self.insert(alive);
    }

    fn save(&self) {
        let Some(path) = &self.inner.store else {
            return;
        };
        let _saving = self
            .inner
            .saving
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let write = || -> anyhow::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("json.tmp");
            let unlabelled: Vec<_> = self
                .agents()
                .into_iter()
                .filter(|a| a.label.is_none())
                .collect();
            std::fs::write(&tmp, serde_json::to_vec_pretty(&unlabelled)?)?;
            std::fs::rename(&tmp, path)?;
            Ok(())
        };
        if let Err(e) = write() {
            tracing::warn!("saving {}: {e:#}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GHOSTTY: &str = "com.mitchellh.ghostty";
    const TERMINAL: &str = "com.apple.Terminal";
    const ANTIGRAVITY: &str = "com.google.antigravity";

    fn proc(ppid: Pid, name: &str) -> Proc {
        Proc {
            ppid,
            name: name.into(),
            started: Some(1000 + u64::from(ppid.unsigned_abs())),
        }
    }

    /// Ghostty (10) runs `login -> zsh -> claude` (13) and a herdr client
    /// (14). The herdr server (30), a child of launchd, runs `zsh -> agy`
    /// (32). Antigravity (20) runs its language server (21) directly.
    fn table() -> Procs {
        Procs::from([
            (10, proc(1, "ghostty")),
            (11, proc(10, "login")),
            (12, proc(11, "zsh")),
            (13, proc(12, "claude")),
            (14, proc(12, "herdr")),
            (20, proc(1, "antigravity")),
            (21, proc(20, "language_server")),
            (30, proc(1, "herdr")),
            (31, proc(30, "zsh")),
            (32, proc(31, "agy")),
        ])
    }

    fn apps(pid: Pid) -> Option<String> {
        match pid {
            10 => Some(GHOSTTY.into()),
            20 => Some(ANTIGRAVITY.into()),
            40 => Some(TERMINAL.into()),
            _ => None,
        }
    }

    fn hosted(hosts: &[&str], via: Option<&str>) -> Hosting {
        Hosting {
            hosts: hosts.iter().map(|h| h.to_string()).collect(),
            via: via.map(Into::into),
        }
    }

    #[test]
    fn direct_child_of_an_app_is_hosted_by_it() {
        assert_eq!(resolve(&table(), apps, 21), hosted(&[ANTIGRAVITY], None));
    }

    #[test]
    fn an_app_that_is_itself_the_agent_hosts_itself() {
        assert_eq!(resolve(&table(), apps, 20), hosted(&[ANTIGRAVITY], None));
    }

    #[test]
    fn nested_shells_are_climbed() {
        assert_eq!(resolve(&table(), apps, 13), hosted(&[GHOSTTY], None));
    }

    #[test]
    fn multiplexer_agent_is_hosted_where_a_client_runs() {
        assert_eq!(
            resolve(&table(), apps, 32),
            hosted(&[GHOSTTY], Some("herdr"))
        );
    }

    #[test]
    fn multiplexer_clients_in_two_apps_make_both_hosts() {
        let mut procs = table();
        procs.extend([
            (40, proc(1, "Terminal")),
            (41, proc(40, "login")),
            (42, proc(41, "zsh")),
            (43, proc(42, "herdr")),
        ]);
        assert_eq!(
            resolve(&procs, apps, 32),
            hosted(&[GHOSTTY, TERMINAL], Some("herdr"))
        );
    }

    #[test]
    fn a_shared_shell_is_not_mistaken_for_a_multiplexer() {
        // An orphaned shell, reparented to launchd directly, whose only
        // apparent "client" is really just ghostty's own unrelated zsh
        // (pid 12 in `table()`), which happens to share the executable.
        let mut procs = table();
        procs.extend([(60, proc(1, "zsh")), (61, proc(60, "codex"))]);
        assert_eq!(
            resolve(&procs, apps, 61),
            Hosting::default(),
            "zsh is not a multiplexer, so it must not borrow ghostty as a host"
        );
    }

    #[test]
    fn detached_multiplexer_hosts_nothing() {
        let mut procs = table();
        procs.remove(&14);
        assert_eq!(resolve(&procs, apps, 32), hosted(&[], Some("herdr")));
    }

    #[test]
    fn no_app_anywhere_hosts_nothing() {
        let procs = Procs::from([(50, proc(1, "cron")), (51, proc(50, "codex"))]);
        assert_eq!(
            resolve(&procs, apps, 51),
            Hosting::default(),
            "cron is not a multiplexer either"
        );
        // An orphaned agent is its own top: other copies of it are not clients.
        let procs = Procs::from([(52, proc(1, "claude")), (13, proc(12, "claude"))]);
        assert_eq!(resolve(&procs, apps, 52), Hosting::default());
        assert_eq!(resolve(&procs, apps, 99), Hosting::default(), "unknown pid");
    }

    /// A process table the tests can change under a live registry.
    #[derive(Clone)]
    struct Fake(Arc<Mutex<Procs>>);

    impl Fake {
        fn new() -> Self {
            Self(Arc::new(Mutex::new(table())))
        }

        fn edit(&self, f: impl FnOnce(&mut Procs)) {
            f(&mut self.0.lock().unwrap());
        }
    }

    impl System for Fake {
        fn processes(&self) -> Procs {
            self.0.lock().unwrap().clone()
        }

        fn app(&self, pid: Pid) -> Option<String> {
            apps(pid)
        }

        fn command_name(&self, pid: Pid) -> Option<String> {
            (pid == 13).then(|| "claude".into())
        }
    }

    #[test]
    fn no_agents_means_no_hosts() {
        let agents = AgentHosts::new(Fake::new());
        assert!(!agents.is_host(Some(GHOSTTY)));
        assert!(agents.hosts().is_empty());
    }

    #[test]
    fn a_connected_agent_makes_its_app_a_host() {
        let agents = AgentHosts::new(Fake::new());
        agents.add(13, None);
        assert!(agents.is_host(Some(GHOSTTY)));
        assert!(!agents.is_host(Some(ANTIGRAVITY)));
        assert!(!agents.is_host(None));
        assert_eq!(agents.hosts(), vec![GHOSTTY]);

        agents.add(21, None);
        assert_eq!(agents.hosts(), vec![ANTIGRAVITY, GHOSTTY], "sorted");
        agents.add(99, None);
        assert_eq!(agents.pids(), vec![13, 21], "unknown pids are ignored");
    }

    #[test]
    fn names_prefer_the_mcp_client_then_the_command() {
        let agents = AgentHosts::new(Fake::new());
        agents.add(13, None);
        agents.add(21, Some(" ".into()));
        agents.add(32, Some("agy".into()));
        let names: Vec<_> = agents.agents().into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["claude", "language_server", "agy"]);
    }

    #[test]
    fn refresh_drops_exited_agents() {
        let fake = Fake::new();
        let agents = AgentHosts::new(fake.clone());
        agents.add(13, None);
        agents.add(21, None);
        fake.edit(|p| {
            p.remove(&13);
        });
        agents.refresh();
        assert_eq!(agents.pids(), vec![21]);
        assert!(!agents.is_host(Some(GHOSTTY)));
    }

    #[test]
    fn refresh_drops_a_reused_pid() {
        let fake = Fake::new();
        let agents = AgentHosts::new(fake.clone());
        agents.add(13, None);
        fake.edit(|p| p.get_mut(&13).unwrap().started = Some(5));
        agents.refresh();
        assert!(!agents.knows(13));
        agents.add(13, None);
        assert_eq!(agents.agents()[0].started, 5, "the new process registers");
    }

    #[test]
    fn refresh_follows_multiplexer_clients() {
        let fake = Fake::new();
        let agents = AgentHosts::new(fake.clone());
        agents.add(32, None);
        assert_eq!(agents.hosts(), vec![GHOSTTY]);
        fake.edit(|p| {
            p.remove(&14);
        });
        agents.refresh();
        assert!(agents.hosts().is_empty(), "detached");
        assert!(agents.knows(32), "still connected");
        fake.edit(|p| {
            p.extend([
                (40, proc(1, "Terminal")),
                (41, proc(40, "login")),
                (42, proc(41, "zsh")),
                (43, proc(42, "herdr")),
            ])
        });
        agents.refresh();
        assert_eq!(agents.hosts(), vec![TERMINAL], "attached elsewhere");
    }

    #[test]
    fn saved_agents_survive_a_restart_unless_they_exited() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("callbox").join("agents.json");
        let fake = Fake::new();
        let before = AgentHosts::build(fake.clone(), Some(store.clone()));
        before.add(13, Some("claude-code".into()));
        before.add(21, None);
        before.add(32, None);
        assert!(store.exists());

        fake.edit(|p| {
            p.remove(&21);
            p.get_mut(&32).unwrap().started = Some(5);
        });
        let after = AgentHosts::build(fake, Some(store.clone()));
        after.load();
        let restored = after.agents();
        assert_eq!(restored.len(), 1, "exited and reused pids are dropped");
        assert_eq!(restored[0].pid, 13);
        assert_eq!(restored[0].name, "claude-code");
        assert_eq!(after.hosts(), vec![GHOSTTY], "hosts are resolved again");
    }

    #[test]
    fn a_corrupt_store_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("agents.json");
        std::fs::write(&store, "not json").unwrap();
        let agents = AgentHosts::build(Fake::new(), Some(store));
        agents.load();
        assert!(agents.agents().is_empty());
    }

    #[test]
    fn name_looks_up_a_connected_agent_by_pid() {
        let agents = AgentHosts::new(Fake::new());
        agents.add(13, Some("claude".into()));
        assert_eq!(agents.name(13), Some("claude".into()));
        assert_eq!(agents.name(999), None);
    }

    /// Ghostty's zsh (12) runs `ssh` (70), which forwards say's port from
    /// another machine.
    fn with_ssh(fake: &Fake) {
        fake.edit(|p| {
            p.insert(70, proc(12, "ssh"));
        });
    }

    fn labelled(pid: Pid, label: &str) -> Id {
        Id {
            pid,
            label: Some(label.into()),
        }
    }

    /// Each agent listed: its process, label, name and whether it is
    /// elsewhere.
    fn listed(agents: &AgentHosts) -> Vec<(Pid, Option<String>, String, bool)> {
        agents
            .agents()
            .into_iter()
            .map(|a| (a.pid, a.label, a.name, a.elsewhere))
            .collect()
    }

    #[test]
    fn ssh_carries_other_machines_connections_and_a_shell_none() {
        let fake = Fake::new();
        with_ssh(&fake);
        fake.edit(|p| {
            p.insert(71, proc(1, "sshd-session"));
        });
        let agents = AgentHosts::new(fake);
        assert_eq!(agents.carrier(70), Some(true));
        assert_eq!(agents.carrier(71), Some(true));
        assert_eq!(agents.carrier(12), Some(false), "zsh");
        assert_eq!(agents.carrier(4_242), None, "no such process");
    }

    #[test]
    fn a_label_makes_an_agent_of_its_own() {
        let fake = Fake::new();
        with_ssh(&fake);
        let agents = AgentHosts::new(fake);
        agents.add(70, None);
        agents.add(labelled(70, "rig/t3"), Some("claude-code".into()));
        agents.add(labelled(70, "rig/t4"), Some("agy".into()));
        agents.add(labelled(70, "rig/t3"), Some("again".into()));
        agents.add(labelled(13, "t1"), Some("claude-code".into()));
        let label = |l: &str| Some(l.to_string());
        assert_eq!(
            listed(&agents),
            [
                (13, label("t1"), "claude-code".into(), false),
                (70, None, "ssh".into(), false),
                (70, label("rig/t3"), "claude-code".into(), true),
                (70, label("rig/t4"), "agy".into(), true),
            ],
            "through ssh, a labelled agent is elsewhere; without a label, as before"
        );
        assert_eq!(agents.name(labelled(70, "rig/t4")), Some("agy".into()));
        assert_eq!(agents.name(70), Some("ssh".into()));
        assert!(agents.knows(labelled(70, "rig/t3")));
        assert!(!agents.knows(labelled(70, "rig/t9")));
        assert_eq!(agents.pids(), [13, 70]);
        assert_eq!(agents.hosts(), [GHOSTTY]);
    }

    #[test]
    fn labelled_agents_go_with_their_process() {
        let fake = Fake::new();
        with_ssh(&fake);
        let agents = AgentHosts::new(fake.clone());
        agents.add(labelled(70, "rig/t3"), Some("claude-code".into()));
        agents.add(labelled(70, "rig/t4"), Some("agy".into()));
        agents.add(13, None);
        fake.edit(|p| {
            p.remove(&70);
        });
        agents.refresh();
        assert_eq!(agents.pids(), [13]);
    }

    #[test]
    fn labelled_agents_are_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("agents.json");
        let fake = Fake::new();
        with_ssh(&fake);
        let before = AgentHosts::build(fake.clone(), Some(store.clone()));
        before.add(13, Some("claude-code".into()));
        before.add(labelled(70, "rig/t3"), Some("claude-code".into()));
        let after = AgentHosts::build(fake, Some(store));
        after.load();
        assert_eq!(listed(&after), [(13, None, "claude-code".into(), false)]);
    }

    #[test]
    fn describe_names_the_label_and_where_it_is() {
        let fake = Fake::new();
        with_ssh(&fake);
        let agents = AgentHosts::new(fake);
        agents.add(labelled(70, "rig/t3"), Some("claude-code".into()));
        assert_eq!(
            agents.agents()[0].describe(),
            "agent claude-code (pid 70, rig/t3, over ssh) hosted by com.mitchellh.ghostty"
        );
    }

    /// Each agent listed as of `now`, by process and label.
    fn shown(agents: &AgentHosts, now: Instant) -> Vec<(Pid, Option<String>)> {
        agents
            .listed_at(now)
            .into_iter()
            .map(|a| (a.pid, a.label))
            .collect()
    }

    #[test]
    fn an_agent_elsewhere_is_listed_while_heard_from() {
        let fake = Fake::new();
        with_ssh(&fake);
        let agents = AgentHosts::new(fake);
        agents.add(70, None);
        agents.add(labelled(70, "rig/t3"), Some("claude-code".into()));
        agents.add(labelled(13, "t1"), Some("claude-code".into()));
        agents.add(13, None);
        let now = Instant::now();
        let label = |l: &str| Some(l.to_string());
        let all = [
            (13, None),
            (13, label("t1")),
            (70, None),
            (70, label("rig/t3")),
        ];
        assert_eq!(
            shown(&agents, now + LISTED_FOR - Duration::from_secs(1)),
            all
        );

        let quiet = now + LISTED_FOR;
        assert_eq!(
            shown(&agents, quiet),
            [(13, None), (13, label("t1")), (70, None)],
            "only the one elsewhere goes quiet; a local one is its process"
        );
        assert_eq!(agents.agents().len(), 4, "kept, not forgotten");
        assert_eq!(agents.hosts(), [GHOSTTY]);
        let unlisted = agents.agent(labelled(70, "rig/t3")).expect("still known");
        assert_eq!(unlisted.name, "claude-code", "speaks under its name");
        assert_eq!(unlisted.label, label("rig/t3"));

        agents.heard_at(labelled(70, "rig/t3"), quiet);
        assert_eq!(
            shown(&agents, quiet + Duration::from_secs(1)),
            all,
            "listed again once heard from"
        );
    }

    #[test]
    fn hearing_from_an_unknown_agent_adds_nothing() {
        let fake = Fake::new();
        with_ssh(&fake);
        let agents = AgentHosts::new(fake);
        agents.heard(labelled(70, "rig/t3"));
        assert!(agents.agents().is_empty());
    }

    #[test]
    fn an_unlisted_agent_still_goes_with_its_process() {
        let fake = Fake::new();
        with_ssh(&fake);
        let agents = AgentHosts::new(fake.clone());
        agents.add(labelled(70, "rig/t3"), Some("claude-code".into()));
        assert!(agents.listed_at(Instant::now() + LISTED_FOR).is_empty());
        fake.edit(|p| {
            p.remove(&70);
        });
        agents.refresh();
        assert!(!agents.knows(labelled(70, "rig/t3")));
    }

    #[test]
    fn the_refresher_stops_when_dropped() {
        let agents = AgentHosts::default();
        let started = std::time::Instant::now();
        drop(agents.spawn_refresher());
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(
            Arc::strong_count(&agents.inner),
            1,
            "its thread let go of the agents"
        );
    }

    #[test]
    fn describe_names_the_hosts_and_multiplexer() {
        let agents = AgentHosts::new(Fake::new());
        agents.add(32, Some("agy".into()));
        assert_eq!(
            agents.agents()[0].describe(),
            "agent agy (pid 32) hosted by com.mitchellh.ghostty via herdr"
        );
    }
}
