//! `callbox config`'s state and what each key does to it. No terminal and no
//! I/O: `update` returns effects for the loop to carry out, and the loop
//! reports back through `written` and `previewed`.

use super::stats;
use super::status;
use crate::daemon::protocol::DaemonStatus;
use listen::tui::app as listen_app;
use say::config::{Overrides, Settings};
use say::mute::Window;
use say::settings::{self, Kind, Os, SETTINGS, Setting, Value};
use say::vocabulary::Vocabulary;
use say::voices::{self, Voice};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The status while previews cannot reach the daemon.
pub const NOT_RUNNING: &str = "previews off: callbox is not running";

/// The one-line warning for the status area when the running daemon
/// watches `daemon` rather than `screen`, the file this screen is
/// editing; `None` when they agree. `XDG_CONFIG_HOME` differing between
/// the shell that launched the daemon and the one running `callbox config`
/// is the usual cause.
pub fn config_mismatch(screen: &Path, daemon: &Path) -> Option<String> {
    (screen != daemon).then(|| format!("the running daemon watches {}", daemon.display()))
}

/// A key, as the screen understands it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    /// Tab or Shift-Tab.
    Tab,
    Esc,
    /// ⌫.
    Backspace,
    /// `p`.
    Play,
    /// `r`: cycles the Stats tab's date range.
    Range,
    /// Ctrl-C.
    Quit,
}

/// What the screen shows and the keys go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// The tab's settings with their values.
    List,
    /// The choices for the setting under the list's cursor.
    Picker,
    /// The tab bar, reached with ↑ from the list's first row.
    Tabs,
    /// The Stats tab's own sub-tab row (Overview, Agents), reached with
    /// ↑ from the top of its content.
    SubTabs,
    /// The Per agent tab's own list of agents, before one is drilled into.
    Agents,
}

/// Whose settings the screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    /// say's user settings, which every agent starts from.
    Agents,
    /// The current project's entry over them.
    Project,
    /// Each agent's own entry, over its project's and the user's.
    PerAgent,
    /// listen's settings, and what its daemon says: how you talk to them.
    You,
    /// The daemon, connected agents, config and models.
    Status,
    /// Agents' replies, read from the database.
    Stats,
}

/// Every tab in screen order; Project shows only inside a project.
pub const TABS: [Tab; 6] = [
    Tab::Agents,
    Tab::Project,
    Tab::PerAgent,
    Tab::You,
    Tab::Status,
    Tab::Stats,
];

impl Tab {
    /// Its name on the tab row.
    pub fn label(self) -> &'static str {
        match self {
            Tab::Agents => "Agents",
            Tab::Project => "Project",
            Tab::PerAgent => "Per agent",
            Tab::You => "You",
            Tab::Status => "Status",
            Tab::Stats => "Stats",
        }
    }
}

/// What the loop should do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Save `value` under `key` in the user settings.
    Write {
        key: &'static str,
        value: Value,
    },
    /// Save `value` under `key` in `scope`'s entry.
    WriteEntry {
        scope: Scope,
        key: &'static str,
        value: Value,
    },
    /// Remove `key` from `scope`'s entry.
    Unset {
        scope: Scope,
        key: &'static str,
    },
    /// Have `voice` introduce itself through the daemon at `volume`.
    Preview {
        voice: &'static Voice,
        volume: f64,
    },
    /// Save `setting` into the file's `[listen]` table.
    Listen(listen_app::Setting),
    Quit,
}

/// An entry in the user file over the user settings.
#[derive(Debug, Clone, PartialEq)]
pub enum Scope {
    /// The project's, by its directory as the file writes it.
    Project(String),
    /// The agent's, by its name.
    Agent(String),
}

/// How a preview went.
#[derive(Debug, Clone, PartialEq)]
pub enum Previewed {
    /// Queued.
    Played,
    NotRunning,
    Failed(String),
}

/// The project `callbox config` was started in.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    /// Its directory as the file writes it, such as `~/code/website`.
    pub dir: String,
    /// What its entry sets; nothing when it has none.
    pub overrides: Overrides,
}

/// One row on the Per agent tab's list: an agent connected now, one named
/// in the file, or both, sorted by name.
#[derive(Debug, Clone, PartialEq)]
pub struct Agent {
    /// As `/health` names it, or as the file's `[agents.<name>]` header
    /// spells it; the two are matched exactly.
    pub name: String,
    /// Whether it is connected to the daemon right now.
    pub connected: bool,
    /// What its entry sets; nothing when it has none.
    pub overrides: Overrides,
}

/// What set the current status, so clearing it only clears what set it:
/// a successful write does not clear a startup warning, and a played
/// preview does not clear a write error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Start,
    Write,
    Preview,
}

pub struct App {
    /// The system whose words the screen speaks. The Mac's until `on`
    /// says which.
    pub os: Os,
    /// The user file's settings as last read.
    pub saved: Settings,
    pub project: Option<Project>,
    /// The file's own `[agents.<name>]` entries, as last read;
    /// `connected` is always false here, `agents` below carries the
    /// live flag.
    pub named_agents: Vec<Agent>,
    /// The Per agent tab's list: every name connected now or in
    /// `named_agents`, sorted, recomputed whenever either changes.
    pub agents: Vec<Agent>,
    /// The agent drilled into, by name so a re-sort while it is open
    /// never points at the wrong one; `None` on the list itself.
    pub agent: Option<String>,
    pub tab: Tab,
    pub focus: Focus,
    /// The cursor in the list, an index into `rows()`.
    pub row: usize,
    /// The Per agent tab's own cursor, an index into `agents`.
    pub agent_row: usize,
    /// Every voice in screen order, and the cursor among them.
    pub voices: Vec<&'static Voice>,
    pub voice_row: usize,
    /// Where a number's slider is; saved only on Enter.
    pub slider: f64,
    /// The quiet hours in their picker, or none; saved only on Enter.
    pub hours: Option<Window>,
    /// Whether the picker's cursor is on their end, not their start.
    pub hours_end: bool,
    pub status: Option<String>,
    source: Option<Source>,
    /// What `/health` last said; polled on every tab, since the "Muted"
    /// note beside the title and everything the Status tab shows both
    /// come from it.
    pub health: status::Health,
    /// What the daemon last said on its socket, for the Status tab's
    /// Daemon section and the You tab's; `None` when nothing answers.
    pub daemon: Option<DaemonStatus>,
    /// The user's vocabulary, for the Status tab's count of the terms
    /// that say how they are pronounced.
    pub vocabulary: Vocabulary,
    /// Where models are cached, for the Status tab's Models section;
    /// `None` without a home directory.
    pub cache_dir: Option<PathBuf>,
    /// The Stats tab's own sub-tab: Overview or Agents.
    pub stats_tab: stats::Tab,
    /// The Stats tab's date range, cycled with `r`.
    pub stats_range: stats::Range,
    /// The Agents sub-tab's scroll offset over its agent cards; unused,
    /// and always 0, on Overview.
    pub stats_scroll: usize,
    /// The daily rollups the Stats tab is built from, as last polled.
    pub stats_data: stats::Data,
    /// `stats_data` as the Overview and Agents sub-tabs show it, built
    /// once a poll rather than on every frame.
    pub stats_overview: stats::Overview,
    pub stats_agents: stats::AgentsView,
    /// listen's settings, hosted on the You tab: its own cursor and
    /// mode, fed listen's keys while that tab's list has focus.
    pub listen: listen_app::App,
    /// What the daemon says of listen, and listen's files, as last
    /// gathered.
    pub listen_status: listen::tui::status::Status,
}

impl App {
    /// The screen for `saved`, opening on the Agents tab with the list
    /// focused. `status` is shown until something replaces it.
    pub fn new(saved: Settings, project: Option<Project>, status: Option<String>) -> Self {
        let voices: Vec<_> = voices::in_order().collect();
        let voice_row = position(&voices, saved.voice);
        let source = status.is_some().then_some(Source::Start);
        Self {
            os: Os::Mac,
            saved,
            project,
            named_agents: Vec::new(),
            agents: Vec::new(),
            agent: None,
            tab: Tab::Agents,
            focus: Focus::List,
            row: 0,
            agent_row: 0,
            voices,
            voice_row,
            slider: saved.volume,
            hours: saved.quiet_hours,
            hours_end: false,
            status,
            source,
            health: status::Health::default(),
            daemon: None,
            vocabulary: Vocabulary::default(),
            cache_dir: None,
            stats_tab: stats::Tab::default(),
            stats_range: stats::Range::default(),
            stats_scroll: 0,
            stats_data: stats::Data::default(),
            stats_overview: stats::Overview::default(),
            stats_agents: stats::AgentsView::default(),
            listen: listen_app::App::new(&listen::config::Config::default()),
            // Nothing yet: the first poll of the You tab fills it in.
            listen_status: listen::tui::status::Status {
                daemon: None,
                config_file: String::new(),
                vocabulary_file: String::new(),
                terms: 0,
                models: Vec::new(),
            },
        }
    }

    /// The screen as `os` words it.
    pub fn on(mut self, os: Os) -> Self {
        self.os = os;
        self
    }

    /// After a poll of `/health`.
    pub fn polled_health(&mut self, health: status::Health) {
        self.health = health;
        self.remerge_agents();
    }

    /// After a poll of the Stats tab's rollups.
    pub fn polled_stats(&mut self, data: stats::Data) {
        self.stats_overview = stats::overview(&data);
        self.stats_agents = stats::agents_view(&data);
        self.stats_data = data;
    }

    /// After a poll of the daemon's socket.
    pub fn polled_daemon(&mut self, daemon: Option<DaemonStatus>) {
        self.listen_status.daemon = status::listen_daemon(daemon.as_ref());
        self.daemon = daemon;
    }

    /// After a gathering of listen's files, which leaves what the daemon
    /// says of listen to `polled_daemon`.
    pub fn polled_listen(&mut self, status: listen::tui::status::Status) {
        self.listen_status = listen::tui::status::Status {
            daemon: self.listen_status.daemon.take(),
            ..status
        };
    }

    /// The file's own agent entries, replacing what was last read; set
    /// at startup and after every write. Recomputes `agents`.
    pub fn set_named_agents(&mut self, named_agents: Vec<Agent>) {
        self.named_agents = named_agents;
        self.remerge_agents();
    }

    /// Recomputes `agents`: every name in `named_agents` or connected
    /// now, sorted and deduplicated by name, each carrying its file
    /// entry if it has one and whether it is connected now.
    fn remerge_agents(&mut self) {
        let connected: BTreeSet<&str> = match &self.health {
            status::Health::Reachable(info) => {
                info.agents.iter().map(|a| a.name.as_str()).collect()
            }
            status::Health::Unreachable | status::Health::Held => Default::default(),
        };
        let mut names: BTreeSet<String> =
            self.named_agents.iter().map(|a| a.name.clone()).collect();
        names.extend(connected.iter().map(|&s| s.to_string()));
        // The agent drilled into stays listed until it is left, so its
        // rows never turn into the user's own under the cursor.
        names.extend(self.agent.clone());
        self.agents = names
            .into_iter()
            .map(|name| {
                let overrides = self
                    .named_agents
                    .iter()
                    .find(|a| a.name == name)
                    .map(|a| a.overrides)
                    .unwrap_or_default();
                Agent {
                    connected: connected.contains(name.as_str()),
                    name,
                    overrides,
                }
            })
            .collect();
        self.agent_row = self.agent_row.min(self.agents.len().saturating_sub(1));
    }

    /// Leaves the agent drilled into, dropping it from the list if
    /// nothing else lists it any more.
    fn close_agent(&mut self) {
        self.agent = None;
        self.remerge_agents();
    }

    /// Whether the list right now shows a scope that can set only the
    /// voice: a project's tab, or an agent drilled into on the Per agent tab.
    pub fn scoped(&self) -> bool {
        self.project_tab().is_some() || self.agent_tab().is_some()
    }

    /// The settings the tab lists: all of them, or on a project's tab or
    /// a drilled-into agent's, the ones either can set.
    pub fn rows(&self) -> Vec<&'static Setting> {
        let scoped = self.scoped();
        SETTINGS
            .iter()
            .copied()
            .filter(|s| s.per_project || !scoped)
            .collect()
    }

    /// The setting under the list's cursor.
    pub fn setting(&self) -> &'static Setting {
        self.rows()[self.row]
    }

    /// The project, when its tab is showing.
    pub fn project_tab(&self) -> Option<&Project> {
        self.project.as_ref().filter(|_| self.tab == Tab::Project)
    }

    /// The agent drilled into, when the Per agent tab shows it.
    pub fn agent_tab(&self) -> Option<&Agent> {
        if self.tab != Tab::PerAgent {
            return None;
        }
        let name = self.agent.as_deref()?;
        self.agents.iter().find(|a| a.name == name)
    }

    /// The entry whichever scope is showing right now edits: the project
    /// tab's, or the agent's drilled into on the Per agent tab.
    fn scope(&self) -> Option<Scope> {
        if let Some(project) = self.project_tab() {
            Some(Scope::Project(project.dir.clone()))
        } else {
            self.agent_tab().map(|a| Scope::Agent(a.name.clone()))
        }
    }

    /// What `scope`'s entry sets.
    fn scope_overrides(&self) -> Option<Overrides> {
        if let Some(project) = self.project_tab() {
            Some(project.overrides)
        } else {
            self.agent_tab().map(|a| a.overrides)
        }
    }

    /// What the current tab speaks with: the default settings, or the
    /// project's or agent's entry over them.
    pub fn settings(&self) -> Settings {
        match self.scope_overrides() {
            Some(overrides) => self.saved.overlay(overrides),
            None => self.saved,
        }
    }

    /// `setting`'s value on the current tab; `None` for a project or
    /// agent row its entry leaves at default.
    pub fn value(&self, setting: &Setting) -> Option<Value> {
        match self.scope_overrides() {
            Some(overrides) => setting.in_file(&overrides),
            None => Some(setting.of(&self.saved)),
        }
    }

    /// The picker's choice: the voice under its cursor, the number on
    /// its slider, or the hours in it.
    fn choice(&self) -> Value {
        match self.setting().kind {
            Kind::Voice => Value::Voice(self.voices[self.voice_row]),
            Kind::Number { .. } => Value::Number(self.slider),
            Kind::Hours => Value::Hours(self.hours),
        }
    }

    /// What `key` changes and asks for. Ctrl-C quits and Tab switches
    /// tabs from anywhere; everything else goes to whichever of the tab
    /// bar, the Status tab, or the tab's settings has focus.
    pub fn update(&mut self, key: Key) -> Vec<Effect> {
        match key {
            Key::Quit => return vec![Effect::Quit],
            Key::Tab => {
                self.switch();
                return vec![];
            }
            Key::Range if self.tab == Tab::Stats => {
                self.stats_range = self.stats_range.next();
                self.stats_scroll = 0;
                return vec![];
            }
            _ => {}
        }
        match self.focus {
            Focus::Tabs => self.update_tabs(key),
            Focus::Agents => self.update_agent_list(key),
            _ if self.tab == Tab::Status => self.update_status(key),
            _ if self.tab == Tab::Stats => self.update_stats(key),
            _ if self.tab == Tab::You => match listen_key(key) {
                Some(key) => self.update_listen(key),
                None => vec![],
            },
            _ => self.update_settings(key),
        }
    }

    /// Whether keys go to listen's settings right now: the You tab,
    /// with its list rather than the tab bar focused. The loop then maps
    /// them as listen does, so `q` quits as on its own list.
    pub fn listen_focused(&self) -> bool {
        self.tab == Tab::You && self.focus == Focus::List
    }

    /// `key` on listen's settings, its effects translated: a save is
    /// this screen's, ↑ off its first row reaches the tab bar, and its
    /// Esc and `q` quit as Esc does everywhere here.
    pub fn update_listen(&mut self, key: listen_app::Key) -> Vec<Effect> {
        let mut effects = Vec::new();
        for effect in self.listen.update(key) {
            match effect {
                listen_app::Effect::Save(setting) => effects.push(Effect::Listen(setting)),
                listen_app::Effect::Leave => self.focus = Focus::Tabs,
                listen_app::Effect::Quit => effects.push(Effect::Quit),
            }
        }
        effects
    }

    /// `key` on the tab bar: ←→ move the current tab, clamped at either
    /// end; ↓ or Enter goes back down to the list's first row; Esc
    /// quits, as it does on the list.
    fn update_tabs(&mut self, key: Key) -> Vec<Effect> {
        match key {
            Key::Esc => vec![Effect::Quit],
            Key::Left => {
                self.tab_left();
                vec![]
            }
            Key::Right => {
                self.tab_right();
                vec![]
            }
            Key::Down | Key::Enter => {
                self.close_agent();
                self.focus = if self.tab == Tab::PerAgent {
                    Focus::Agents
                } else {
                    Focus::List
                };
                self.row = 0;
                self.agent_row = 0;
                self.stats_scroll = 0;
                self.listen.cursor = 0;
                vec![]
            }
            _ => vec![],
        }
    }

    /// `key` on the Per agent tab's own list: ↑↓ move the cursor, ↑ from
    /// the top row moves focus to the tab bar; Enter drills into the
    /// agent under it, when there is one; Esc quits.
    fn update_agent_list(&mut self, key: Key) -> Vec<Effect> {
        match key {
            Key::Esc => vec![Effect::Quit],
            Key::Up if self.agent_row == 0 => {
                self.focus = Focus::Tabs;
                vec![]
            }
            Key::Up => {
                self.agent_row -= 1;
                vec![]
            }
            Key::Down => {
                self.agent_row = (self.agent_row + 1).min(self.agents.len().saturating_sub(1));
                vec![]
            }
            Key::Enter if !self.agents.is_empty() => {
                self.agent = Some(self.agents[self.agent_row].name.clone());
                self.focus = Focus::List;
                self.row = 0;
                vec![]
            }
            _ => vec![],
        }
    }

    /// `key` on the Status tab, which is read-only: ↑ moves focus to the
    /// tab bar and Esc quits.
    fn update_status(&mut self, key: Key) -> Vec<Effect> {
        match key {
            Key::Esc => vec![Effect::Quit],
            Key::Up => {
                self.focus = Focus::Tabs;
                vec![]
            }
            _ => vec![],
        }
    }

    /// `key` on the Stats tab: ←→ switch its sub-tab from the sub-tab
    /// row, ↑↓ scroll the Agents sub-tab's cards (Overview has nothing
    /// to scroll). ↑ from the top of the content, or from a sub-tab row
    /// already scrolled to the top, reaches the tab bar; ↓ or Enter from
    /// the sub-tab row returns to the content. Esc quits, as everywhere
    /// else.
    fn update_stats(&mut self, key: Key) -> Vec<Effect> {
        match (self.focus, key) {
            (_, Key::Esc) => vec![Effect::Quit],
            (Focus::SubTabs, Key::Left | Key::Right) => {
                self.stats_tab = self.stats_tab.toggle();
                self.stats_scroll = 0;
                vec![]
            }
            (Focus::SubTabs, Key::Up) => {
                self.focus = Focus::Tabs;
                vec![]
            }
            (Focus::SubTabs, Key::Down | Key::Enter) => {
                self.focus = Focus::List;
                vec![]
            }
            (Focus::List, Key::Up) if self.stats_scroll == 0 => {
                self.focus = Focus::SubTabs;
                vec![]
            }
            (Focus::List, Key::Up) => {
                self.stats_scroll -= 1;
                vec![]
            }
            (Focus::List, Key::Down) => {
                self.stats_scroll = (self.stats_scroll + 1).min(self.stats_agents_scroll_max());
                vec![]
            }
            _ => vec![],
        }
    }

    /// The furthest the Agents sub-tab can scroll: its last agent's
    /// index, so scrolling stops with it at the top rather than past it.
    /// Always 0 on Overview, which has nothing to scroll.
    fn stats_agents_scroll_max(&self) -> usize {
        if self.stats_tab == stats::Tab::Agents {
            self.stats_data.agents.len().saturating_sub(1)
        } else {
            0
        }
    }

    /// `key` on the Say or Project tab's settings, or a drilled-into
    /// agent's: the list or the picker for the setting under its cursor.
    /// ↑ from the list's first row moves focus to the tab bar; Esc on
    /// the list goes back to the Per agent tab's own list while drilled
    /// into an agent, else it quits.
    fn update_settings(&mut self, key: Key) -> Vec<Effect> {
        match (self.focus, key) {
            (Focus::List, Key::Esc) if self.agent_tab().is_some() => {
                self.close_agent();
                self.focus = Focus::Agents;
                vec![]
            }
            (Focus::List, Key::Esc) => vec![Effect::Quit],
            (Focus::Picker, Key::Backspace) if matches!(self.setting().kind, Kind::Hours) => {
                self.hours = None;
                vec![]
            }
            (_, Key::Backspace) => self.unset(),
            // A preview would play through whatever holds the port.
            (_, Key::Play) if self.health == status::Health::Held => {
                self.status = Some(format!(
                    "previews off: port {} is held by another service",
                    common::port()
                ));
                self.source = Some(Source::Preview);
                vec![]
            }
            (_, Key::Play) => vec![self.preview()],
            (Focus::List, Key::Up) => {
                if self.row == 0 {
                    self.focus = Focus::Tabs;
                } else {
                    self.row -= 1;
                }
                vec![]
            }
            (Focus::List, Key::Down) => {
                self.row = (self.row + 1).min(self.rows().len() - 1);
                vec![]
            }
            (Focus::List, Key::Enter) => {
                self.open();
                vec![]
            }
            (Focus::List, Key::Left | Key::Right | Key::Range) => vec![],
            (Focus::Picker, Key::Esc) => {
                self.focus = Focus::List;
                vec![]
            }
            (Focus::Picker, Key::Enter) => {
                self.focus = Focus::List;
                self.write(self.setting(), self.choice())
            }
            (Focus::Picker, key) => {
                self.browse(key);
                vec![]
            }
            (Focus::List, Key::Quit | Key::Tab) => {
                unreachable!("Key::Quit and Key::Tab are handled by update()")
            }
            (Focus::Tabs, _) => unreachable!("Focus::Tabs is handled by update_tabs"),
            (Focus::SubTabs, _) => {
                unreachable!("Focus::SubTabs only occurs on the Stats tab, handled by update_stats")
            }
            (Focus::Agents, _) => unreachable!("Focus::Agents is handled by update_agent_list"),
        }
    }

    /// After a write: `disk` is the user settings as the file now reads,
    /// `entry` what the project's entry there sets, `named_agents` every
    /// agent entry there now, `error` why the write failed.
    pub fn written(
        &mut self,
        disk: Settings,
        entry: Overrides,
        named_agents: Vec<Agent>,
        error: Option<String>,
    ) {
        self.saved = disk;
        if let Some(project) = &mut self.project {
            project.overrides = entry;
        }
        self.set_named_agents(named_agents);
        match error {
            Some(e) => {
                self.status = Some(e);
                self.source = Some(Source::Write);
            }
            None if self.source == Some(Source::Write) => {
                self.status = None;
                self.source = None;
            }
            None => {}
        }
    }

    /// After a preview.
    pub fn previewed(&mut self, previewed: Previewed) {
        match previewed {
            Previewed::Played if self.source == Some(Source::Preview) => {
                self.status = None;
                self.source = None;
            }
            Previewed::Played => {}
            Previewed::NotRunning => {
                self.status = Some(NOT_RUNNING.into());
                self.source = Some(Source::Preview);
            }
            Previewed::Failed(e) => {
                self.status = Some(e);
                self.source = Some(Source::Preview);
            }
        }
    }

    /// The picker for the setting under the cursor, on what the tab holds.
    fn open(&mut self) {
        self.focus = Focus::Picker;
        self.point_at(self.setting().of(&self.settings()));
    }

    /// Puts the picker's cursor, or its slider, on `value`; hours on
    /// their start, and where there are none, on a night to start from.
    fn point_at(&mut self, value: Value) {
        match value {
            Value::Voice(voice) => self.voice_row = position(&self.voices, voice),
            Value::Number(n) => self.slider = n,
            Value::Hours(hours) => {
                self.hours = hours.or(Some(Window::NIGHT));
                self.hours_end = false;
            }
        }
    }

    /// The tabs in screen order, `TABS` less Project outside a project.
    pub fn tab_sequence(&self) -> Vec<Tab> {
        TABS.into_iter()
            .filter(|&tab| tab != Tab::Project || self.project.is_some())
            .collect()
    }

    /// To the next tab, wrapping from the last back to the first, and
    /// down to the list, closing a picker, a drilled-into agent or
    /// listen's key picker or edit unsaved. A row the next tab lacks
    /// moves to its last.
    fn switch(&mut self) {
        let tabs = self.tab_sequence();
        let i = tabs.iter().position(|&t| t == self.tab).unwrap_or(0);
        self.tab = tabs[(i + 1) % tabs.len()];
        self.close_agent();
        self.listen.mode = listen_app::Mode::List;
        self.focus = if self.tab == Tab::PerAgent {
            Focus::Agents
        } else {
            Focus::List
        };
        self.agent_row = self.agent_row.min(self.agents.len().saturating_sub(1));
        self.row = self.row.min(self.rows().len() - 1);
    }

    /// One tab left, clamped at the first: no wrap.
    fn tab_left(&mut self) {
        let tabs = self.tab_sequence();
        if let Some(i) = tabs.iter().position(|&t| t == self.tab) {
            self.tab = tabs[i.saturating_sub(1)];
        }
    }

    /// One tab right, clamped at the last: no wrap.
    fn tab_right(&mut self) {
        let tabs = self.tab_sequence();
        if let Some(i) = tabs.iter().position(|&t| t == self.tab) {
            self.tab = tabs[(i + 1).min(tabs.len() - 1)];
        }
    }

    /// Saves `value` for `setting` on the current tab, unless it holds it
    /// already.
    fn write(&self, setting: &Setting, value: Value) -> Vec<Effect> {
        if self.value(setting) == Some(value) {
            return vec![];
        }
        let key = setting.key;
        vec![match self.scope() {
            Some(scope) => Effect::WriteEntry { scope, key, value },
            None => Effect::Write { key, value },
        }]
    }

    /// Sets the project or agent row under the cursor back to default.
    /// The picker's cursor, or its slider, moves to what the row falls
    /// back to: the default tab's.
    fn unset(&mut self) -> Vec<Effect> {
        let setting = self.setting();
        let (Some(scope), Some(overrides)) = (self.scope(), self.scope_overrides()) else {
            return vec![];
        };
        let effects = match setting.in_file(&overrides) {
            Some(_) => vec![Effect::Unset {
                scope,
                key: setting.key,
            }],
            None => vec![],
        };
        self.point_at(setting.of(&self.saved));
        effects
    }

    /// What `p` plays: the tab's voice at its volume, with the picker's
    /// choice in place of the setting it is for.
    fn preview(&self) -> Effect {
        let mut choice = Overrides::default();
        if self.focus == Focus::Picker {
            self.setting().put(&mut choice, self.choice());
        }
        let played = self.settings().overlay(choice);
        Effect::Preview {
            voice: played.voice,
            volume: played.volume,
        }
    }

    /// Moves the voice cursor with ↑↓, or the slider with ←→ and ↑↓; of
    /// hours, ←→ choose the start or the end and ↑↓ move it.
    fn browse(&mut self, key: Key) {
        match (self.setting().kind, key) {
            (Kind::Hours, Key::Left) => self.hours_end = false,
            (Kind::Hours, Key::Right) => self.hours_end = true,
            (Kind::Hours, Key::Up) => self.step_hours(HOURS_STEP),
            (Kind::Hours, Key::Down) => self.step_hours(-HOURS_STEP),
            (Kind::Voice, Key::Up) => self.voice_row = self.voice_row.saturating_sub(1),
            (Kind::Voice, Key::Down) => {
                self.voice_row = (self.voice_row + 1).min(self.voices.len() - 1);
            }
            (Kind::Number { min, max, step }, Key::Up | Key::Right) => {
                self.slider = stepped(self.slider, true, min, max, step);
            }
            (Kind::Number { min, max, step }, Key::Down | Key::Left) => {
                self.slider = stepped(self.slider, false, min, max, step);
            }
            _ => {}
        }
    }
}

impl App {
    /// Moves the end of the hours under the cursor by `minutes`, and once
    /// more where it meets the other: hours that start as they end are
    /// none. With none, a night comes back.
    fn step_hours(&mut self, minutes: i32) {
        let Some(mut window) = self.hours else {
            self.hours = Some(Window::NIGHT);
            return;
        };
        let (moved, other) = if self.hours_end {
            (&mut window.end, window.start)
        } else {
            (&mut window.start, window.end)
        };
        *moved = moved.plus(minutes);
        if *moved == other {
            *moved = moved.plus(minutes);
        }
        self.hours = Some(window);
    }
}

/// The minutes ↑ and ↓ move an end of the quiet hours by.
const HOURS_STEP: i32 = 15;

/// listen's key for one of this screen's, on the You tab: the arrows,
/// Enter and Esc are the same there, and nothing else does anything, so
/// `p` neither plays nor `r` cycles. Tab and Ctrl-C never reach here;
/// `update` takes them first.
fn listen_key(key: Key) -> Option<listen_app::Key> {
    Some(match key {
        Key::Up => listen_app::Key::Up,
        Key::Down => listen_app::Key::Down,
        Key::Left => listen_app::Key::Left,
        Key::Right => listen_app::Key::Right,
        Key::Enter => listen_app::Key::Enter,
        Key::Esc => listen_app::Key::Esc,
        Key::Backspace | Key::Play | Key::Range | Key::Tab | Key::Quit => return None,
    })
}

/// Where `voice` is in `voices`; the first row if it is not there.
fn position(voices: &[&'static Voice], voice: &Voice) -> usize {
    voices.iter().position(|v| v.id == voice.id).unwrap_or(0)
}

/// One `step` up or down from `current` on the grid that starts at `min`,
/// kept in `min..=max`. A value off the grid moves to the next grid point
/// that way.
fn stepped(current: f64, up: bool, min: f64, max: f64, step: f64) -> f64 {
    let at = (current - min) / step;
    let at = if (at - at.round()).abs() < 1e-6 {
        at.round()
    } else {
        at
    };
    let steps = if up {
        at.floor() + 1.0
    } else {
        at.ceil() - 1.0
    };
    settings::rounded((min + steps * step).clamp(min, max))
}

#[cfg(test)]
mod tests {
    use super::*;
    use say::language::Language;
    use say::settings;

    /// With a key of callbox's own on the You tab, as on a Mac, whatever
    /// system runs the tests.
    fn app() -> App {
        let mut app = App::new(Settings::default(), None, None);
        app.listen = listen_app::App::keyed(&listen::config::Config::default(), true);
        app
    }

    #[test]
    fn config_mismatch_warns_only_when_the_daemon_watches_another_file() {
        let mine = Path::new("/Users/me/.config/callbox/config.toml");
        assert_eq!(config_mismatch(mine, mine), None, "the same file");
        let other = Path::new("/Users/me/code/proj/.config/callbox/config.toml");
        assert_eq!(
            config_mismatch(mine, other),
            Some(format!("the running daemon watches {}", other.display()))
        );
    }

    /// The volume picker open, at `volume`.
    fn volume_app(volume: f64) -> App {
        let mut app = App::new(
            Settings {
                volume,
                ..Settings::default()
            },
            None,
            None,
        );
        app.update(Key::Down);
        app.update(Key::Enter);
        assert_eq!(app.focus, Focus::Picker);
        app
    }

    fn preview(voice: &'static Voice, volume: f64) -> Vec<Effect> {
        vec![Effect::Preview { voice, volume }]
    }

    /// The picker for the row `key` names open, over `saved`.
    fn picker_for(saved: Settings, key: &str) -> App {
        let mut app = App::new(saved, None, None);
        while app.setting().key != key {
            app.update(Key::Down);
        }
        app.update(Key::Enter);
        assert_eq!(app.focus, Focus::Picker);
        app
    }

    #[test]
    fn the_default_tab_lists_voice_volume_and_quiet_hours() {
        let keys: Vec<_> = app().rows().iter().map(|s| s.key).collect();
        assert_eq!(keys, ["voice", "volume", "quiet_hours"]);
    }

    /// The quiet hours picker open, over `hours` as the file writes them.
    fn hours_app(hours: &str) -> App {
        let saved = Settings {
            quiet_hours: say::mute::hours(hours).unwrap(),
            ..Settings::default()
        };
        picker_for(saved, "quiet_hours")
    }

    /// The effect of saving quiet hours as the file writes them.
    fn hours_written(hours: &str) -> Vec<Effect> {
        vec![Effect::Write {
            key: "quiet_hours",
            value: Value::Hours(say::mute::hours(hours).unwrap()),
        }]
    }

    #[test]
    fn quiet_hours_open_on_what_is_saved_or_from_off_on_a_night() {
        let mut app = hours_app("off");
        assert_eq!(app.hours, Some(Window::NIGHT));
        assert_eq!(app.update(Key::Enter), hours_written("22:00-07:00"));
        assert_eq!(app.focus, Focus::List);

        let mut app = hours_app("23:00-06:30");
        assert_eq!(app.hours, say::mute::hours("23:00-06:30").unwrap());
        assert!(app.update(Key::Enter).is_empty(), "as saved: no write");
    }

    #[test]
    fn up_and_down_move_an_end_of_quiet_hours_and_left_and_right_choose_it() {
        let mut app = hours_app("22:00-07:00");
        for key in [Key::Up, Key::Down, Key::Down, Key::Right, Key::Down] {
            assert!(app.update(key).is_empty(), "{key:?}: no write per step");
        }
        assert_eq!(app.hours, say::mute::hours("21:45-06:45").unwrap());
        app.update(Key::Left);
        app.update(Key::Up);
        assert_eq!(app.update(Key::Enter), hours_written("22:00-06:45"));

        let mut app = hours_app("23:45-00:15");
        app.update(Key::Up);
        assert_eq!(
            app.hours,
            say::mute::hours("00:00-00:15").unwrap(),
            "round midnight"
        );
        app.update(Key::Up);
        assert_eq!(
            app.hours,
            say::mute::hours("00:30-00:15").unwrap(),
            "past the other end: hours that start as they end are none"
        );
        app.update(Key::Esc);
        assert_eq!(app.focus, Focus::List);
    }

    #[test]
    fn backspace_turns_quiet_hours_off_and_an_arrow_brings_a_night_back() {
        let mut app = hours_app("23:00-06:30");
        assert!(app.update(Key::Backspace).is_empty());
        assert_eq!(app.hours, None);
        assert_eq!(app.update(Key::Enter), hours_written("off"));

        let mut app = hours_app("23:00-06:30");
        app.update(Key::Backspace);
        app.update(Key::Down);
        assert_eq!(app.hours, Some(Window::NIGHT));
    }

    #[test]
    fn the_project_tab_has_no_volume_row() {
        let mut app = project_app(Settings::default(), Overrides::default());
        app.update(Key::Down);
        assert_eq!(app.setting().key, "volume", "the default tab");
        app.update(Key::Tab);
        assert_eq!(app.setting().key, "voice", "the last row on this one");
        let keys: Vec<_> = app.rows().iter().map(|s| s.key).collect();
        assert_eq!(keys, ["voice"]);
        app.update(Key::Down);
        assert_eq!(app.row, 0, "no row past the voice");
        app.update(Key::Tab);
        assert_eq!(app.tab, Tab::PerAgent, "the next tab in the cycle");
        app.update(Key::Tab);
        assert_eq!(app.tab, Tab::You);
        app.update(Key::Tab);
        assert_eq!(app.tab, Tab::Status);
        app.update(Key::Tab);
        assert_eq!(app.tab, Tab::Stats);
        app.update(Key::Tab);
        assert_eq!(app.tab, Tab::Agents);
        assert_eq!(app.setting().key, "voice");
        app.update(Key::Down);
        assert_eq!(app.setting().key, "volume");
    }

    #[test]
    fn the_voice_picker_opens_on_the_saved_voice() {
        let mut app = app();
        assert!(app.update(Key::Enter).is_empty());
        assert_eq!(app.focus, Focus::Picker);
        assert_eq!(app.voices[app.voice_row].id, "charles");
    }

    #[test]
    fn voices_are_the_cursor_rows_in_language_order() {
        let app = app();
        assert_eq!(app.voices.len(), 21, "no header rows among them");
        assert_eq!(app.voices[0].language, Some(Language::English));
        assert_eq!(app.voices[20].language, Some(Language::Dutch));
    }

    #[test]
    fn browsing_plays_nothing_and_writes_nothing() {
        let mut app = app();
        app.update(Key::Enter);
        for key in [Key::Down, Key::Down, Key::Up, Key::Down] {
            assert!(app.update(key).is_empty(), "{key:?}");
        }
        assert!(app.update(Key::Esc).is_empty());
        assert_eq!(app.saved.voice.id, "charles");
    }

    #[test]
    fn p_plays_the_voice_under_the_cursor_at_the_tab_s_volume() {
        let mut app = App::new(
            Settings {
                volume: 0.5,
                ..Settings::default()
            },
            None,
            None,
        );
        app.update(Key::Enter);
        app.update(Key::Down);
        let browsed = app.voices[app.voice_row];
        assert_ne!(browsed.id, "charles");
        assert_eq!(app.update(Key::Play), preview(browsed, 0.5));
        assert_eq!(app.focus, Focus::Picker, "playing keeps the picker open");
    }

    #[test]
    fn the_cursor_stops_at_either_end() {
        let mut app = app();
        app.update(Key::Enter);
        app.voice_row = 0;
        assert!(app.update(Key::Up).is_empty());
        assert_eq!(app.voice_row, 0);
        app.voice_row = app.voices.len() - 1;
        assert!(app.update(Key::Down).is_empty());
        assert_eq!(app.voice_row, app.voices.len() - 1);
    }

    #[test]
    fn enter_chooses_the_voice_under_the_cursor_and_goes_back() {
        let mut app = app();
        app.update(Key::Enter);
        assert!(app.update(Key::Enter).is_empty(), "already saved");
        assert_eq!(app.focus, Focus::List);
        app.update(Key::Enter);
        app.update(Key::Down);
        let voice = app.voices[app.voice_row];
        assert_eq!(
            app.update(Key::Enter),
            vec![Effect::Write {
                key: "voice",
                value: Value::Voice(voice)
            }]
        );
        assert_eq!(app.focus, Focus::List);
        assert_eq!(app.row, 0, "still on the voice row");
    }

    #[test]
    fn esc_goes_back_from_the_voices_without_a_change() {
        let mut app = app();
        app.update(Key::Enter);
        app.update(Key::Down);
        assert!(app.update(Key::Esc).is_empty());
        assert_eq!(app.focus, Focus::List);
    }

    #[test]
    fn the_slider_moves_without_saving_and_enter_saves_it() {
        let mut app = volume_app(0.5);
        assert_eq!(app.slider, 0.5);
        assert!(app.update(Key::Right).is_empty(), "no write per step");
        assert!(app.update(Key::Up).is_empty());
        assert_eq!(app.slider, 0.6);
        for key in [Key::Down, Key::Left, Key::Left] {
            assert!(app.update(key).is_empty(), "{key:?}");
        }
        assert_eq!(app.slider, 0.45);
        assert_eq!(
            app.update(Key::Enter),
            vec![Effect::Write {
                key: "volume",
                value: Value::Number(0.45)
            }]
        );
        assert_eq!((app.focus, app.row), (Focus::List, 1), "on the volume row");
    }

    #[test]
    fn esc_leaves_the_slider_without_saving() {
        let mut app = volume_app(0.5);
        app.update(Key::Right);
        assert!(app.update(Key::Esc).is_empty());
        assert_eq!((app.focus, app.row), (Focus::List, 1), "on the volume row");
        app.update(Key::Enter);
        assert_eq!(app.slider, 0.5, "it opens on the saved volume again");
    }

    #[test]
    fn enter_on_an_unmoved_slider_saves_nothing() {
        let mut app = volume_app(0.5);
        assert!(app.update(Key::Enter).is_empty());
        assert_eq!(app.focus, Focus::List);
    }

    #[test]
    fn p_plays_the_slider_s_volume_in_the_tab_s_voice() {
        let mut app = volume_app(0.5);
        app.update(Key::Right);
        assert_eq!(
            app.update(Key::Play),
            preview(voices::default_voice(), 0.55)
        );
        assert_eq!(app.focus, Focus::Picker);
        assert_eq!(app.saved.volume, 0.5, "playing saves nothing");
    }

    #[test]
    fn p_plays_the_volume_slider_and_enter_saves_it() {
        let mut app = picker_for(Settings::default(), "volume");
        app.update(Key::Left);
        assert_eq!(
            app.update(Key::Play),
            vec![Effect::Preview {
                voice: voices::default_voice(),
                volume: 0.75,
            }]
        );
        assert_eq!(app.saved.volume, 0.8, "playing saves nothing");
        assert_eq!(
            app.update(Key::Enter),
            vec![Effect::Write {
                key: "volume",
                value: Value::Number(0.75)
            }]
        );
    }

    #[test]
    fn the_slider_stops_at_its_range() {
        let mut app = volume_app(1.0);
        app.update(Key::Up);
        assert_eq!(app.slider, 1.0);
        let mut app = volume_app(0.1);
        app.update(Key::Left);
        assert_eq!(app.slider, 0.1);
    }

    #[test]
    fn a_number_off_the_grid_moves_to_the_next_step() {
        assert_eq!(stepped(0.53, true, 0.1, 1.0, 0.05), 0.55);
        assert_eq!(stepped(0.53, false, 0.1, 1.0, 0.05), 0.5);
        assert_eq!(stepped(0.5, true, 0.1, 1.0, 0.05), 0.55);
        assert_eq!(stepped(0.6, false, 0.1, 1.0, 0.05), 0.55);
        assert_eq!(stepped(0.98, true, 0.1, 1.0, 0.05), 1.0);
        // `volume = 1` in the file parses as 1.0.
        let mut app = volume_app(1.0);
        app.update(Key::Down);
        assert_eq!(
            app.update(Key::Enter),
            vec![Effect::Write {
                key: "volume",
                value: Value::Number(0.95)
            }]
        );
    }

    #[test]
    fn esc_quits_from_the_settings_and_ctrl_c_from_anywhere() {
        let mut app = app();
        assert_eq!(app.update(Key::Esc), vec![Effect::Quit]);
        app.update(Key::Enter);
        assert_eq!(app.update(Key::Quit), vec![Effect::Quit]);
        assert!(app.update(Key::Esc).is_empty());
        assert_eq!(app.focus, Focus::List);
    }

    #[test]
    fn arrows_neither_open_nor_close_a_picker() {
        let mut app = app();
        assert!(app.update(Key::Right).is_empty());
        assert!(app.update(Key::Left).is_empty());
        assert_eq!(app.focus, Focus::List, "→ does not open");
        app.update(Key::Enter);
        let row = app.voice_row;
        assert!(app.update(Key::Left).is_empty());
        assert!(app.update(Key::Right).is_empty());
        assert_eq!(app.focus, Focus::Picker, "← does not close");
        assert_eq!(app.voice_row, row, "nor move the voice cursor");
        let mut volume = volume_app(0.8);
        volume.update(Key::Left);
        assert_eq!(
            (volume.focus, volume.slider),
            (Focus::Picker, 0.75),
            "← adjusts the volume"
        );
    }

    #[test]
    fn a_failed_write_shows_why_and_keeps_what_is_on_disk() {
        let mut app = volume_app(0.8);
        app.update(Key::Right);
        app.update(Key::Enter);
        app.written(
            Settings::default(),
            Overrides::default(),
            Vec::new(),
            Some("cannot replace config.toml".into()),
        );
        assert_eq!(app.saved.volume, 0.8);
        assert_eq!(app.status.as_deref(), Some("cannot replace config.toml"));
        app.written(
            Settings {
                volume: 0.85,
                ..Settings::default()
            },
            Overrides::default(),
            Vec::new(),
            None,
        );
        assert_eq!(app.status, None);
    }

    #[test]
    fn previews_are_off_until_one_plays() {
        let mut app = app();
        app.previewed(Previewed::NotRunning);
        assert_eq!(app.status.as_deref(), Some(NOT_RUNNING));
        app.written(Settings::default(), Overrides::default(), Vec::new(), None);
        assert_eq!(
            app.status.as_deref(),
            Some(NOT_RUNNING),
            "a write does not clear it"
        );
        app.previewed(Previewed::Played);
        assert_eq!(app.status, None);
        app.previewed(Previewed::Failed("preview failed".into()));
        assert_eq!(app.status.as_deref(), Some("preview failed"));
    }

    /// A preview would reach whatever holds the port, a PSST say, and
    /// play through it.
    #[test]
    fn a_preview_is_refused_while_another_service_holds_the_port() {
        let mut app = app();
        app.polled_health(status::Health::Held);
        assert_eq!(app.update(Key::Play), Vec::<Effect>::new());
        let status = app.status.clone().unwrap();
        assert!(status.starts_with("previews off: port "), "{status}");
        assert!(status.ends_with("is held by another service"), "{status}");

        app.polled_health(status::Health::Unreachable);
        assert_eq!(app.update(Key::Play).len(), 1, "a preview goes out again");
    }

    #[test]
    fn a_startup_warning_survives_a_successful_write() {
        let mut app = App::new(Settings::default(), None, Some("bad key: ignored".into()));
        app.written(Settings::default(), Overrides::default(), Vec::new(), None);
        assert_eq!(app.status.as_deref(), Some("bad key: ignored"));
    }

    #[test]
    fn a_failed_preview_status_clears_when_a_preview_plays() {
        let mut app = app();
        app.previewed(Previewed::Failed("preview failed".into()));
        assert_eq!(app.status.as_deref(), Some("preview failed"));
        app.previewed(Previewed::Played);
        assert_eq!(app.status, None);
    }

    const WEBSITE: &str = "~/code/website";

    fn voice(id: &str) -> &'static Voice {
        voices::find(id).unwrap()
    }

    /// The screen in `~/code/website`, whose entry sets `overrides`, over
    /// the default `saved`.
    fn project_app(saved: Settings, overrides: Overrides) -> App {
        let project = Project {
            dir: WEBSITE.into(),
            overrides,
        };
        App::new(saved, Some(project), None)
    }

    fn michael() -> Overrides {
        Overrides {
            voice: Some(voice("michael")),
            ..Overrides::default()
        }
    }

    #[test]
    fn the_screen_opens_on_the_default_tab_and_tab_cycles_through_status() {
        let mut app = project_app(Settings::default(), Overrides::default());
        assert_eq!((app.tab, app.focus), (Tab::Agents, Focus::List));
        assert!(app.update(Key::Tab).is_empty());
        assert_eq!(
            (app.tab, app.focus),
            (Tab::Project, Focus::List),
            "tab does not open a picker"
        );
        app.update(Key::Tab);
        assert_eq!(app.tab, Tab::PerAgent);
        assert_eq!(
            app.focus,
            Focus::Agents,
            "its own list, not the settings one"
        );
        app.update(Key::Tab);
        assert_eq!((app.tab, app.focus), (Tab::You, Focus::List));
        app.update(Key::Tab);
        assert_eq!(app.tab, Tab::Status);
        app.update(Key::Tab);
        assert_eq!(app.tab, Tab::Stats);
        app.update(Key::Tab);
        assert_eq!(app.tab, Tab::Agents, "wraps back around");
    }

    #[test]
    fn tab_cycles_default_agents_and_status_without_a_project() {
        let mut app = app();
        assert!(app.update(Key::Tab).is_empty());
        assert_eq!((app.tab, app.focus), (Tab::PerAgent, Focus::Agents));
        app.update(Key::Tab);
        assert_eq!((app.tab, app.focus), (Tab::You, Focus::List));
        app.update(Key::Tab);
        assert_eq!((app.tab, app.focus), (Tab::Status, Focus::List));
        app.update(Key::Tab);
        assert_eq!(app.tab, Tab::Stats);
        app.update(Key::Tab);
        assert_eq!(app.tab, Tab::Agents);
    }

    #[test]
    fn tab_switches_from_a_picker_and_closes_it_unsaved() {
        let mut app = project_app(Settings::default(), Overrides::default());
        app.update(Key::Enter);
        app.update(Key::Down);
        assert!(app.update(Key::Tab).is_empty(), "nothing saved");
        assert_eq!((app.tab, app.focus), (Tab::Project, Focus::List));
        app.update(Key::Enter);
        assert_eq!(
            app.voices[app.voice_row].id, "charles",
            "the browse is forgotten"
        );
    }

    #[test]
    fn tab_from_a_picker_switches_to_agents_without_a_project() {
        let mut app = app();
        app.update(Key::Enter);
        assert_eq!(app.focus, Focus::Picker);
        assert!(app.update(Key::Tab).is_empty());
        assert_eq!((app.tab, app.focus), (Tab::PerAgent, Focus::Agents));
    }

    #[test]
    fn the_screen_opens_with_the_list_focused() {
        assert_eq!(app().focus, Focus::List);
        assert_eq!(
            project_app(Settings::default(), Overrides::default()).focus,
            Focus::List
        );
    }

    #[test]
    fn up_from_the_list_s_first_row_moves_focus_to_the_tab_bar() {
        let mut app = app();
        assert!(app.update(Key::Up).is_empty());
        assert_eq!(app.focus, Focus::Tabs, "already on the first row");
    }

    #[test]
    fn up_off_the_first_row_just_navigates() {
        let mut app = app();
        app.update(Key::Down);
        assert_eq!(app.row, 1);
        assert!(app.update(Key::Up).is_empty());
        assert_eq!(
            (app.row, app.focus),
            (0, Focus::List),
            "not the tab bar yet"
        );
    }

    #[test]
    fn on_the_tab_bar_left_and_right_move_the_tab_clamped_at_either_end() {
        let mut app = project_app(Settings::default(), Overrides::default());
        app.update(Key::Up);
        assert_eq!(app.focus, Focus::Tabs);
        assert!(app.update(Key::Left).is_empty(), "already on the first tab");
        assert_eq!(app.tab, Tab::Agents);
        app.update(Key::Right);
        assert_eq!(app.tab, Tab::Project);
        app.update(Key::Right);
        assert_eq!(app.tab, Tab::PerAgent);
        app.update(Key::Right);
        assert_eq!(app.tab, Tab::You);
        app.update(Key::Right);
        assert_eq!(app.tab, Tab::Status);
        app.update(Key::Right);
        assert_eq!(app.tab, Tab::Stats);
        assert!(app.update(Key::Right).is_empty(), "already on the last tab");
        assert_eq!(app.tab, Tab::Stats, "no wrap");
        app.update(Key::Left);
        assert_eq!(app.tab, Tab::Status);
        app.update(Key::Left);
        assert_eq!(app.tab, Tab::You);
        app.update(Key::Left);
        assert_eq!(app.tab, Tab::PerAgent);
        app.update(Key::Left);
        assert_eq!(app.tab, Tab::Project);
        app.update(Key::Left);
        assert_eq!(app.tab, Tab::Agents);
        app.update(Key::Left);
        assert_eq!(app.tab, Tab::Agents, "no wrap at the start either");
    }

    #[test]
    fn down_or_enter_on_the_tab_bar_returns_to_the_list_s_first_row() {
        for key in [Key::Down, Key::Enter] {
            let mut app = app();
            app.update(Key::Up); // to the tab bar
            app.update(Key::Right); // to Agents
            app.update(Key::Right); // to Listen
            app.update(Key::Right); // to Status
            assert_eq!((app.tab, app.focus), (Tab::Status, Focus::Tabs));
            assert!(app.update(key).is_empty(), "{key:?}");
            assert_eq!((app.tab, app.focus), (Tab::Status, Focus::List));
        }
    }

    #[test]
    fn down_or_enter_on_the_tab_bar_over_agents_opens_its_own_list() {
        for key in [Key::Down, Key::Enter] {
            let mut app = app();
            app.update(Key::Up); // to the tab bar
            app.update(Key::Right); // to Agents
            assert_eq!((app.tab, app.focus), (Tab::PerAgent, Focus::Tabs));
            assert!(app.update(key).is_empty(), "{key:?}");
            assert_eq!((app.tab, app.focus), (Tab::PerAgent, Focus::Agents));
        }
    }

    #[test]
    fn esc_on_the_tab_bar_quits_same_as_the_list() {
        let mut app = app();
        app.update(Key::Up);
        assert_eq!(app.focus, Focus::Tabs);
        assert_eq!(app.update(Key::Esc), vec![Effect::Quit]);
    }

    #[test]
    fn listen_s_tab_comes_after_the_agents() {
        assert_eq!(
            TABS.map(Tab::label),
            ["Agents", "Project", "Per agent", "You", "Status", "Stats"]
        );
    }

    /// `app` on the You tab, its list focused.
    fn to_listen(mut app: App) -> App {
        while app.tab != Tab::You {
            app.update(Key::Tab);
        }
        assert_eq!(app.focus, Focus::List);
        app
    }

    #[test]
    fn on_listen_s_tab_the_keys_change_listen_s_settings() {
        let mut app = to_listen(app());
        // Below Key and Sounds, and Language where there is one.
        let rows = listen_app::rows();
        let at = rows
            .iter()
            .position(|row| *row == listen_app::Row::BackgroundVolume);
        for _ in 0..at.unwrap() {
            assert!(app.update(Key::Down).is_empty());
        }
        assert_eq!(app.listen.row(), listen_app::Row::BackgroundVolume);
        assert_eq!(
            app.update(Key::Right),
            vec![Effect::Listen(listen_app::Setting::BackgroundVolume(100))]
        );
        assert_eq!(app.listen.background_volume, 100);
    }

    #[test]
    fn up_from_listen_s_first_row_reaches_the_tab_row() {
        let mut app = to_listen(app());
        assert!(app.update(Key::Up).is_empty());
        assert_eq!((app.tab, app.focus), (Tab::You, Focus::Tabs));
        assert!(app.update(Key::Down).is_empty());
        assert_eq!(app.focus, Focus::List, "back down to listen's rows");
    }

    #[test]
    fn listen_s_esc_and_q_quit_from_its_list() {
        let mut escaped = to_listen(app());
        assert_eq!(escaped.update(Key::Esc), vec![Effect::Quit]);
        let mut quit = to_listen(app());
        assert_eq!(
            quit.update_listen(listen_app::Key::Char('q')),
            vec![Effect::Quit]
        );
    }

    #[test]
    fn tab_from_listen_s_picker_closes_it_unsaved() {
        let mut app = to_listen(app());
        app.update(Key::Enter);
        assert_eq!(app.listen.mode, listen_app::Mode::Picker(0));
        app.update(Key::Down);
        assert!(app.update(Key::Tab).is_empty());
        assert_eq!((app.tab, app.focus), (Tab::Status, Focus::List));
        assert_eq!(app.listen.mode, listen_app::Mode::List);
        assert_eq!(app.listen.key, listen::config::Key::RightCommand);
    }

    #[test]
    fn tab_still_switches_from_the_tab_bar() {
        let mut app = app();
        app.update(Key::Up);
        assert_eq!(app.focus, Focus::Tabs);
        assert!(app.update(Key::Tab).is_empty());
        assert_eq!((app.tab, app.focus), (Tab::PerAgent, Focus::Agents));
    }

    /// `app` on the Status tab, cycling through Agents first when there
    /// is no project.
    fn to_status(mut app: App) -> App {
        while app.tab != Tab::Status {
            app.update(Key::Tab);
        }
        app
    }

    #[test]
    fn up_from_the_status_tab_reaches_the_tab_bar() {
        let mut app = to_status(app());
        assert!(app.update(Key::Up).is_empty());
        assert_eq!(app.focus, Focus::Tabs);
        assert!(app.update(Key::Down).is_empty());
        assert_eq!((app.tab, app.focus), (Tab::Status, Focus::List));
    }

    /// The Status tab only shows: no key but Esc, which quits, and ↑,
    /// which leaves for the tab bar, does anything there.
    #[test]
    fn the_status_tab_is_read_only() {
        let mut app = to_status(app());
        app.polled_health(connected(&["codex"]));
        for key in [
            Key::Down,
            Key::Enter,
            Key::Left,
            Key::Right,
            Key::Backspace,
            Key::Play,
            Key::Range,
        ] {
            assert!(app.update(key).is_empty(), "{key:?}");
            assert_eq!((app.tab, app.focus), (Tab::Status, Focus::List), "{key:?}");
        }
        assert_eq!(app.update(Key::Esc), vec![Effect::Quit]);
    }

    #[test]
    fn polled_health_updates_the_app_s_health() {
        let mut app = app();
        assert_eq!(app.health, status::Health::Unreachable);
        let health = connected(&[]);
        app.polled_health(health.clone());
        assert_eq!(app.health, health);
    }

    #[test]
    fn a_screen_is_the_mac_s_until_told_which_system_it_is_on() {
        assert_eq!(app().os, Os::Mac);
        for os in [Os::Linux, Os::Windows] {
            assert_eq!(app().on(os).os, os);
        }
    }

    #[test]
    fn project_rows_its_entry_leaves_out_are_default() {
        let saved = Settings {
            voice: voice("paul"),
            ..Settings::default()
        };
        let mut app = project_app(saved, michael());
        assert_eq!(app.value(&settings::VOICE), Some(Value::Voice(saved.voice)));
        app.update(Key::Tab);
        assert_eq!(
            app.value(&settings::VOICE),
            Some(Value::Voice(voice("michael")))
        );
        let mut app = project_app(saved, Overrides::default());
        app.update(Key::Tab);
        assert_eq!(app.value(&settings::VOICE), None);
    }

    #[test]
    fn the_default_tab_edits_the_default_settings_with_a_project_too() {
        let mut app = project_app(Settings::default(), michael());
        app.update(Key::Enter);
        assert_eq!(app.voices[app.voice_row].id, "charles", "not the project's");
        app.update(Key::Down);
        let browsed = app.voices[app.voice_row];
        assert_eq!(
            app.update(Key::Enter),
            vec![Effect::Write {
                key: "voice",
                value: Value::Voice(browsed)
            }]
        );
    }

    #[test]
    fn a_project_voice_picker_opens_on_the_voice_its_agents_use() {
        let saved = Settings {
            voice: voice("paul"),
            ..Settings::default()
        };
        for (overrides, want) in [(michael(), "michael"), (Overrides::default(), "paul")] {
            let mut app = project_app(saved, overrides);
            app.update(Key::Tab);
            app.update(Key::Enter);
            assert_eq!(app.voices[app.voice_row].id, want);
        }
    }

    #[test]
    fn choosing_a_project_voice_writes_its_entry() {
        let mut app = project_app(Settings::default(), Overrides::default());
        app.update(Key::Tab);
        app.update(Key::Enter);
        let write = |voice| {
            vec![Effect::WriteEntry {
                scope: Scope::Project(WEBSITE.into()),
                key: "voice",
                value: Value::Voice(voice),
            }]
        };
        assert_eq!(
            app.update(Key::Enter),
            write(voices::default_voice()),
            "the default voice, pinned to the project"
        );
        let pinned = Overrides {
            voice: Some(voices::default_voice()),
            ..Overrides::default()
        };
        app.written(Settings::default(), pinned, Vec::new(), None);
        app.update(Key::Enter);
        assert!(app.update(Key::Enter).is_empty(), "already its voice");
        app.update(Key::Enter);
        app.update(Key::Down);
        let browsed = app.voices[app.voice_row];
        assert_eq!(app.update(Key::Enter), write(browsed));
        assert_eq!(app.saved, Settings::default(), "the default stays");
    }

    #[test]
    fn p_in_the_list_plays_the_tab_s_voice() {
        let saved = Settings {
            voice: voice("paul"),
            volume: 0.5,
            quiet_hours: None,
        };
        let mut app = project_app(saved, michael());
        assert_eq!(app.update(Key::Play), preview(voice("paul"), 0.5));
        app.update(Key::Down);
        assert_eq!(
            app.update(Key::Play),
            preview(voice("paul"), 0.5),
            "whichever row"
        );
        app.update(Key::Tab);
        assert_eq!(app.update(Key::Play), preview(voice("michael"), 0.5));
        assert_eq!(app.focus, Focus::List);
    }

    #[test]
    fn project_previews_use_the_browsed_voice_at_the_user_s_volume() {
        let saved = Settings {
            voice: voice("paul"),
            volume: 0.5,
            quiet_hours: None,
        };
        let mut app = project_app(saved, michael());
        app.update(Key::Tab);
        app.update(Key::Enter);
        app.update(Key::Down);
        let browsed = app.voices[app.voice_row];
        assert_eq!(app.update(Key::Play), preview(browsed, 0.5));
    }

    #[test]
    fn backspace_sets_a_project_row_back_to_default_from_the_list_or_a_picker() {
        let mut app = project_app(Settings::default(), michael());
        assert!(
            app.update(Key::Backspace).is_empty(),
            "not on the default tab"
        );
        app.update(Key::Tab);
        let unset = vec![Effect::Unset {
            scope: Scope::Project(WEBSITE.into()),
            key: "voice",
        }];
        assert_eq!(app.update(Key::Backspace), unset);
        app.update(Key::Enter);
        app.update(Key::Down);
        assert_eq!(app.update(Key::Backspace), unset);
        assert_eq!(app.focus, Focus::Picker, "the picker stays open");
        assert_eq!(
            app.voices[app.voice_row].id, "charles",
            "on the default voice"
        );
        app.written(Settings::default(), Overrides::default(), Vec::new(), None);
        assert!(app.update(Key::Backspace).is_empty(), "already default");
    }

    #[test]
    fn backspace_in_a_default_voice_picker_moves_it_back() {
        let mut app = project_app(Settings::default(), Overrides::default());
        app.update(Key::Tab);
        app.update(Key::Enter);
        app.update(Key::Down);
        assert!(app.update(Key::Backspace).is_empty(), "nothing to unset");
        assert_eq!(app.voices[app.voice_row].id, "charles");
    }

    #[test]
    fn backspace_in_the_voice_picker_moves_the_cursor_to_the_default_voice() {
        let saved = Settings {
            voice: voice("paul"),
            ..Settings::default()
        };
        let mut app = project_app(saved, michael());
        app.update(Key::Tab);
        app.update(Key::Enter);
        app.update(Key::Down);
        app.update(Key::Backspace);
        assert_eq!(app.voices[app.voice_row].id, "paul");
        assert_eq!(app.focus, Focus::Picker, "the picker stays open");
    }

    /// The Default tab's app, moved onto the Stats tab.
    fn stats_tab_app() -> App {
        let mut app = app();
        while app.tab != Tab::Stats {
            app.update(Key::Tab);
        }
        app
    }

    #[test]
    fn r_cycles_the_stats_range_and_resets_the_scroll() {
        let mut app = stats_tab_app();
        app.stats_scroll = 2;
        assert_eq!(app.stats_range, stats::Range::AllTime);
        assert!(app.update(Key::Range).is_empty());
        assert_eq!(app.stats_range, stats::Range::Last7);
        assert_eq!(
            app.stats_scroll, 0,
            "a new range starts scrolled to the top"
        );
        app.update(Key::Range);
        assert_eq!(app.stats_range, stats::Range::Last30);
        app.update(Key::Range);
        assert_eq!(app.stats_range, stats::Range::AllTime, "wraps");
    }

    #[test]
    fn r_off_the_stats_tab_does_nothing() {
        let mut app = app();
        assert!(app.update(Key::Range).is_empty());
        assert_eq!(app.stats_range, stats::Range::AllTime);
    }

    #[test]
    fn up_from_stats_content_reaches_the_sub_tab_row_then_the_tab_bar() {
        let mut app = stats_tab_app();
        assert_eq!(app.focus, Focus::List);
        assert!(app.update(Key::Up).is_empty());
        assert_eq!(app.focus, Focus::SubTabs, "the sub-tab row first");
        assert!(app.update(Key::Up).is_empty());
        assert_eq!(app.focus, Focus::Tabs, "then the main tab bar");
    }

    #[test]
    fn down_or_enter_from_the_sub_tab_row_returns_to_the_content() {
        for key in [Key::Down, Key::Enter] {
            let mut app = stats_tab_app();
            app.update(Key::Up);
            assert_eq!(app.focus, Focus::SubTabs);
            assert!(app.update(key).is_empty(), "{key:?}");
            assert_eq!(app.focus, Focus::List);
        }
    }

    #[test]
    fn left_right_on_the_sub_tab_row_toggles_overview_and_agents() {
        let mut app = stats_tab_app();
        app.update(Key::Up);
        assert_eq!(app.stats_tab, stats::Tab::Overview);
        app.update(Key::Right);
        assert_eq!(app.stats_tab, stats::Tab::Agents);
        app.update(Key::Right);
        assert_eq!(
            app.stats_tab,
            stats::Tab::Overview,
            "only two, so it just flips"
        );
        app.update(Key::Left);
        assert_eq!(app.stats_tab, stats::Tab::Agents);
    }

    #[test]
    fn overview_has_nothing_to_scroll_so_up_always_reaches_the_sub_tab_row() {
        let mut app = stats_tab_app();
        app.stats_data.agents = vec![stats_agent("claude")];
        assert!(
            app.update(Key::Down).is_empty(),
            "nothing to scroll down to"
        );
        assert_eq!(app.stats_scroll, 0);
        assert!(app.update(Key::Up).is_empty());
        assert_eq!(app.focus, Focus::SubTabs);
    }

    fn stats_agent(name: &str) -> say::store::AgentTotal {
        say::store::AgentTotal {
            agent: name.into(),
            replies: 1,
            played_ms: 1_000,
            share: 1.0,
        }
    }

    #[test]
    fn down_scrolls_the_agents_sub_tab_and_up_climbs_back_to_the_sub_tab_row() {
        let mut app = stats_tab_app();
        app.update(Key::Up);
        app.update(Key::Right);
        app.update(Key::Down);
        app.stats_data.agents = (0..4).map(|i| stats_agent(&format!("agent{i}"))).collect();
        assert_eq!(app.stats_tab, stats::Tab::Agents);
        assert_eq!(app.focus, Focus::List);

        app.update(Key::Down);
        assert_eq!(app.stats_scroll, 1);
        app.update(Key::Down);
        assert_eq!(app.stats_scroll, 2);
        for _ in 0..5 {
            app.update(Key::Down);
        }
        assert_eq!(app.stats_scroll, 3, "stops at the last agent");

        app.update(Key::Up);
        assert_eq!(app.stats_scroll, 2);
        app.update(Key::Up);
        app.update(Key::Up);
        assert_eq!(app.stats_scroll, 0);
        assert_eq!(app.focus, Focus::List, "still in the content");
        app.update(Key::Up);
        assert_eq!(
            app.focus,
            Focus::SubTabs,
            "one more reaches the sub-tab row"
        );
    }

    /// A reachable `/health` naming `names` as connected agents.
    fn connected(names: &[&str]) -> status::Health {
        status::Health::Reachable(status::Info {
            pid: 1,
            version: "1".into(),
            state: "idle".into(),
            muted: false,
            unmute_in_secs: None,
            unmute_at: None,
            quiet_hours: false,
            agents: names
                .iter()
                .map(|&name| status::AgentRow {
                    name: name.into(),
                    project: None,
                    voice: "charles".into(),
                })
                .collect(),
        })
    }

    fn named(name: &str, overrides: Overrides) -> Agent {
        Agent {
            name: name.into(),
            connected: false,
            overrides,
        }
    }

    #[test]
    fn agents_are_every_connected_or_named_agent_sorted_by_name() {
        let mut app = app();
        app.set_named_agents(vec![
            named("codex", michael()),
            named("zed", Overrides::default()),
        ]);
        app.polled_health(connected(&["agy", "codex"]));
        let names: Vec<_> = app.agents.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["agy", "codex", "zed"], "sorted, deduplicated");
        let by_name = |name| app.agents.iter().find(|a| a.name == name).unwrap();
        assert!(by_name("agy").connected, "connected, not named");
        assert_eq!(by_name("agy").overrides, Overrides::default());
        assert!(by_name("codex").connected, "both");
        assert_eq!(by_name("codex").overrides, michael());
        assert!(!by_name("zed").connected, "named, not connected");
    }

    #[test]
    fn the_agents_tab_opens_on_its_own_list_and_enter_drills_into_one() {
        let mut app = app();
        app.set_named_agents(vec![named("codex", michael())]);
        while app.tab != Tab::PerAgent {
            app.update(Key::Tab);
        }
        assert_eq!(app.focus, Focus::Agents);
        assert!(app.agent_tab().is_none(), "on the list, not drilled in");
        assert!(app.update(Key::Enter).is_empty());
        assert_eq!((app.tab, app.focus), (Tab::PerAgent, Focus::List));
        assert_eq!(app.agent_tab().unwrap().name, "codex");
        assert_eq!(app.rows().len(), 1, "the voice only");
        assert_eq!(
            app.value(&settings::VOICE),
            Some(Value::Voice(voice("michael")))
        );
    }

    #[test]
    fn enter_on_an_empty_agent_list_does_nothing() {
        let mut app = app();
        while app.tab != Tab::PerAgent {
            app.update(Key::Tab);
        }
        assert!(app.agents.is_empty());
        assert!(app.update(Key::Enter).is_empty());
        assert_eq!(app.focus, Focus::Agents, "still on the list");
    }

    #[test]
    fn esc_from_a_drilled_agent_goes_back_to_its_list_not_quit() {
        let mut app = app();
        app.set_named_agents(vec![named("codex", michael())]);
        while app.tab != Tab::PerAgent {
            app.update(Key::Tab);
        }
        app.update(Key::Enter);
        assert!(app.agent_tab().is_some());
        assert!(app.update(Key::Esc).is_empty(), "back, not Effect::Quit");
        assert_eq!((app.tab, app.focus), (Tab::PerAgent, Focus::Agents));
        assert!(app.agent_tab().is_none());
    }

    #[test]
    fn an_open_agent_nothing_lists_any_more_stays_open_until_left() {
        let mut app = app();
        app.set_named_agents(vec![named("codex", michael())]);
        while app.tab != Tab::PerAgent {
            app.update(Key::Tab);
        }
        app.update(Key::Enter);
        // Its entry is emptied and it is not connected: nothing lists it.
        app.set_named_agents(vec![]);
        assert_eq!(
            app.agent_tab().map(|a| a.name.as_str()),
            Some("codex"),
            "still its settings, not the defaults"
        );
        assert!(app.update(Key::Esc).is_empty(), "back, not Effect::Quit");
        assert!(app.agents.is_empty(), "gone once left");
    }

    #[test]
    fn writing_an_agent_row_saves_its_own_entry() {
        let mut app = app();
        app.set_named_agents(vec![named("codex", Overrides::default())]);
        while app.tab != Tab::PerAgent {
            app.update(Key::Tab);
        }
        app.update(Key::Enter); // drill into codex
        app.update(Key::Enter); // open the voice picker
        app.update(Key::Down);
        let browsed = app.voices[app.voice_row];
        assert_eq!(
            app.update(Key::Enter),
            vec![Effect::WriteEntry {
                scope: Scope::Agent("codex".into()),
                key: "voice",
                value: Value::Voice(browsed),
            }]
        );
    }

    #[test]
    fn esc_quits_from_every_focus_on_the_stats_tab() {
        let mut content = stats_tab_app();
        assert_eq!(content.update(Key::Esc), vec![Effect::Quit]);
        let mut sub_tabs = stats_tab_app();
        sub_tabs.update(Key::Up);
        assert_eq!(sub_tabs.update(Key::Esc), vec![Effect::Quit]);
    }

    #[test]
    fn unsetting_an_agent_row_clears_its_entry() {
        let mut app = app();
        app.set_named_agents(vec![named("codex", michael())]);
        while app.tab != Tab::PerAgent {
            app.update(Key::Tab);
        }
        app.update(Key::Enter);
        assert_eq!(
            app.update(Key::Backspace),
            vec![Effect::Unset {
                scope: Scope::Agent("codex".into()),
                key: "voice",
            }]
        );
        assert_eq!(
            app.voices[app.voice_row].id, "charles",
            "back to the default"
        );
    }

    #[test]
    fn a_disconnected_named_agent_stays_reachable_by_name_after_a_reorder() {
        let mut app = app();
        app.set_named_agents(vec![named("zed", michael())]);
        app.polled_health(connected(&["zed"]));
        while app.tab != Tab::PerAgent {
            app.update(Key::Tab);
        }
        app.update(Key::Enter);
        assert_eq!(app.agent_tab().unwrap().name, "zed");
        // A new agent connects, sorting before "zed"; the drilled name
        // still resolves correctly rather than trusting a stale index.
        app.polled_health(connected(&["agy", "zed"]));
        assert_eq!(app.agent_tab().unwrap().name, "zed");
        assert_eq!(
            app.value(&settings::VOICE),
            Some(Value::Voice(voice("michael")))
        );
    }
}
