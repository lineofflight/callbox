//! `voice config`: the settings screen. It edits the user file, which say
//! reads again when it changes: say's settings on one tab, the current
//! project's entry on another, then the agents, then listen's settings,
//! the daemon's status and the stats. It previews voices through say's
//! `/say`. The daemon reads listen's settings again when the file
//! changes, so nothing is restarted after a save.

pub mod app;
pub mod logo;
pub mod stats;
pub mod status;
pub mod view;

use crate::daemon::protocol;
use anyhow::{Context, Result, bail};
use app::{Agent, App, Effect, Key, Previewed, Project, Scope, Tab};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use say::config::{self, Config, Overrides, Settings};
use say::models;
use say::project;
use say::settings::{self, Os};
use say::vocabulary::{self, Vocabulary};
use say::voices::Voice;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tokio::runtime::Handle;

/// Runs the screen until the user quits. Blocks, so call it off the async
/// threads; previews go out on `runtime` to the daemon at `base_url`.
pub fn run(runtime: Handle, base_url: String) -> Result<()> {
    if !std::io::stdout().is_terminal() {
        bail!("voice config needs a terminal");
    }
    let path = config::path().context("no home directory, so no config file")?;
    let text = match config::read_text(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    if let Err(e) = text.parse::<toml_edit::DocumentMut>() {
        bail!(
            "config {}: {}; fix it by hand, then run voice config again",
            path.display(),
            config::invalid(&text, e.span(), e.message())
        );
    }
    let home = config::home();
    let (config, mut warnings) = Config::parse(&text, home.as_deref());
    if let Some(daemon) = runtime.block_on(daemon_config_path(&base_url))
        && let Some(warning) = app::config_mismatch(&path, &daemon)
    {
        warnings.insert(0, warning);
    }
    let status = warnings.first().map(|first| match warnings.len() {
        1 => first.clone(),
        n => format!("{first} (+{} more)", n - 1),
    });
    let project = std::env::current_dir()
        .ok()
        .and_then(|cwd| project_here(&config, &cwd, home.as_deref()));
    let file = config::tilde(&path, home.as_deref());
    let mut app = App::new(config.settings(), project, status).on(Os::HERE);
    app.vocabulary = Vocabulary::open(Some(path.with_file_name(vocabulary::FILE)));
    app.cache_dir = models::cache_dir().ok();
    app.set_named_agents(named_agents(&config));
    // listen's settings, from the same file's `[listen]`.
    let (listen_config, _) = listen::config::Config::load(&path);
    app.listen = listen::tui::app::App::new(&listen_config);
    let logo = logo::State::new();
    let mut terminal = ratatui::init();
    let result = event_loop(
        &mut terminal,
        &mut app,
        &path,
        &file,
        &runtime,
        &base_url,
        &logo,
    );
    ratatui::restore();
    result
}

fn event_loop(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    path: &Path,
    file: &str,
    runtime: &Handle,
    base_url: &str,
    logo: &logo::State,
) -> Result<()> {
    let (sent, previews) = mpsc::channel();
    let (health_sent, healths) = mpsc::channel();
    let (daemon_sent, daemons) = mpsc::channel();
    let (stats_sent, stats_polls) = mpsc::channel();
    let (listen_sent, listen_polls) = mpsc::channel();
    // The daemon binds its port before loading models, so a preview
    // during startup must not hang waiting for it to answer.
    let client = say::mcp::client(Some(Duration::from_secs(2)));
    let say_url = format!("{base_url}/say");
    let health_url = format!("{base_url}/health");
    // `None` polls `/health` right away; after that, every second on the
    // Status tab and every two elsewhere, since the "Muted" note beside
    // the title needs it on every tab too.
    let mut last_health_poll: Option<Instant> = None;
    // `None` while neither the Status tab nor the Listen tab is showing,
    // so entering either asks the daemon's socket right away; then every
    // `poll_interval`.
    let mut last_daemon_poll: Option<Instant> = None;
    // `None` while the Stats tab is not showing, so entering it always
    // fetches right away; `Some((at, range))` after, so a range change
    // (from `r`) also fetches at once rather than waiting out the rest
    // of `STATS_POLL`.
    let mut last_stats_poll: Option<(Instant, stats::Range)> = None;
    // `None` while the Listen tab is not showing, so entering it gathers
    // listen's status right away; then every `poll_interval`.
    let mut last_listen_poll: Option<Instant> = None;
    loop {
        terminal.draw(|frame| view::draw(frame, app, file, logo))?;
        // A short wait for a key, so a preview's outcome shows without one.
        let effects = if event::poll(Duration::from_millis(50))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            keyed(app, key.code, key.modifiers)
        } else {
            vec![]
        };
        while let Ok(previewed) = previews.try_recv() {
            app.previewed(previewed);
        }
        while let Ok(health) = healths.try_recv() {
            app.polled_health(health);
        }
        while let Ok(daemon) = daemons.try_recv() {
            app.polled_daemon(daemon);
        }
        while let Ok(data) = stats_polls.try_recv() {
            app.polled_stats(data);
        }
        while let Ok(status) = listen_polls.try_recv() {
            app.polled_listen(status);
        }
        let poll_every = poll_interval(app.tab);
        let now = Instant::now();
        if last_health_poll.is_none_or(|at| now.duration_since(at) >= poll_every) {
            last_health_poll = Some(now);
            let (client, health_url, health_sent) =
                (client.clone(), health_url.clone(), health_sent.clone());
            runtime.spawn(async move {
                let _ = health_sent.send(fetch_health(&client, &health_url).await);
            });
        }
        // The socket is asked off this thread too.
        if !asks_the_daemon(app.tab) {
            last_daemon_poll = None;
        } else if last_daemon_poll.is_none_or(|at| now.duration_since(at) >= poll_every) {
            last_daemon_poll = Some(now);
            let daemon_sent = daemon_sent.clone();
            runtime.spawn_blocking(move || {
                let _ = daemon_sent.send(protocol::status(&common::paths::socket()));
            });
        }
        if app.tab != Tab::Stats {
            last_stats_poll = None;
        } else if last_stats_poll.is_none_or(|(at, range)| {
            range != app.stats_range || now.duration_since(at) >= STATS_POLL
        }) {
            last_stats_poll = Some((now, app.stats_range));
            let (stats_sent, range) = (stats_sent.clone(), app.stats_range);
            runtime.spawn_blocking(move || {
                let _ = stats_sent.send(fetch_stats(range));
            });
        }
        // listen's files are read off this thread too.
        if app.tab != Tab::Listen {
            last_listen_poll = None;
        } else if last_listen_poll.is_none_or(|at| now.duration_since(at) >= poll_every) {
            last_listen_poll = Some(now);
            let listen_sent = listen_sent.clone();
            runtime.spawn_blocking(move || {
                let _ = listen_sent.send(listen::tui::status::gather());
            });
        }
        for effect in effects {
            match effect {
                Effect::Quit => return Ok(()),
                Effect::Preview {
                    voice,
                    speed,
                    volume,
                } => {
                    let (client, url, sent) = (client.clone(), say_url.clone(), sent.clone());
                    runtime.spawn(async move {
                        let _ = sent.send(preview(&client, &url, voice, speed, volume).await);
                    });
                }
                Effect::Write { key, value } => {
                    written(app, path, settings::save(path, key, value));
                }
                Effect::WriteEntry { scope, key, value } => {
                    let saved = match &scope {
                        Scope::Project(dir) => settings::save_project(path, dir, key, value),
                        Scope::Agent(name) => settings::save_agent(path, name, key, value),
                    };
                    written(app, path, saved);
                }
                Effect::Unset { scope, key } => {
                    let saved = match &scope {
                        Scope::Project(dir) => settings::unset_project(path, dir, key),
                        Scope::Agent(name) => settings::unset_agent(path, name, key),
                    };
                    written(app, path, saved);
                }
                Effect::Listen(setting) => {
                    written(app, path, listen::tui::save(path, &setting));
                }
            }
        }
    }
}

/// How often to poll `/health`: every second on the Status tab, since
/// its own sections need it fresh, and every two elsewhere, where only
/// the "Muted" note beside the title depends on it.
fn poll_interval(tab: Tab) -> Duration {
    if tab == Tab::Status {
        Duration::from_secs(1)
    } else {
        Duration::from_secs(2)
    }
}

/// Whether `tab` shows what the daemon says on its socket: the Status
/// tab's Daemon section, and the Listen tab's rows.
fn asks_the_daemon(tab: Tab) -> bool {
    matches!(tab, Tab::Status | Tab::Listen)
}

/// How often the Stats tab re-reads the database while it is showing.
const STATS_POLL: Duration = Duration::from_secs(5);

/// Every query the Stats tab is built from, read fresh off the UI
/// thread: the local day as of now, then `say::store`'s queries for
/// `range`, and, for the heatmap and the all-time streaks, over as much
/// history as there is. A missing database, or no home directory at
/// all, reads as empty, same as `say::store` itself.
fn fetch_stats(range: stats::Range) -> stats::Data {
    let today = say::db::day(say::db::now());
    let Some(path) = say::db::path() else {
        return stats::Data {
            today,
            ..stats::Data::default()
        };
    };
    let since = range.since(&today);
    let heatmap_from = say::db::shift_day(&today, -(stats::HEATMAP_WEEKS * 7 - 1));
    stats::Data {
        first_record_day: say::store::first_record_day(&path),
        heatmap: say::store::daily_reply_totals(&path, &heatmap_from, &today),
        totals: say::store::totals_since(&path, &since),
        streaks: say::store::streaks(&path, &today),
        agents: say::store::agent_totals_since(&path, &since),
        agent_days: say::store::agent_daily_played(&path, &since, &today),
        today,
    }
}

/// `/health`, parsed down to what `voice config` shows; unreachable for
/// anything short of a successful, well-shaped response, since there is
/// nothing more useful to say either way.
async fn fetch_health(client: &reqwest::Client, url: &str) -> status::Health {
    let Ok(response) = client.get(url).send().await else {
        return status::Health::Unreachable;
    };
    if !response.status().is_success() {
        return status::Health::Unreachable;
    }
    let Ok(body) = response.text().await else {
        return status::Health::Unreachable;
    };
    status::health(&body)
}

/// What a terminal key does: Tab, Shift-Tab and Ctrl-C what they do on
/// every tab; the rest go to listen's settings as listen reads them,
/// letters and the space included, while those have focus, else to the
/// screen's own.
fn keyed(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> Vec<Effect> {
    match mapped(code, modifiers) {
        Some(key @ (Key::Tab | Key::Quit)) => app.update(key),
        _ if app.listen_focused() => match listen::tui::mapped(code, modifiers) {
            Some(key) => app.update_listen(key),
            None => vec![],
        },
        Some(key) => app.update(key),
        None => vec![],
    }
}

/// The screen's key for a terminal key, if it has one.
fn mapped(code: KeyCode, modifiers: KeyModifiers) -> Option<Key> {
    Some(match code {
        KeyCode::Char('c') if modifiers.contains(KeyModifiers::CONTROL) => Key::Quit,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Enter | KeyCode::Char(' ') => Key::Enter,
        KeyCode::Tab | KeyCode::BackTab => Key::Tab,
        KeyCode::Esc => Key::Esc,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Char('p') => Key::Play,
        KeyCode::Char('r') => Key::Range,
        _ => return None,
    })
}

/// Tells `app` how a write to the file at `path` went and what the file
/// now holds.
fn written(app: &mut App, path: &Path, result: Result<()>) {
    let error = result.err().map(|e| format!("{e:#}"));
    let project = app.project.as_ref();
    let (disk, entry, agents) = read(path, project.map(|p| p.dir.as_str())).unwrap_or_else(|| {
        (
            app.saved,
            project.map(|p| p.overrides).unwrap_or_default(),
            app.named_agents.clone(),
        )
    });
    app.written(disk, entry, agents, error);
}

/// The user file's settings as they are now, what the entry for the
/// project `dir` sets, and every agent entry it holds: the defaults and
/// nothing for a missing file, `None` when it cannot be read or is not
/// valid TOML.
fn read(path: &Path, dir: Option<&str>) -> Option<(Settings, Overrides, Vec<Agent>)> {
    let text = match config::read_text(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Some((Settings::default(), Overrides::default(), Vec::new()));
        }
        Err(_) => return None,
    };
    text.parse::<toml_edit::DocumentMut>().ok()?;
    let config = Config::parse(&text, config::home().as_deref()).0;
    let entry = config
        .projects
        .iter()
        .find(|p| Some(p.dir.as_str()) == dir)
        .map(|p| p.overrides)
        .unwrap_or_default();
    Some((config.settings(), entry, named_agents(&config)))
}

/// `config`'s `[agents.<name>]` entries, as the Agents tab's own list
/// takes them before it merges in who is connected right now.
fn named_agents(config: &Config) -> Vec<Agent> {
    config
        .agents
        .iter()
        .map(|a| Agent {
            name: a.name.clone(),
            connected: false,
            overrides: a.overrides,
        })
        .collect()
}

/// The project for `cwd`: the entry an agent working there would use,
/// named as the file writes it; else the repository `cwd` is in, named as
/// an entry for it would be. `None` in neither.
fn project_here(config: &Config, cwd: &Path, home: Option<&Path>) -> Option<Project> {
    if let Some(entry) = project::nearest(&config.projects, cwd) {
        return Some(Project {
            dir: entry.dir.clone(),
            overrides: entry.overrides,
        });
    }
    repository(cwd, home).map(|root| Project {
        dir: config::tilde(&root, home),
        overrides: Overrides::default(),
    })
}

/// The nearest directory from `cwd` up holding `.git`, a folder or a
/// worktree's file. Under `home` the search stops short of it: a
/// repository there holds dotfiles, and an entry for it would cover every
/// agent.
fn repository(cwd: &Path, home: Option<&Path>) -> Option<PathBuf> {
    cwd.ancestors()
        .take_while(|dir| Some(*dir) != home)
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf)
}

/// The config file the running daemon at `base_url` watches, from its
/// `/health`; `None` when nothing answers there, or it names none.
async fn daemon_config_path(base_url: &str) -> Option<PathBuf> {
    let health: serde_json::Value = say::mcp::client(Some(Duration::from_secs(2)))
        .get(format!("{base_url}/health"))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    health.get("config")?.as_str().map(PathBuf::from)
}

/// Has `voice` introduce itself through the daemon at `url`, cutting off
/// the preview before.
async fn preview(
    client: &reqwest::Client,
    url: &str,
    voice: &Voice,
    speed: f64,
    volume: f64,
) -> Previewed {
    match client
        .post(url)
        .json(&body(voice, speed, volume))
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => Previewed::Played,
        Ok(response) => Previewed::Failed(
            response
                .text()
                .await
                .unwrap_or_default()
                .trim_end()
                .to_string(),
        ),
        Err(e) if e.is_connect() => Previewed::NotRunning,
        Err(e) if e.is_timeout() => {
            Previewed::Failed("preview timed out; say may still be starting".into())
        }
        Err(e) => Previewed::Failed(format!("preview failed: {e}")),
    }
}

/// The `/say` request for a preview: `voice` saying its name, such as
/// "Hi, I'm Charles.", over whatever is playing.
fn body(voice: &Voice, speed: f64, volume: f64) -> serde_json::Value {
    serde_json::json!({
        "text": format!("Hi, I'm {}.", voice.name),
        "voice": voice.id,
        "speed": speed,
        "volume": volume,
        "interrupt": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use say::settings::Value;
    use say::voices;

    #[test]
    fn keys_map_to_the_screen_s() {
        assert_eq!(
            mapped(KeyCode::Char('c'), KeyModifiers::CONTROL),
            Some(Key::Quit)
        );
        assert_eq!(mapped(KeyCode::Char('c'), KeyModifiers::NONE), None);
        assert_eq!(mapped(KeyCode::Esc, KeyModifiers::NONE), Some(Key::Esc));
        assert_eq!(mapped(KeyCode::Up, KeyModifiers::NONE), Some(Key::Up));
        assert_eq!(mapped(KeyCode::Tab, KeyModifiers::NONE), Some(Key::Tab));
        assert_eq!(
            mapped(KeyCode::BackTab, KeyModifiers::SHIFT),
            Some(Key::Tab)
        );
        assert_eq!(
            mapped(KeyCode::Backspace, KeyModifiers::NONE),
            Some(Key::Backspace)
        );
        assert_eq!(
            mapped(KeyCode::Char('p'), KeyModifiers::NONE),
            Some(Key::Play)
        );
        assert_eq!(
            mapped(KeyCode::Char(' '), KeyModifiers::NONE),
            Some(Key::Enter),
            "Space changes, as Enter does"
        );
    }

    #[test]
    fn a_preview_introduces_its_voice_and_cuts_off_the_last() {
        let michael = voices::find("michael").unwrap();
        assert_eq!(
            body(michael, 1.2, 0.6),
            serde_json::json!({
                "text": "Hi, I'm Michael.",
                "voice": "michael",
                "speed": 1.2,
                "volume": 0.6,
                "interrupt": true,
            })
        );
    }

    #[test]
    fn read_handles_missing_valid_and_invalid_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let nothing = Overrides::default();
        assert_eq!(
            read(&path, None),
            Some((Settings::default(), nothing, Vec::new())),
            "no file"
        );

        std::fs::write(&path, "speed = 1.2\n").unwrap();
        assert_eq!(
            read(&path, None),
            Some((
                Settings {
                    speed: 1.2,
                    ..Settings::default()
                },
                nothing,
                Vec::new(),
            )),
            "valid toml"
        );

        std::fs::write(
            &path,
            "speed = 1.2\n[projects.\"~/app\"]\nspeed = 0.8\n[projects.\"/srv/api\"]\nspeed = 0.9\n",
        )
        .unwrap();
        let (_, entry, _) = read(&path, Some("~/app")).unwrap();
        assert_eq!(entry.speed, Some(0.8), "the entry as written");
        let (_, entry, _) = read(&path, Some("~/other")).unwrap();
        assert_eq!(entry, nothing, "no entry for it");

        std::fs::write(&path, "speed = \n").unwrap();
        assert_eq!(read(&path, None), None, "invalid toml");
    }

    #[test]
    fn read_carries_every_agent_entry_unconnected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "[agents.codex]\nvoice = \"michael\"\n\n[agents.agy]\nspeed = 1.1\n",
        )
        .unwrap();
        let (_, _, agents) = read(&path, None).unwrap();
        assert_eq!(
            agents,
            vec![
                Agent {
                    name: "agy".into(),
                    connected: false,
                    overrides: Overrides {
                        speed: Some(1.1),
                        ..Overrides::default()
                    },
                },
                Agent {
                    name: "codex".into(),
                    connected: false,
                    overrides: Overrides {
                        voice: Some(voices::find("michael").unwrap()),
                        ..Overrides::default()
                    },
                },
            ]
        );
    }

    /// `name`, written here with `/`, as this system writes a path:
    /// with `\` on Windows.
    fn native(name: &str) -> String {
        name.replace('/', std::path::MAIN_SEPARATOR_STR)
    }

    /// A fresh directory `name` under `root`.
    fn dir(root: &Path, name: &str) -> std::path::PathBuf {
        let dir = root.join(native(name));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn project(dir: &str, overrides: Overrides) -> Option<Project> {
        Some(Project {
            dir: dir.into(),
            overrides,
        })
    }

    #[test]
    fn the_project_here_is_the_nearest_entry() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let src = dir(home, "app/src");
        let parse = |text| Config::parse(text, Some(home)).0;
        let slow = Overrides {
            voice: None,
            speed: Some(0.8),
            ..Overrides::default()
        };

        let config = parse("[projects.\"~/app\"]\nspeed = 0.8\n");
        assert_eq!(
            project_here(&config, &src, Some(home)),
            project("~/app", slow),
            "named as written"
        );
        let config = parse("[projects.\"~/app\"]\n# nothing\n");
        assert_eq!(
            project_here(&config, &src, Some(home)),
            project("~/app", Overrides::default()),
            "an entry setting nothing"
        );
        dir(home, "app/src/.git");
        let config = parse("[projects.\"~/app\"]\nspeed = 0.8\n");
        assert_eq!(
            project_here(&config, &src, Some(home)),
            project("~/app", slow),
            "over a repository inside it"
        );
    }

    #[test]
    fn else_the_project_here_is_the_repository() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let none = Config::default();
        let deep = dir(home, "code/website/src/deep");
        dir(home, "code/website/.git");
        assert_eq!(
            project_here(&none, &deep, Some(home)),
            project(&native("~/code/website"), Overrides::default()),
            "a repository's root, from ~"
        );
        let worktree = dir(home, "code/website-wt");
        std::fs::write(worktree.join(".git"), "gitdir: elsewhere\n").unwrap();
        assert_eq!(
            project_here(&none, &worktree, Some(home)),
            project(&native("~/code/website-wt"), Overrides::default()),
            "a worktree's .git is a file"
        );

        let outside = tempfile::tempdir().unwrap();
        let api = dir(outside.path(), "api");
        dir(&api, ".git");
        assert_eq!(
            project_here(&none, &dir(&api, "src"), Some(home)),
            project(api.to_str().unwrap(), Overrides::default()),
            "outside home, absolute"
        );
    }

    #[test]
    fn home_and_what_is_in_no_repository_have_no_project() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let none = Config::default();
        let notes = dir(home, "notes");
        assert_eq!(project_here(&none, &notes, Some(home)), None);
        assert_eq!(project_here(&none, home, Some(home)), None);
        dir(home, ".git");
        assert_eq!(
            project_here(&none, &notes, Some(home)),
            None,
            "a repository at ~ is not a project"
        );
        assert_eq!(project_here(&none, home, Some(home)), None);
    }

    #[test]
    fn project_writes_reach_the_file_and_the_screen() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config.toml");
        std::fs::write(&path, "speed = 1.1\n").unwrap();
        let yours = Settings {
            speed: 1.1,
            ..Settings::default()
        };
        let website = "~/code/website".to_string();
        let mut app = App::new(yours, project(&website, Overrides::default()), None);
        let michael = voices::find("michael").unwrap();
        let entry = |app: &App| app.project.as_ref().unwrap().overrides;

        let result = settings::save_project(&path, &website, "voice", Value::Voice(michael));
        written(&mut app, &path, result);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "speed = 1.1\n\n[projects.\"~/code/website\"]\nvoice = \"michael\"\n"
        );
        assert_eq!(entry(&app).voice, Some(michael));
        assert_eq!(app.saved, yours);

        let result = settings::unset_project(&path, &website, "voice");
        written(&mut app, &path, result);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "speed = 1.1\n");
        assert_eq!(entry(&app), Overrides::default());
        assert_eq!(app.status, None);
    }

    #[test]
    fn a_failed_project_write_shows_why_and_keeps_the_entry() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config.toml");
        std::fs::write(&path, "projects = 1\n").unwrap();
        let website = "~/code/website".to_string();
        let mut app = App::new(
            Settings::default(),
            project(&website, Overrides::default()),
            None,
        );
        let result = settings::save_project(&path, &website, "speed", Value::Number(1.2));
        written(&mut app, &path, result);
        let status = app.status.as_deref().unwrap_or_default();
        assert!(status.ends_with("projects is not a table"), "{status}");
        assert_eq!(app.project.unwrap().overrides, Overrides::default());
    }

    #[tokio::test]
    async fn a_preview_with_no_daemon_says_so() {
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let client = reqwest::Client::new();
        let url = format!("http://127.0.0.1:{port}/say");
        assert_eq!(
            preview(&client, &url, voices::default_voice(), 1.0, 1.0).await,
            Previewed::NotRunning
        );
    }

    #[tokio::test]
    async fn no_daemon_means_no_config_path() {
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        assert_eq!(
            daemon_config_path(&format!("http://127.0.0.1:{port}")).await,
            None
        );
    }

    #[test]
    fn health_polls_faster_on_the_status_tab() {
        assert_eq!(poll_interval(Tab::Say), Duration::from_secs(2));
        assert_eq!(poll_interval(Tab::Project), Duration::from_secs(2));
        assert_eq!(poll_interval(Tab::Listen), Duration::from_secs(2));
        assert_eq!(poll_interval(Tab::Status), Duration::from_secs(1));
    }

    /// The daemon's socket is asked only for the tabs that show what it
    /// says: the Status tab's Daemon section and the Listen tab's rows.
    #[test]
    fn only_the_status_and_listen_tabs_ask_the_daemon() {
        for tab in [Tab::Status, Tab::Listen] {
            assert!(asks_the_daemon(tab), "{tab:?}");
        }
        for tab in [Tab::Say, Tab::Project, Tab::Agents, Tab::Stats] {
            assert!(!asks_the_daemon(tab), "{tab:?}");
        }
    }

    /// The screen on the Listen tab, listen's rows focused.
    fn on_listen() -> App {
        let mut app = App::new(Settings::default(), None, None);
        while app.tab != Tab::Listen {
            app.update(Key::Tab);
        }
        app
    }

    #[test]
    fn on_listen_s_tab_letters_and_the_space_type_rather_than_play_or_change() {
        let mut app = on_listen();
        for _ in 0..3 {
            keyed(&mut app, KeyCode::Down, KeyModifiers::NONE);
        }
        keyed(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        for c in "say hi".chars() {
            assert!(
                keyed(&mut app, KeyCode::Char(c), KeyModifiers::NONE).is_empty(),
                "{c:?}"
            );
        }
        assert_eq!(
            app.listen.mode,
            listen::tui::app::Mode::Edit("say hi".into())
        );
        assert_eq!(
            keyed(&mut app, KeyCode::Enter, KeyModifiers::NONE),
            vec![Effect::Listen(listen::tui::app::Setting::OnStart(
                "say hi".into()
            ))]
        );
    }

    #[test]
    fn tab_and_ctrl_c_do_on_listen_s_tab_what_they_do_everywhere() {
        let mut app = on_listen();
        assert!(keyed(&mut app, KeyCode::Tab, KeyModifiers::NONE).is_empty());
        assert_eq!(app.tab, Tab::Status);
        let mut app = on_listen();
        assert!(keyed(&mut app, KeyCode::BackTab, KeyModifiers::SHIFT).is_empty());
        assert_eq!(app.tab, Tab::Status, "Shift-Tab switches too");
        let mut app = on_listen();
        assert_eq!(
            keyed(&mut app, KeyCode::Char('c'), KeyModifiers::CONTROL),
            vec![Effect::Quit]
        );
        // Off listen's rows, `p` previews again.
        let mut app = App::new(Settings::default(), None, None);
        assert!(matches!(
            keyed(&mut app, KeyCode::Char('p'), KeyModifiers::NONE).as_slice(),
            [Effect::Preview { .. }]
        ));
    }

    #[tokio::test]
    async fn fetch_health_says_unreachable_without_a_daemon() {
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let client = reqwest::Client::new();
        let url = format!("http://127.0.0.1:{port}/health");
        assert_eq!(
            fetch_health(&client, &url).await,
            status::Health::Unreachable
        );
    }

    #[tokio::test]
    async fn fetch_health_parses_a_reachable_daemon_s_response() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let health = axum::Router::new().route(
            "/health",
            axum::routing::get(|| async {
                axum::Json(serde_json::json!({
                    "name": "voice",
                    "pid": 1,
                    "version": "9.9.9",
                    "state": "idle",
                    "speaking": false,
                    "muted": true,
                    "unmute_in_secs": 45,
                    "agents": [],
                }))
            }),
        );
        tokio::spawn(axum::serve(listener, health).into_future());
        let client = reqwest::Client::new();
        let url = format!("http://127.0.0.1:{port}/health");
        assert_eq!(
            fetch_health(&client, &url).await,
            status::Health::Reachable(status::Info {
                pid: 1,
                version: "9.9.9".into(),
                state: "idle".into(),
                muted: true,
                unmute_in_secs: Some(45),
                agents: vec![],
            })
        );
    }

    #[tokio::test]
    async fn fetch_health_says_unreachable_while_say_is_starting() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let starting = axum::Router::new().route(
            "/health",
            axum::routing::get(|| async {
                axum::Json(serde_json::json!({
                    "name": "voice",
                    "version": "9.9.9",
                    "pid": 1,
                    "state": "starting",
                    "downloading": {"model": "Pocket TTS, English", "done": 123, "total": 456},
                }))
            }),
        );
        tokio::spawn(axum::serve(listener, starting).into_future());
        let client = reqwest::Client::new();
        let url = format!("http://127.0.0.1:{port}/health");
        assert_eq!(
            fetch_health(&client, &url).await,
            status::Health::Unreachable
        );
    }

    #[tokio::test]
    async fn fetch_health_says_unreachable_for_a_body_that_is_not_health() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let not_health =
            axum::Router::new().route("/health", axum::routing::get(|| async { "not json" }));
        tokio::spawn(axum::serve(listener, not_health).into_future());
        let client = reqwest::Client::new();
        let url = format!("http://127.0.0.1:{port}/health");
        assert_eq!(
            fetch_health(&client, &url).await,
            status::Health::Unreachable
        );
    }
}
