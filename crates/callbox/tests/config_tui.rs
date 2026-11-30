//! End-to-end tests for `callbox config`, the settings screen: the real
//! binary in a pseudo-terminal, its screen read back through a terminal
//! emulator, as bottom (`tests/integration/util.rs`) and atuin
//! (`crates/atuin/tests/common/pty.rs`) drive their own ratatui and line
//! editor screens. `src/tui/view.rs` already covers layout with
//! `TestBackend`; this covers the real terminal: raw mode, the alternate
//! screen, and real keys reaching a real process.
//!
//! Every scenario waits for expected screen text with a deadline rather
//! than a fixed sleep. Each points `CALLBOX_PORT` at a free port, so the
//! screen's `/health` polls and previews never reach the user's live
//! daemon on 2255 and always find no daemon; each also points `HOME` at
//! a fresh temporary directory, so the config file it edits and the
//! database the Stats tab reads are never the user's real ones.
#![cfg(unix)]

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The variables that would move callbox's files out from under its home.
const XDG: [&str; 4] = [
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
];

/// A port nothing listens on: bound and released at once.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

const COLS: u16 = 100;
const ROWS: u16 = 30;
const TIMEOUT: Duration = Duration::from_secs(5);

const ESC: &[u8] = b"\x1b";
const ENTER: &[u8] = b"\r";
const UP: &[u8] = b"\x1b[A";
const DOWN: &[u8] = b"\x1b[B";
const RIGHT: &[u8] = b"\x1b[C";
const LEFT: &[u8] = b"\x1b[D";
const TAB: &[u8] = b"\t";

/// The pty's reader thread hands its parser over under this lock, and
/// signals `wait_for` through the condition variable every time it
/// processes a chunk.
struct State {
    parser: vt100::Parser,
    /// Set once the child's end of the pty has closed.
    closed: bool,
}

/// `callbox config` running in a real pseudo-terminal, sized `COLS` x `ROWS`.
struct Screen {
    child: Box<dyn Child + Send + Sync>,
    // Dropping the master would close the pty out from under the child.
    _master: Box<dyn MasterPty + Send>,
    writer: Mutex<Box<dyn Write + Send>>,
    state: Arc<(Mutex<State>, Condvar)>,
}

impl Screen {
    /// Runs `callbox config` with `home` as its home directory and `cwd` as
    /// its working directory.
    fn open(home: &Path, cwd: &Path) -> Self {
        Self::open_at(free_port(), &[], home, cwd)
    }

    /// As `open`, looking for the daemon on `port`, with `env` in its
    /// environment too.
    fn open_at(port: u16, env: &[(&str, String)], home: &Path, cwd: &Path) -> Self {
        let pty = native_pty_system();
        let pair = pty
            .openpty(PtySize {
                rows: ROWS,
                cols: COLS,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("open a pty");

        let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_callbox"));
        cmd.arg("config");
        // The config file and the Stats tab's database are both under
        // home: without this, the tab would read
        // `~/.local/share/callbox/callbox.db`, the user's own.
        cmd.env("HOME", home);
        for xdg in XDG {
            cmd.env_remove(xdg);
        }
        cmd.env("CALLBOX_PORT", port.to_string());
        // The title's drift only changes colour, which `vt100`'s text
        // capture ignores, but this keeps the screen fully stable.
        cmd.env("NO_COLOR", "1");
        for (name, value) in env {
            cmd.env(name, value);
        }
        cmd.cwd(cwd);
        let child = pair.slave.spawn_command(cmd).expect("spawn callbox config");
        drop(pair.slave);

        let mut reader = pair
            .master
            .try_clone_reader()
            .expect("clone the pty reader");
        let writer = Mutex::new(pair.master.take_writer().expect("take the pty writer"));
        let state = Arc::new((
            Mutex::new(State {
                parser: vt100::Parser::new(ROWS, COLS, 0),
                closed: false,
            }),
            Condvar::new(),
        ));

        let thread_state = Arc::clone(&state);
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut state = thread_state.0.lock().unwrap();
                state.parser.process(&buf[..n]);
                thread_state.1.notify_all();
            }
            thread_state.0.lock().unwrap().closed = true;
            thread_state.1.notify_all();
        });

        Self {
            child,
            _master: pair.master,
            writer,
            state,
        }
    }

    /// Sends raw bytes, as a key on the real terminal would.
    fn send(&self, bytes: &[u8]) {
        let mut writer = self.writer.lock().unwrap();
        writer.write_all(bytes).expect("write to the pty");
        writer.flush().expect("flush the pty");
    }

    /// The screen once `pred` holds for its text, or panics with the last
    /// screen seen after `TIMEOUT`.
    fn wait_for(&self, what: &str, pred: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + TIMEOUT;
        let (lock, condition) = &*self.state;
        let mut state = lock.lock().unwrap();
        loop {
            let text = state.parser.screen().contents();
            if pred(&text) {
                return text;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(
                remaining > Duration::ZERO,
                "timed out waiting for {what}; screen:\n{text}"
            );
            state = condition.wait_timeout(state, remaining).unwrap().0;
        }
    }

    /// The screen once `text` appears on it.
    fn wait_for_text(&self, text: &str) -> String {
        self.wait_for(&format!("{text:?} on screen"), |s| s.contains(text))
    }

    /// Blocks until the process exits, polling rather than a fixed sleep.
    fn wait_for_exit(&mut self) -> portable_pty::ExitStatus {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(status) = self.child.try_wait().expect("wait for callbox config") {
                return status;
            }
            assert!(Instant::now() < deadline, "callbox config did not exit");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Whether the alternate screen is still in use, once the pty has
    /// closed and every byte the process wrote has been read.
    fn alternate_screen_after_exit(&self) -> bool {
        let (lock, condition) = &*self.state;
        let mut state = lock.lock().unwrap();
        let deadline = Instant::now() + TIMEOUT;
        while !state.closed {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(remaining > Duration::ZERO, "the pty never closed");
            state = condition.wait_timeout(state, remaining).unwrap().0;
        }
        state.parser.screen().alternate_screen()
    }
}

impl Drop for Screen {
    /// Leaves no `callbox config` behind, however the test left it.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A config file holding `voice` and `volume`, in a fresh home.
fn home_with(voice: &str, volume: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join(".config/callbox")).unwrap();
    std::fs::write(
        home.path().join(".config/callbox/config.toml"),
        format!("[speech]\nvoice = \"{voice}\"\nvolume = {volume}\n"),
    )
    .unwrap();
    home
}

fn config_toml(home: &tempfile::TempDir) -> String {
    std::fs::read_to_string(home.path().join(".config/callbox/config.toml")).unwrap()
}

#[test]
fn the_list_renders_the_file_s_voice_and_volume() {
    let home = home_with("paul", "0.5");
    let cwd = tempfile::tempdir().unwrap();
    let screen = Screen::open(home.path(), cwd.path());

    let text = screen.wait_for_text("Paul");
    assert!(text.contains("Config  Agents"), "the title: {text:?}");
    assert!(text.contains("Voice"), "{text:?}");
    assert!(text.contains("Volume"), "{text:?}");
    assert!(text.contains("0.5"), "the file's volume: {text:?}");
}

/// `juergen` is German, the language between French and Spanish, so
/// opening the picker on him keeps his own heading and both of theirs in
/// view on a 30-row screen (`voice_rows` in `view.rs` keeps the cursor
/// centred).
#[test]
fn enter_on_voice_opens_the_picker_with_its_language_headings() {
    let home = home_with("juergen", "0.8");
    let cwd = tempfile::tempdir().unwrap();
    let screen = Screen::open(home.path(), cwd.path());
    screen.wait_for_text("Jürgen");

    screen.send(ENTER);
    let text = screen.wait_for_text("German");
    assert!(text.contains("French"), "{text:?}");
    assert!(text.contains("Spanish"), "{text:?}");
    assert!(text.contains("Jürgen *"), "the tab's own voice: {text:?}");
    assert!(
        !text.contains("Volume"),
        "the picker, not the list: {text:?}"
    );
}

/// Moving off the saved voice and choosing it writes the file and the
/// list shows the new name. `paul`'s successor is `vera`:
/// `voices::in_order` lists the English voices by name, whatever the
/// gender, and `Paul, Vera` are the last two.
#[test]
fn choosing_a_different_voice_saves_it_and_the_list_shows_it() {
    let home = home_with("paul", "0.8");
    let cwd = tempfile::tempdir().unwrap();
    let screen = Screen::open(home.path(), cwd.path());
    screen.wait_for_text("Paul");

    screen.send(ENTER);
    screen.wait_for_text("Paul *");
    screen.send(DOWN);
    // The id shows only on the cursor's own row, so waiting for it (rather
    // than the name, already in view before the cursor moves onto it)
    // waits for the move itself.
    let text = screen.wait_for_text("vera");
    assert!(text.contains("Vera"), "{text:?}");

    screen.send(ENTER);
    // "enter open" is the list's hint; the picker's is "enter choose", so
    // waiting for it means Enter was processed and the list is back.
    let text = screen.wait_for("back at the list", |s| s.contains("to change"));
    assert!(text.contains("Vera"), "{text:?}");
    assert!(!text.contains("Paul"), "{text:?}");
    assert_eq!(
        config_toml(&home),
        "[speech]\nvoice = \"vera\"\nvolume = 0.8\n"
    );
}

#[test]
fn esc_in_a_picker_cancels_without_saving() {
    let home = home_with("charles", "0.5");
    let cwd = tempfile::tempdir().unwrap();
    let screen = Screen::open(home.path(), cwd.path());
    screen.wait_for_text("0.5");

    screen.send(DOWN); // to the Volume row
    screen.send(ENTER);
    screen.wait_for_text("←/→ to adjust");
    screen.send(RIGHT); // moves the slider, unsaved until Enter
    screen.wait_for_text("0.55");

    screen.send(ESC);
    let text = screen.wait_for("back at the list", |s| !s.contains("←/→ to adjust"));
    assert!(text.contains("0.5"), "the volume row unchanged: {text:?}");
    assert_eq!(
        config_toml(&home),
        "[speech]\nvoice = \"charles\"\nvolume = 0.5\n",
        "nothing written"
    );
}

#[test]
fn esc_in_the_list_exits_cleanly_and_restores_the_terminal() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let mut screen = Screen::open(home.path(), cwd.path());
    screen.wait_for_text("Agents");

    screen.send(ESC);
    let status = screen.wait_for_exit();
    assert!(status.success(), "{status:?}");
    assert!(
        !screen.alternate_screen_after_exit(),
        "the alternate screen was left entered"
    );
}

/// A directory with a `.git` folder, so `callbox config` offers its Project
/// tab without a `[projects."<dir>"]` entry for it.
#[test]
fn a_repository_s_working_directory_gets_a_project_tab() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    std::fs::create_dir(cwd.path().join(".git")).unwrap();
    let screen = Screen::open(home.path(), cwd.path());

    let text = screen.wait_for_text("Project");
    assert!(text.contains("Agents"), "{text:?}");
    assert!(text.contains("Volume"), "the default tab has it: {text:?}");

    // Volume is user-wide, so the project's tab has no row for it.
    screen.send(TAB);
    let text = screen.wait_for("the project tab", |s| !s.contains("Volume"));
    assert!(text.contains("Voice"), "{text:?}");
}

/// With no daemon running, the Status tab reads not running, with no say
/// row, listen off and no agents connected; reached with ↑←→↓ over the
/// tab bar, not only with Tab.
#[test]
fn the_status_tab_reads_not_running_and_is_reached_with_arrows() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let screen = Screen::open(home.path(), cwd.path());
    screen.wait_for_text("Agents");

    screen.send(UP); // from the list's first row to the tab bar
    let text = screen.wait_for("the tab bar's own hints", |s| s.contains("return"));
    assert!(text.contains("switch"), "{text:?}");
    assert!(text.contains("close"), "{text:?}");

    screen.send(RIGHT); // Agents -> Per agent
    screen.send(RIGHT); // Per agent -> You
    screen.send(RIGHT); // You -> Status
    screen.send(DOWN); // down to the Status tab's own rows
    // The You tab on the way has a Daemon row too; the hint to start
    // callbox is the Status tab's alone.
    let text = screen.wait_for_text("callbox start");
    for expected in [
        "Daemon",
        "Not running",
        "callbox start",
        "dictation",
        "off",
        "Agents",
        "none connected",
        "Config",
        "Models",
        "Pocket TTS, English",
    ] {
        assert!(text.contains(expected), "{expected:?} in {text:?}");
    }
    assert!(
        !text
            .lines()
            .any(|line| line.trim_start().starts_with("speech ")),
        "no speech row: {text:?}"
    );

    // ← clamps at Say rather than wrapping past it.
    screen.send(UP); // from the Status tab back to the tab bar
    screen.send(LEFT);
    screen.send(LEFT);
    screen.send(LEFT);
    screen.send(DOWN);
    // The voice row's help is the Agents tab's alone, so waiting for it
    // means the switch and the return to the list both landed.
    let text = screen.wait_for_text("The voice that speaks");
    assert!(!text.contains("Daemon"), "back on Say: {text:?}");
}

/// say on a free port, outside callbox, served for as long as the runtime
/// lives.
fn say_outside_callbox() -> (tokio::runtime::Runtime, u16) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let port = runtime.block_on(async {
        let listener = say::mcp::bind(0).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let config = say::config::Config {
            port,
            ..Default::default()
        };
        let speech = Arc::new(say::speech::Speech::new(
            Arc::new(say::engine::Pending::default()),
            Arc::new(say::engine::NullOutput::new()),
            600,
            config.voice,
        ));
        let projects = Arc::new(say::project::Projects::new(&config, None, |_| None));
        let shutdown = tokio_util::sync::CancellationToken::new();
        let router = say::mcp::router(
            speech,
            say::agents::AgentHosts::default(),
            projects,
            &config,
            say::mcp::Startup::started(),
            common::Feeds::default(),
            shutdown.clone(),
        );
        tokio::spawn(say::mcp::serve(listener, router, shutdown));
        port
    });
    (runtime, port)
}

/// A proxy the shell exports is for other machines: the screen still
/// finds say's `/health` on this one, though no daemon answers on the
/// socket under its home. Nothing listens at the proxy.
#[test]
fn the_status_tab_finds_say_past_a_proxy_in_the_environment() {
    let (_runtime, port) = say_outside_callbox();
    let proxy = format!("http://127.0.0.1:{}", free_port());
    let env = ["http_proxy", "HTTP_PROXY", "all_proxy", "ALL_PROXY"];
    let env = env.map(|name| (name, proxy.clone()));
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let screen = Screen::open_at(port, &env, home.path(), cwd.path());
    screen.wait_for_text("Agents");

    screen.send(TAB); // Agents -> Per agent
    screen.send(TAB); // Per agent -> You
    screen.send(TAB); // You -> Status
    let text = screen.wait_for_text("State         idle");
    assert!(text.contains("Not running"), "{text:?}");
}

/// A setting at the top of the file, outside its table, is an unknown
/// key: the screen says so, and saving another setting leaves it in the
/// file.
#[test]
fn a_setting_outside_its_table_is_named_and_left_alone() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join(".config/callbox")).unwrap();
    let file = home.path().join(".config/callbox/config.toml");
    std::fs::write(
        &file,
        "voice = \"eve\"\nkey = \"cmd+shift+d\"\n\n[speech]\nvolume = 0.8\n",
    )
    .unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let screen = Screen::open(home.path(), cwd.path());
    // say logs the same warning before the screen opens, while the
    // terminal still turns Enter into a newline: the hints are the
    // screen's alone, so wait for both.
    screen.wait_for("the warning under the hints", |s| {
        s.contains("Esc to close") && s.contains("key: unknown key, ignored (+1 more)")
    });

    screen.send(DOWN); // to the Volume row
    screen.send(ENTER);
    screen.wait_for_text("←/→ to adjust");
    screen.send(RIGHT);
    screen.wait_for_text("0.85");
    screen.send(ENTER);
    screen.wait_for("back at the list", |s| s.contains("to change"));
    assert_eq!(
        config_toml(&home),
        "voice = \"eve\"\nkey = \"cmd+shift+d\"\n\n[speech]\nvolume = 0.85\n"
    );
}

/// The Stats tab, reached after Status, with no database at all: the
/// empty state, its own sub-tab and date-range rows, and `r` cycling
/// the range even with nothing to show.
#[test]
fn the_stats_tab_shows_the_empty_state_with_no_database() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let screen = Screen::open(home.path(), cwd.path());
    screen.wait_for_text("Agents");

    screen.send(TAB); // Agents -> Per agent
    screen.send(TAB); // Per agent -> You
    screen.send(TAB); // You -> Status
    screen.send(TAB); // Status -> Stats
    let text = screen.wait_for_text("Nothing yet");
    assert!(text.contains("Overview"), "{text:?}");
    assert!(text.contains("Agents"), "{text:?}");
    assert!(text.contains("All time"), "{text:?}");
    assert!(text.contains("let an agent speak"), "{text:?}");

    screen.send(b"r");
    let text = screen.wait_for_text("Last 7 days");
    assert!(text.contains("Nothing yet"), "still empty: {text:?}");
}

/// A reply in the database, as the daemon records one: queued, then
/// played for `played_ms`. Returns once it can be read back.
fn recorded(db: &Path, agent: &str, characters: u32, played_ms: u64) {
    use say::store::{Recorder, Reply, Totals};
    let writer = say::store::Writer::spawn(db.to_path_buf());
    let key = say::store::next_reply_key();
    writer.queue_reply(
        key,
        Reply {
            at: say::db::now(),
            agent: agent.into(),
            voice: "charles".into(),
            language: "en".into(),
            characters,
        },
    );
    writer.reply_played(key, played_ms);
    let want = Totals {
        replies: 1,
        characters: characters.into(),
        listening_ms: played_ms,
    };
    let deadline = Instant::now() + TIMEOUT;
    while say::store::totals_since(db, "2000-01-01") != want {
        assert!(Instant::now() < deadline, "the reply was never written");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The Stats tab reads agents' replies from the database: the totals on
/// Overview, and each agent's own on the Agents sub-tab.
#[test]
fn the_stats_tab_shows_the_replies_in_the_database() {
    let home = tempfile::tempdir().unwrap();
    recorded(
        &home.path().join(".local/share/callbox/callbox.db"),
        "codex",
        40,
        3_000,
    );
    let cwd = tempfile::tempdir().unwrap();
    let screen = Screen::open(home.path(), cwd.path());
    screen.wait_for_text("Agents");

    screen.send(TAB); // Agents -> Per agent
    screen.send(TAB); // Per agent -> You
    screen.send(TAB); // You -> Status
    screen.send(TAB); // Status -> Stats
    let text = screen.wait_for_text("Chattiest agent  codex (100%)");
    for figure in [
        "Replies          1 ",
        "Listening        3s",
        "Characters       40",
        "(1 reply)",
    ] {
        assert!(text.contains(figure), "{figure:?} in {text:?}");
    }

    screen.send(UP); // to the sub-tab row
    screen.send(RIGHT); // Overview -> Agents
    let text = screen.wait_for_text("Replies 1 · Listening 3s");
    assert!(text.contains("codex (100%)"), "{text:?}");
}

/// The You tab, after Agents: listen's settings in the same screen,
/// saved under `[dictation]` in the same file, which the daemon reads again
/// itself: quitting restarts nothing.
#[test]
fn the_listen_tab_changes_listen_s_settings() {
    let home = home_with("charles", "0.8");
    let cwd = tempfile::tempdir().unwrap();
    let mut screen = Screen::open(home.path(), cwd.path());
    screen.wait_for_text("Agents");

    screen.send(TAB); // Agents -> Per agent
    screen.send(TAB); // Per agent -> You
    // The Key row's value is the system's: a Mac's key, or on Linux the
    // compositor's bind.
    let text = screen.wait_for_text("Sounds      on");
    assert!(text.contains("Key"), "{text:?}");

    // Off a Mac the language picks the model, in a row before Sounds.
    let language = listen::config::Language::offered(common::Os::HERE);
    if language {
        screen.send(DOWN); // to Language
        screen.send(RIGHT); // English -> Any language, saved at once
        screen.wait_for_text("Language    Any language");
    } else {
        assert!(!text.contains("Language"), "{text:?}");
    }
    screen.send(DOWN); // to Sounds
    screen.send(RIGHT); // on -> off
    screen.wait_for_text("Sounds      off");

    screen.send(ESC);
    let status = screen.wait_for_exit();
    assert!(status.success(), "{status:?}");
    assert!(
        !screen.alternate_screen_after_exit(),
        "the alternate screen was left entered"
    );
    let text = config_toml(&home);
    assert!(
        text.starts_with("[speech]\nvoice = \"charles\"\nvolume = 0.8\n"),
        "{text}"
    );
    let saved = if language {
        "[dictation]\nlanguage = \"any\"\nsounds = false\n"
    } else {
        "[dictation]\nsounds = false\n"
    };
    assert!(text.ends_with(saved), "{text}");
}
