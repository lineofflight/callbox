//! Per-project and per-agent settings. An agent working in a directory the
//! user file has a `[projects."<dir>"]` entry for, or under one, speaks
//! with that entry's `voice`, key by key over the user settings, and with
//! the entry's own `vocabulary` before the user's; a `[agents.<name>]`
//! entry for the agent's own name, matched exactly, goes over the voice
//! in turn. The file is read again whenever it changes, so an edit
//! applies from the agent's next `say` without restarting say.

use crate::agents::{Pid, os};
use crate::config::{Agent, Config, Project, Settings};
use crate::vocabulary::Respelling;
use common::project::canonical;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

/// The entry for a process working in `cwd`: the one whose directory is
/// `cwd` or its nearest parent. `cwd` is canonicalised first, as each
/// entry's directory was. Blocks on the file system.
pub fn nearest<'a>(projects: &'a [Project], cwd: &Path) -> Option<&'a Project> {
    longest(projects, &canonical(cwd))
}

/// As `nearest`, for a `cwd` already canonical: the entry whose directory
/// is the longest that `cwd` is or is under, compared component by
/// component. Touches nothing but memory.
fn longest<'a>(projects: &'a [Project], cwd: &Path) -> Option<&'a Project> {
    common::project::nearest(projects.iter().map(|p| (&p.path, p)), cwd)
}

/// Where an effective value comes from: the agent's own entry, its
/// project's, or the default (the user's settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Agent,
    Project,
    Default,
}

impl Source {
    /// As `/health` reports it.
    pub fn code(self) -> &'static str {
        match self {
            Source::Agent => "agent",
            Source::Project => "project",
            Source::Default => "default",
        }
    }
}

/// The settings an agent speaks with; the project entry behind them, its
/// directory as written in the file; the agent's own entry's name, when
/// one matches it exactly; and where the effective voice specifically
/// comes from, cheap to tell apart since it falls out of the same
/// matching.
#[derive(Debug, Clone, PartialEq)]
pub struct Effective {
    pub settings: Settings,
    pub project: Option<String>,
    /// The agent's working directory, canonical, with or without a project.
    pub folder: Option<String>,
    pub agent: Option<String>,
    pub voice_source: Source,
    /// How the project's own vocabulary says its terms, each as its
    /// respelling: none with no project, or none of its own.
    pub said: Arc<[Respelling]>,
}

/// Enough to tell that a file changed without reading it. The inode
/// catches a rename over the file within one mtime tick. Windows gives
/// none, so a rewrite of the same length within one tick goes unseen
/// there until the file next changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    #[cfg(unix)]
    inode: u64,
}

impl Stamp {
    pub(crate) fn of(file: &Path) -> Option<Self> {
        let meta = std::fs::metadata(file).ok()?;
        Some(Self {
            modified: meta.modified().ok(),
            len: meta.len(),
            #[cfg(unix)]
            inode: std::os::unix::fs::MetadataExt::ino(&meta),
        })
    }
}

type CwdOf = dyn Fn(Pid) -> Option<PathBuf> + Send + Sync;

/// The user settings and the project and agent entries, and the file they
/// are read again from when it changes; `None` for fixed ones. The stamp
/// is `None` until the file has been checked once, so a first check always
/// reads it even when the file turns out to be absent, rather than mistake
/// "never checked" for "checked and unchanged".
struct Loaded {
    settings: Settings,
    projects: Vec<Project>,
    agents: Vec<Agent>,
    character: Option<String>,
    file: Option<(PathBuf, Option<Option<Stamp>>)>,
}

/// Each agent's effective settings: the user file's, with the entry of the
/// agent's project over them, and the agent's own entry over that.
pub struct Projects {
    loaded: Mutex<Loaded>,
    /// What `~` in the entries expands against.
    home: Option<PathBuf>,
    /// The user's voices folder, scanned before each read of the file so
    /// it can name a voice made since; `None` scans nothing.
    voices: Option<PathBuf>,
    cwd: Box<CwdOf>,
}

impl Projects {
    /// Starts from `config`, looks up each agent's real working directory,
    /// and reads the user file again whenever it changes.
    pub fn live(config: &Config) -> Self {
        let projects = Self {
            voices: Some(common::paths::voices_dir()),
            ..Self::new(config, crate::config::home(), os::cwd)
        };
        match crate::config::path() {
            Some(file) => projects.watching(file),
            None => projects,
        }
    }

    /// `config`'s user settings and project entries, which stay as they
    /// are. `home` is what `~` expands against once a file is watched;
    /// `cwd` finds an agent's working directory, `None` when it cannot.
    pub fn new(
        config: &Config,
        home: Option<PathBuf>,
        cwd: impl Fn(Pid) -> Option<PathBuf> + Send + Sync + 'static,
    ) -> Self {
        Self {
            loaded: Mutex::new(Loaded {
                settings: config.settings(),
                projects: config.projects.clone(),
                agents: config.agents.clone(),
                character: config.character.clone(),
                file: None,
            }),
            home,
            voices: None,
            cwd: Box::new(cwd),
        }
    }

    /// These projects, with the settings and entries read again from
    /// `file` whenever it changes. No stamp is recorded yet, so the first
    /// call reads `file` itself rather than trust that what was given so
    /// far is still what it holds.
    pub fn watching(mut self, file: PathBuf) -> Self {
        let loaded = self
            .loaded
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        loaded.file = Some((file, None));
        self
    }

    /// The settings and entries as of now. A watched file is stat'ed on
    /// every call and read again when it changed. Blocks on the file
    /// system, with the lock held: the stat, and on a change the read and
    /// the canonicalising of every entry's directory (see `reload`).
    fn loaded(&self) -> MutexGuard<'_, Loaded> {
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        let Loaded {
            settings,
            projects,
            agents,
            character,
            file,
        } = &mut *loaded;
        if let Some((path, checked)) = file {
            let now = Stamp::of(path);
            if *checked != Some(now) {
                *checked = Some(now);
                if let Some(fresh) = reload(path, self.home.as_deref(), self.voices.as_deref()) {
                    tracing::info!("{}", reloaded(&fresh));
                    *settings = fresh.settings();
                    *projects = fresh.projects;
                    *agents = fresh.agents;
                    *character = fresh.character;
                }
            }
        }
        loaded
    }

    /// The settings from the defaults and the user file alone. Blocks on
    /// the file system.
    pub fn user(&self) -> Settings {
        self.loaded().settings
    }

    /// The character the user wrote for agents to speak in, if any.
    /// Blocks on the file system.
    pub fn character(&self) -> Option<String> {
        self.loaded().character.clone()
    }

    /// The file the settings and entries are read again from when it
    /// changes; `None` when nothing is watched. Touches nothing but
    /// memory.
    pub fn config_path(&self) -> Option<PathBuf> {
        self.loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .file
            .as_ref()
            .map(|(path, _)| path.clone())
    }

    /// What the agent `pid` speaks with: the user settings, with the entry
    /// of its project over them when its working directory is known and
    /// one matches, and its own entry over that in turn when `agent`
    /// names it and one matches exactly (no nesting: an agent's entry
    /// need not sit inside any project's). The directory is looked up and
    /// canonicalised on every call, before the lock `user` shares is
    /// taken, so a slow mount holds up only this call. Blocks on the
    /// file system.
    pub fn effective(&self, pid: Option<Pid>, agent: Option<&str>) -> Effective {
        let cwd = pid
            .and_then(|pid| (self.cwd)(pid))
            .map(|cwd| canonical(&cwd));
        let loaded = self.loaded();
        let folder = cwd.as_ref().map(|cwd| cwd.display().to_string());
        let project = cwd.and_then(|cwd| longest(&loaded.projects, &cwd));
        let agent = agent.and_then(|name| loaded.agents.iter().find(|a| a.name == name));
        let mut settings = loaded.settings;
        if let Some(project) = project {
            settings = settings.overlay(project.overrides);
        }
        let voice_source = if agent.is_some_and(|a| a.overrides.voice.is_some()) {
            Source::Agent
        } else if project.is_some_and(|p| p.overrides.voice.is_some()) {
            Source::Project
        } else {
            Source::Default
        };
        if let Some(agent) = agent {
            settings = settings.overlay(agent.overrides);
        }
        Effective {
            settings,
            project: project.map(|p| p.dir.clone()),
            folder,
            agent: agent.map(|a| a.name.clone()),
            voice_source,
            said: project.map(|p| p.said.clone()).unwrap_or_default(),
        }
    }
}

/// The log line for a reload that found `config`.
fn reloaded(config: &Config) -> String {
    let n = config.projects.len();
    format!(
        "config reloaded: voice {}, {n} project{}",
        config.voice.id,
        if n == 1 { "" } else { "s" }
    )
}

/// What a file that cannot be used leaves, as the log puts it.
const KEPT: &str = "keeping the last settings";

/// The user file at `path`, `~` in its entries expanded against `home`, or
/// `None` to keep the last because the file cannot be read or is not
/// valid TOML. No file means the defaults and no projects. Logs every
/// problem. Besides the read, parsing canonicalises each entry's
/// directory, one file system call per entry; and `voices`, the user's
/// voices folder, is scanned first, so the file can name a voice made
/// since the last read.
fn reload(path: &Path, home: Option<&Path>, voices: Option<&Path>) -> Option<Config> {
    let text = match crate::config::read_text(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Config::default()),
        Err(e) => {
            tracing::warn!("config {}: cannot read it ({e}); {KEPT}", path.display());
            return None;
        }
    };
    if let Err(e) = text.parse::<toml::Table>() {
        tracing::warn!(
            "config {}: {}; {KEPT}",
            path.display(),
            crate::config::invalid(&text, e.span(), e.message())
        );
        return None;
    }
    if let Some(voices) = voices {
        crate::voices::scan(voices);
    }
    let (config, warnings) = Config::parse(&text, home);
    for warning in warnings {
        tracing::warn!("config {}: {warning}", path.display());
    }
    Some(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{self, Value};
    use std::fs;

    /// The user settings every test's entries lie over.
    const USER: &str = "[speech]\nvoice = \"paul\"\nvolume = 0.5\n";

    fn user() -> Settings {
        Settings {
            voice: crate::voices::find("paul").unwrap(),
            volume: 0.5,
            quiet_hours: None,
        }
    }

    /// `USER` and an entry setting `body` for each directory.
    fn file(entries: &[(&Path, &str)]) -> String {
        let mut text = USER.to_string();
        for (dir, body) in entries {
            text += &format!("[projects.{:?}]\n{body}\n", dir.to_str().unwrap());
        }
        text
    }

    /// Projects from `text`, which stays as it is. Agent 1 works in `cwd`;
    /// no other agent's directory is known.
    fn projects(text: &str, cwd: &Path) -> Projects {
        let (config, warnings) = Config::parse(text, None);
        assert!(warnings.is_empty(), "{warnings:?}");
        let cwd = cwd.to_path_buf();
        Projects::new(&config, None, move |pid| (pid == 1).then(|| cwd.clone()))
    }

    fn spoken(projects: &Projects, pid: Pid) -> (&'static str, f64) {
        let s = projects.effective(Some(pid), None).settings;
        (s.voice.id, s.volume)
    }

    /// The entry agent 1 speaks under, as written.
    fn entry(projects: &Projects) -> Option<String> {
        projects.effective(Some(1), None).project
    }

    /// The folder an agent working in `dir` has.
    fn folder(dir: &Path) -> Option<String> {
        Some(canonical(dir).display().to_string())
    }

    fn written(dir: &Path) -> Option<String> {
        Some(dir.to_str().unwrap().into())
    }

    /// A fresh directory `name` under `root`.
    fn dir(root: &tempfile::TempDir, name: &str) -> PathBuf {
        let dir = root.path().join(name);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_agents_folder_is_its_working_directory_with_or_without_an_entry() {
        let root = tempfile::tempdir().unwrap();
        let app = dir(&root, "app");
        let projects = projects("", &app);
        let folder = canonical(&app).display().to_string();
        assert_eq!(projects.effective(Some(1), None).project, None);
        assert_eq!(projects.effective(Some(1), None).folder, Some(folder));
        assert_eq!(projects.effective(Some(2), None).folder, None);
        assert_eq!(projects.effective(None, None).folder, None);
    }

    #[test]
    fn an_entry_sets_its_directorys_agents_key_by_key() {
        let root = tempfile::tempdir().unwrap();
        let app = dir(&root, "app");
        let projects = projects(&file(&[(&app, "voice = \"eve\"")]), &app);
        assert_eq!(
            projects.effective(Some(1), None),
            Effective {
                settings: Settings {
                    voice: crate::voices::find("eve").unwrap(),
                    volume: 0.5,
                    quiet_hours: None,
                },
                project: written(&app),
                folder: folder(&app),
                agent: None,
                voice_source: Source::Project,
                said: Arc::default(),
            },
            "the user volume stays"
        );
        let user = Effective {
            settings: user(),
            project: None,
            folder: None,
            agent: None,
            voice_source: Source::Default,
            said: Arc::default(),
        };
        assert_eq!(projects.effective(Some(2), None), user, "directory unknown");
        assert_eq!(projects.effective(None, None), user, "no agent");
    }

    /// An agent is spoken with its project's vocabulary; any other with
    /// none of a project's.
    #[test]
    fn an_entry_s_vocabulary_is_how_its_agents_are_spoken() {
        let root = tempfile::tempdir().unwrap();
        let app = dir(&root, "app");
        let deep = dir(&root, "app/src");
        let text = file(&[(&app, "vocabulary = [\"Gülsu: goolsu, ~girls\"]")]);
        let projects = projects(&text, &deep);
        let said = projects.effective(Some(1), None).said;
        assert_eq!(said.to_vec(), [("Gülsu".to_string(), "goolsu".to_string())]);
        assert!(projects.effective(Some(2), None).said.is_empty());
        assert!(projects.effective(None, None).said.is_empty());
    }

    #[test]
    fn an_entry_covers_its_subfolders() {
        let root = tempfile::tempdir().unwrap();
        let app = dir(&root, "app");
        let deep = dir(&root, "app/src/deep");
        let projects = projects(&file(&[(&app, "voice = \"eve\"")]), &deep);
        assert_eq!(spoken(&projects, 1), ("eve", 0.5));
        assert_eq!(entry(&projects), written(&app));
    }

    #[test]
    fn the_nearest_entry_wins() {
        let root = tempfile::tempdir().unwrap();
        let app = dir(&root, "app");
        let tool = dir(&root, "app/tool");
        let text = file(&[(&tool, "voice = \"vera\""), (&app, "voice = \"eve\"")]);
        let inside = projects(&text, &dir(&root, "app/tool/src"));
        assert_eq!(spoken(&inside, 1).0, "vera");
        assert_eq!(entry(&inside), written(&tool));
        let beside = projects(&text, &dir(&root, "app/docs"));
        assert_eq!(spoken(&beside, 1).0, "eve");
        assert_eq!(entry(&beside), written(&app));
    }

    #[test]
    fn a_directory_outside_every_entry_gets_the_user_settings() {
        let root = tempfile::tempdir().unwrap();
        let app = dir(&root, "app");
        let text = file(&[(&app, "voice = \"eve\"")]);
        for cwd in [dir(&root, "apple"), root.path().to_path_buf()] {
            let projects = projects(&text, &cwd);
            assert_eq!(spoken(&projects, 1), ("paul", 0.5), "{cwd:?}");
            assert_eq!(entry(&projects), None, "{cwd:?}");
        }
    }

    /// `USER` and an `[agents.<name>]` entry setting `body`.
    fn agent_file(name: &str, body: &str) -> String {
        format!("{USER}[agents.{name}]\n{body}\n")
    }

    #[test]
    fn an_agent_entry_overrides_the_user_key_by_key() {
        let root = tempfile::tempdir().unwrap();
        let (config, warnings) = Config::parse(&agent_file("codex", "voice = \"eve\""), None);
        assert!(warnings.is_empty(), "{warnings:?}");
        let root_folder = folder(root.path());
        let projects = Projects::new(&config, None, move |_| Some(root.path().to_path_buf()));
        assert_eq!(
            projects.effective(Some(1), Some("codex")),
            Effective {
                settings: Settings {
                    voice: crate::voices::find("eve").unwrap(),
                    volume: 0.5,
                    quiet_hours: None,
                },
                project: None,
                folder: root_folder.clone(),
                agent: Some("codex".into()),
                voice_source: Source::Agent,
                said: Arc::default(),
            },
            "the user volume stays"
        );
        let user = Effective {
            settings: user(),
            project: None,
            folder: root_folder,
            agent: None,
            voice_source: Source::Default,
            said: Arc::default(),
        };
        assert_eq!(
            projects.effective(Some(1), Some("agy")),
            user,
            "no entry for this name"
        );
        assert_eq!(
            projects.effective(Some(1), None),
            user,
            "no agent named at all"
        );
    }

    #[test]
    fn an_agent_entry_overrides_its_project_key_by_key() {
        let root = tempfile::tempdir().unwrap();
        let app = dir(&root, "app");
        let text = format!(
            "{}[agents.codex]\nvoice = \"vera\"\n",
            file(&[(&app, "voice = \"eve\"")]),
        );
        let projects = projects(&text, &app);
        assert_eq!(
            projects.effective(Some(1), Some("codex")),
            Effective {
                settings: Settings {
                    voice: crate::voices::find("vera").unwrap(),
                    volume: 0.5,
                    quiet_hours: None,
                },
                project: written(&app),
                folder: folder(&app),
                agent: Some("codex".into()),
                voice_source: Source::Agent,
                said: Arc::default(),
            },
            "the agent's voice wins over the project's"
        );
        assert_eq!(
            projects.effective(Some(1), Some("someone-else")),
            Effective {
                settings: Settings {
                    voice: crate::voices::find("eve").unwrap(),
                    volume: 0.5,
                    quiet_hours: None,
                },
                project: written(&app),
                folder: folder(&app),
                agent: None,
                voice_source: Source::Project,
                said: Arc::default(),
            },
            "no agent entry: the project's alone"
        );
    }

    #[test]
    fn an_agent_entry_matches_by_name_alone_not_nested_in_any_project() {
        let root = tempfile::tempdir().unwrap();
        let elsewhere = dir(&root, "elsewhere");
        let text = agent_file("codex", "voice = \"eve\"");
        let (config, warnings) = Config::parse(&text, None);
        assert!(warnings.is_empty(), "{warnings:?}");
        let projects = Projects::new(&config, None, move |_| Some(elsewhere.clone()));
        assert_eq!(
            projects.effective(Some(1), Some("codex")).settings.voice.id,
            "eve",
            "matches wherever the agent works"
        );
        assert_eq!(
            projects.effective(Some(1), Some("codex")).project,
            None,
            "no project entry matches this directory"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_path_matches_its_canonical_form() {
        let root = tempfile::tempdir().unwrap();
        let real = dir(&root, "real");
        let src = dir(&root, "real/src");
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let linked_entry = projects(&file(&[(&link, "voice = \"eve\"")]), &src);
        assert_eq!(spoken(&linked_entry, 1).0, "eve", "an entry through a link");
        assert_eq!(entry(&linked_entry), written(&link), "named as written");

        let linked_agent = projects(&file(&[(&real, "voice = \"eve\"")]), &link.join("src"));
        assert_eq!(spoken(&linked_agent, 1).0, "eve", "an agent through a link");
    }

    #[test]
    fn an_entry_for_a_missing_directory_is_kept_and_matches_nothing() {
        let root = tempfile::tempdir().unwrap();
        let gone = root.path().join("gone");
        let text = file(&[(&gone, "voice = \"eve\"")]);
        let (config, warnings) = Config::parse(&text, None);
        assert!(warnings.is_empty(), "not an error: {warnings:?}");
        assert_eq!(config.projects[0].path, gone, "kept as written");
        let projects = projects(&text, &dir(&root, "elsewhere"));
        assert_eq!(spoken(&projects, 1), ("paul", 0.5));
    }

    #[test]
    fn nearest_picks_the_longest_matching_entry() {
        let root = tempfile::tempdir().unwrap();
        let (app, tool) = (dir(&root, "app"), dir(&root, "app/tool"));
        let (config, _) = Config::parse(&file(&[(&app, ""), (&tool, "")]), None);
        let dir_of = |cwd: &Path| nearest(&config.projects, cwd).map(|p| p.dir.clone());
        assert_eq!(dir_of(&dir(&root, "app/tool/x")), written(&tool));
        assert_eq!(dir_of(&app), written(&app));
        assert_eq!(dir_of(root.path()), None);
    }

    #[test]
    fn longest_matches_on_the_paths_alone() {
        // Directories that exist nowhere, so nothing is canonicalised.
        let root = Path::new(if cfg!(windows) {
            r"C:\nowhere"
        } else {
            "/nowhere"
        });
        let (app, tool) = (root.join("app"), root.join("app").join("tool"));
        let (config, warnings) = Config::parse(&file(&[(&app, ""), (&tool, "")]), None);
        assert!(warnings.is_empty(), "{warnings:?}");
        let dir_of = |cwd: PathBuf| longest(&config.projects, &cwd).map(|p| p.dir.clone());
        assert_eq!(dir_of(tool.join("src")), written(&tool));
        assert_eq!(dir_of(tool.clone()), written(&tool));
        assert_eq!(dir_of(app.join("docs")), written(&app));
        assert_eq!(dir_of(root.join("apple")), None, "component by component");
        assert_eq!(dir_of(root.to_path_buf()), None);
    }

    /// A user file holding `text`, in a directory that lives as long as
    /// the returned guard.
    fn user_file(text: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, text).unwrap();
        (dir, path)
    }

    /// Projects read from `path`, as at startup; every agent works in
    /// `cwd`.
    fn watching(path: &Path, cwd: Option<PathBuf>) -> Projects {
        let text = fs::read_to_string(path).unwrap_or_default();
        let config = Config::parse(&text, None).0;
        Projects::new(&config, None, move |_| cwd.clone()).watching(path.to_path_buf())
    }

    fn set_modified(file: &Path, at: SystemTime) {
        fs::File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }

    #[test]
    fn the_user_file_is_read_again_when_it_changes() {
        let (_dir, path) = user_file("[speech]\nvolume = 0.5\n");
        let first = fs::metadata(&path).unwrap().modified().unwrap();
        let projects = watching(&path, None);
        assert_eq!(projects.user().volume, 0.5);
        // Same length, and forced back to the same mtime tick too: only
        // the inode differs, and that alone must still show the rename.
        // Windows has no inode to tell by, so there the mtime moves on.
        settings::save(&path, "volume", Value::Number(0.6)).unwrap();
        let on = std::time::Duration::from_secs(if cfg!(windows) { 1 } else { 0 });
        set_modified(&path, first + on);
        assert_eq!(projects.user().volume, 0.6);
        let vera = crate::voices::find("vera").unwrap();
        settings::save(&path, "voice", Value::Voice(vera)).unwrap();
        assert_eq!(projects.user().voice.id, "vera");
        assert_eq!(projects.user().volume, 0.6);
        assert_eq!(projects.user().quiet_hours, None);
        let hours = crate::mute::hours("22:00-07:00").unwrap();
        settings::save(&path, "quiet_hours", Value::Hours(hours)).unwrap();
        assert_eq!(projects.user().quiet_hours, hours);
    }

    #[test]
    fn config_path_names_the_watched_file_or_none() {
        let (_dir, path) = user_file("[speech]\nvolume = 0.5\n");
        assert_eq!(watching(&path, None).config_path(), Some(path));
        let config = Config::default();
        assert_eq!(
            Projects::new(&config, None, |_| None).config_path(),
            None,
            "not watching any file"
        );
    }

    #[test]
    fn watching_re_reads_a_file_edited_before_the_first_user_call() {
        // Settings worked out from the file as it read at startup...
        let (_dir, path) = user_file("[speech]\nvolume = 0.5\n");
        let text = fs::read_to_string(&path).unwrap();
        let config = Config::parse(&text, None).0;
        // ...then, before `Projects::live` gets around to watching it
        // (model loading can take minutes), the file is edited.
        fs::write(&path, "[speech]\nvolume = 0.7\n").unwrap();
        let projects = Projects::new(&config, None, |_| None).watching(path.to_path_buf());
        assert_eq!(projects.user().volume, 0.7, "the edit is not missed");
    }

    #[test]
    fn an_edited_entry_applies_without_a_restart() {
        let (dir, path) = user_file("");
        let app = dir.path().join("app");
        fs::create_dir_all(&app).unwrap();
        fs::write(&path, file(&[(&app, "voice = \"mary\"")])).unwrap();
        let projects = watching(&path, Some(app.clone()));
        assert_eq!(spoken(&projects, 1), ("mary", 0.5));
        fs::write(&path, file(&[(&app, "voice = \"vera\"")])).unwrap();
        // As an edit a moment later: written in place at the same length,
        // two writes can share an mtime tick, which Linux's are coarse
        // enough for.
        let written = fs::metadata(&path).unwrap().modified().unwrap();
        set_modified(&path, written + std::time::Duration::from_secs(1));
        assert_eq!(spoken(&projects, 1), ("vera", 0.5));
    }

    #[test]
    fn a_project_overlays_the_reloaded_user_settings() {
        let (dir, path) = user_file("");
        let app = dir.path().join("app");
        fs::create_dir_all(&app).unwrap();
        fs::write(&path, file(&[(&app, "voice = \"mary\"")])).unwrap();
        let projects = watching(&path, Some(app));
        assert_eq!(spoken(&projects, 1), ("mary", 0.5));
        settings::save(&path, "volume", Value::Number(0.9)).unwrap();
        // As an edit a moment later: 0.9 replaces 0.5 at the same length,
        // and two writes can share an mtime tick, which Linux's and
        // Windows' are coarse enough for.
        let written = fs::metadata(&path).unwrap().modified().unwrap();
        set_modified(&path, written + std::time::Duration::from_secs(1));
        assert_eq!(spoken(&projects, 1), ("mary", 0.9), "the new user volume");
    }

    #[test]
    fn removing_an_entry_reverts_its_agents_to_the_user_settings() {
        let (dir, path) = user_file("");
        let app = dir.path().join("app");
        fs::create_dir_all(&app).unwrap();
        fs::write(&path, file(&[(&app, "voice = \"mary\"")])).unwrap();
        let projects = watching(&path, Some(app.clone()));
        assert_eq!(entry(&projects), written(&app));
        fs::write(&path, USER).unwrap();
        assert_eq!(
            projects.effective(Some(1), None),
            Effective {
                settings: user(),
                project: None,
                folder: folder(&app),
                agent: None,
                voice_source: Source::Default,
                said: Arc::default(),
            }
        );
    }

    #[test]
    fn a_config_reload_sees_a_voice_cloned_since() {
        let (dir, path) = user_file("");
        let app = dir.path().join("app");
        fs::create_dir_all(&app).unwrap();
        fs::write(&path, file(&[(&app, "voice = \"reload-me\"")])).unwrap();
        let voices = dir.path().join("voices");
        let config = reload(&path, None, Some(&voices)).unwrap();
        assert_eq!(config.projects[0].overrides.voice, None, "not a voice yet");
        fs::create_dir_all(voices.join("reload-me")).unwrap();
        let config = reload(&path, None, Some(&voices)).unwrap();
        assert_eq!(
            config.projects[0].overrides.voice.map(|v| v.id),
            Some("reload-me")
        );
    }

    #[test]
    fn a_broken_user_file_keeps_the_last_settings_and_projects() {
        let (dir, path) = user_file("");
        let app = dir.path().join("app");
        fs::create_dir_all(&app).unwrap();
        fs::write(&path, file(&[(&app, "voice = \"mary\"")])).unwrap();
        let projects = watching(&path, Some(app.clone()));
        fs::write(&path, "volume = \n").unwrap();
        assert_eq!(projects.user(), user());
        assert_eq!(spoken(&projects, 1), ("mary", 0.5));
        assert_eq!(entry(&projects), written(&app));
    }

    #[test]
    fn a_deleted_user_file_means_the_defaults_and_no_projects() {
        let (dir, path) = user_file("");
        let app = dir.path().join("app");
        fs::create_dir_all(&app).unwrap();
        fs::write(&path, file(&[(&app, "voice = \"mary\"")])).unwrap();
        let app_folder = folder(&app);
        let projects = watching(&path, Some(app));
        fs::remove_file(&path).unwrap();
        assert_eq!(
            projects.effective(Some(1), None),
            Effective {
                settings: Settings::default(),
                project: None,
                folder: app_folder,
                agent: None,
                voice_source: Source::Default,
                said: Arc::default(),
            }
        );
    }

    #[test]
    fn fixed_user_settings_never_touch_the_disk() {
        let projects = Projects::new(&Config::default(), None, |_| None);
        assert_eq!(projects.user(), Settings::default());
    }

    #[test]
    fn a_reload_logs_the_settings_and_the_project_count() {
        let parse = |text| Config::parse(text, Some(Path::new("/home/me"))).0;
        let config = parse("[speech]\nvolume = 0.5\n[projects.\"~/a\"]\n[projects.\"~/b\"]");
        assert_eq!(
            reloaded(&config),
            "config reloaded: voice charles, 2 projects"
        );
        let config = parse("[speech]\nvoice = \"mary\"\n[projects.\"~/a\"]");
        assert_eq!(reloaded(&config), "config reloaded: voice mary, 1 project");
        assert_eq!(
            reloaded(&Config::default()),
            "config reloaded: voice charles, 0 projects"
        );
    }
}
