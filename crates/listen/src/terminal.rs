//! Words sent straight to a terminal, with no window brought to the front
//! and no key typed: an app that has its terminals' text from a command
//! takes a dictation from that, and the keyboard is for when it does not.
//!
//! Rex takes every dictation: its command types the text it reads, and
//! presses Return only when asked to. Herdr takes the turns of live mode
//! alone, as its core always presses Enter after what it pastes. It waits
//! first for a person to finish what they are writing there
//! (`Terminal::waits`), so a turn is handed to it on a thread of its own.
//!
//! The terminal is the one with focus in the window as the dictation
//! starts, found on a thread meanwhile (`focused`). Only commands that are
//! the app's own are run, as `focus` says, and the words go to them as
//! input, never as arguments, which a list of processes shows.

use crate::focus::{herdr, run};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// The longest the terminal with focus is looked for: in about 60 ms both
/// apps have told it.
const FIND: Duration = Duration::from_secs(1);
/// The longest Herdr's core has to greet, before it has any words.
const GREET: Duration = Duration::from_secs(2);
/// The longest it has to send them: it holds them for a draft left
/// unfinished, 60 s after its last key unless set otherwise, and then
/// watches a few seconds for the program to start.
const HELD: Duration = Duration::from_secs(90);
/// The longest each of Rex's commands has.
const TYPE: Duration = Duration::from_secs(2);
/// Between the text and Return, so the program takes them apart.
const PAUSE: Duration = Duration::from_millis(30);

/// Set where callbox was started from a terminal of theirs, these would
/// have a command act for that terminal, or on it.
const INHERITED: [&str; 5] = [
    "HC_TERMINAL_ID",
    "REX_BLOCK",
    "REX_SESSION",
    "REX_CLIENT",
    "REX_SERVER",
];

/// What came of sending words to a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    Yes,
    /// None of them were: they may be typed instead.
    No,
    /// They, or some, may have been: typed as well, they would be there
    /// twice.
    Unsure,
}

/// A terminal that takes a dictation's words without the keyboard.
pub trait Terminal: Send {
    /// It may take its time, as it waits for a draft there to be done
    /// with.
    fn waits(&self) -> bool;

    /// Take back the `erase` characters before the cursor, put `text`
    /// there, and press Return if `enter`.
    fn send(self: Box<Self>, erase: usize, text: &str, enter: bool) -> Sent;
}

/// An app whose terminals take words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum App {
    Herdr,
    Rex,
}

impl App {
    /// The one `program`, an app's executable, is of, if it takes the
    /// words of a dictation, a turn of live mode if `live`.
    pub fn of(program: &Path, live: bool) -> Option<App> {
        if rex(program) {
            Some(App::Rex)
        } else {
            (live && herdr::is(program)).then_some(App::Herdr)
        }
    }
}

/// Whether a program is the app's own, and so may be run.
pub type Trusted = fn(&Path) -> bool;

/// The terminal with focus now in `app`, whose executable is `program`,
/// with `home` the user's home directory, where Herdr's core is. Found on
/// a thread of its own: this does not wait.
pub fn focused(app: App, program: PathBuf, home: PathBuf, trusted: Trusted) -> Box<dyn Terminal> {
    let until = Instant::now() + FIND;
    let (tell, found) = channel();
    std::thread::spawn(move || {
        let _ = tell.send(match app {
            App::Herdr => find_herdr(&program, &home, trusted, until),
            App::Rex => find_rex(&program, trusted, until),
        });
    });
    Box::new(Focused {
        app,
        found,
        until,
        trusted,
    })
}

struct Focused {
    app: App,
    /// The command that reaches it, and its name there.
    found: Receiver<Option<(PathBuf, String)>>,
    until: Instant,
    trusted: Trusted,
}

impl Terminal for Focused {
    fn waits(&self) -> bool {
        self.app == App::Herdr
    }

    fn send(self: Box<Self>, erase: usize, text: &str, enter: bool) -> Sent {
        let left = self.until.saturating_duration_since(Instant::now());
        let Some((program, name)) = self.found.recv_timeout(left).ok().flatten() else {
            tracing::info!("{:?} told no terminal to send the words to", self.app);
            return Sent::No;
        };
        // Again, as it may have changed since it was found.
        if !(self.trusted)(&program) {
            return Sent::No;
        }
        let text = line(text);
        let sent = match self.app {
            App::Herdr => send_herdr(&program, &name, &text),
            App::Rex => send_rex(&program, &name, erase, &text, enter),
        };
        if sent == Sent::Yes {
            tracing::info!("sent through {:?}", self.app);
        }
        sent
    }
}

/// `text` as one line: in a terminal a line break is Return, and other
/// control characters are keys too.
fn line(text: &str) -> String {
    text.replace(|c: char| c.is_control(), " ")
}

/// `program`, to be run as if from no terminal.
fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    for name in INHERITED {
        command.env_remove(name);
    }
    command
}

/// Herdr's core and the terminal with focus in its window.
fn find_herdr(
    app: &Path,
    home: &Path,
    trusted: Trusted,
    until: Instant,
) -> Option<(PathBuf, String)> {
    let core = herdr::core(home).into_iter().find(|core| core.exists())?;
    if !trusted(&core) {
        return None;
    }
    let (focus, ls) = herdr::asked(app, &trusted, until)?;
    Some((core, herdr::terminal(&ls, &focus)?))
}

/// Has `core` paste `text` into `terminal` and press Enter, over its API:
/// its command for that takes the text as an argument. No caller is named,
/// as the words are a person's: an agent's would be marked as from it.
fn send_herdr(core: &Path, terminal: &str, text: &str) -> Sent {
    let Ok(mut child) = command(core)
        .arg("connect")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return Sent::No;
    };
    let sent = match (child.stdin.take(), child.stdout.take()) {
        (Some(stdin), Some(stdout)) => {
            let (said, answers) = channel();
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if said.send(line).is_err() {
                        break;
                    }
                }
            });
            talk(stdin, &answers, terminal, text)
        }
        _ => Sent::No,
    };
    let _ = child.kill();
    let _ = child.wait();
    sent
}

/// Greets the core, so one that is not there or speaks another protocol
/// is known before it has the words, and then gives it them.
fn talk(mut stdin: impl Write, answers: &Receiver<String>, terminal: &str, text: &str) -> Sent {
    let mut ask = |id: u64, method: &str, params: Value, within: Duration| {
        let until = Instant::now() + within;
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(stdin, "{request}").ok()?;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let answer: Value =
                serde_json::from_str(&answers.recv_timeout(left).ok()?).unwrap_or_default();
            if answer["id"] == id {
                return Some(answer);
            }
        }
    };
    let greeted = ask(1, "hello", json!({"generation": 1}), GREET);
    if greeted.is_none_or(|answer| answer.get("result").is_none()) {
        tracing::info!("Herdr's core did not answer");
        return Sent::No;
    }
    let params = json!({"terminal": terminal, "text": text});
    let Some(answer) = ask(2, "terminal.send", params, HELD) else {
        tracing::info!("Herdr's core never said whether it sent them");
        return Sent::Unsure;
    };
    if answer.get("result").is_some() {
        return Sent::Yes;
    }
    // Never its message, only the kind of error.
    let kind = answer["error"]["data"]["kind"].as_str().unwrap_or("other");
    tracing::info!("Herdr's core did not send them: {kind}");
    // A core it lost touch with may still have typed them.
    if kind == "unavailable" {
        Sent::Unsure
    } else {
        Sent::No
    }
}

/// Whether `app`, an executable, is Rex's: `Rex` in `Rex.app`.
fn rex(app: &Path) -> bool {
    app.file_name().is_some_and(|name| name == "Rex")
        && app.components().any(|part| part.as_os_str() == "Rex.app")
}

/// Rex's command, in the bundle `app`, its executable, is in.
pub fn rex_command(app: &Path) -> Option<PathBuf> {
    let contents = app.parent()?.parent()?;
    Some(contents.join("Helpers/Rex Server.rex/Contents/MacOS/rex"))
}

/// Rex's command and the block with focus in the app's window.
fn find_rex(app: &Path, trusted: Trusted, until: Instant) -> Option<(PathBuf, String)> {
    let rex = rex_command(app)?;
    if !trusted(&rex) {
        return None;
    }
    let call = |method: &str, args: Value| {
        let args = args.to_string();
        run(rex_told(&rex, &["api", "call", method, &args]).stdin(Stdio::null()))?.finish(until)
    };
    let session = session(&call("client.list", json!({"kinds": ["app"]}))?)?;
    let block = block(&call("session.view", json!({ "session_id": session }))?)?;
    Some((rex, block))
}

/// Rex's command with `args`, for the server that runs: none is started.
fn rex_told(rex: &Path, args: &[&str]) -> Command {
    let mut command = command(rex);
    command.arg("--autostart=false").args(args);
    command
}

/// The session Rex's app shows, as `client.list` tells: the one those on
/// this machine are attached to, if it is the only one. Nothing says which
/// of several is in the window.
fn session(clients: &str) -> Option<String> {
    let clients: Value = serde_json::from_str(clients).ok()?;
    let mut sessions: Vec<&str> = clients["clients"]
        .as_array()?
        .iter()
        .filter(|client| {
            client["info"]["kind"] == "app"
                && client["principal"]["transport"] == "unix"
                && client["connection_state"] != "lost"
        })
        .filter_map(|client| client["session_ids"].as_array())
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    sessions.sort_unstable();
    sessions.dedup();
    match sessions[..] {
        [session] => Some(session.to_string()),
        _ => None,
    }
}

/// The block that typing goes to in a session, as `session.view` tells it.
fn block(view: &str) -> Option<String> {
    let view: Value = serde_json::from_str(view).ok()?;
    let active = view["active_window_id"].as_str()?;
    let window = view["windows"]
        .as_array()?
        .iter()
        .find(|window| window["window_id"] == active)?;
    window["focused_block_id"].as_str().map(String::from)
}

/// Has Rex type `text` in `block`, after `erase` presses of Backspace, and
/// then press Return if `enter`.
fn send_rex(rex: &Path, block: &str, erase: usize, text: &str, enter: bool) -> Sent {
    let Some(mut typing) = run(rex_told(rex, &["send", "-b", block]).stdin(Stdio::piped())) else {
        return Sent::No;
    };
    let given = typing.give(&("\u{7f}".repeat(erase) + text));
    match typing.end(Instant::now() + TYPE) {
        (Some(_), Some(status)) if status.success() && given.is_ok() => {}
        (Some(_), Some(status)) if !status.success() => {
            tracing::info!("Rex did not type them");
            return Sent::No;
        }
        _ => {
            tracing::info!("Rex never said whether it typed them");
            return Sent::Unsure;
        }
    }
    if !enter {
        return Sent::Yes;
    }
    std::thread::sleep(PAUSE);
    let pressed = run(rex_told(rex, &["send-key", "-b", block, "enter"]).stdin(Stdio::null()))
        .and_then(|key| key.succeeded(Instant::now() + TYPE));
    if pressed.is_none() {
        tracing::info!("Rex typed them, and did not press Return");
        return Sent::Unsure;
    }
    Sent::Yes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rex_takes_every_dictation_and_herdr_live_turns_alone() {
        let herdr = Path::new("/Applications/Herdr.app/Contents/MacOS/Herdr");
        let rex = Path::new("/Applications/Rex.app/Contents/MacOS/Rex");
        assert_eq!(App::of(herdr, true), Some(App::Herdr));
        assert_eq!(App::of(herdr, false), None);
        assert_eq!(App::of(rex, true), Some(App::Rex));
        assert_eq!(App::of(rex, false), Some(App::Rex));
        for other in [
            "/Applications/Ghostty.app/Contents/MacOS/ghostty",
            "/usr/local/bin/Rex",
            "/Applications/Rex.app/Contents/MacOS/Other",
        ] {
            assert_eq!(App::of(Path::new(other), true), None, "{other}");
        }
    }

    /// Only a session the apps on this machine show alone is sure to be
    /// the one in their window.
    #[test]
    fn rex_s_session_is_the_one_its_app_shows() {
        let app = |transport: &str, state: &str, sessions: &[&str]| {
            json!({
                "info": {"kind": "app"},
                "principal": {"transport": transport},
                "connection_state": state,
                "session_ids": sessions,
            })
        };
        let one = |clients: Vec<Value>| session(&json!({ "clients": clients }).to_string());
        let mac = app("unix", "connected", &["session:1"]);
        assert_eq!(one(vec![mac.clone()]).as_deref(), Some("session:1"));
        // An iPhone shows another, and an app that quit did.
        let phone = app("tailscale", "connected", &["session:2"]);
        let quit = app("unix", "lost", &["session:3"]);
        assert_eq!(
            one(vec![phone, quit, mac.clone(), mac.clone()]).as_deref(),
            Some("session:1")
        );
        let both = app("unix", "connected", &["session:1", "session:2"]);
        assert_eq!(one(vec![both]), None);
        assert_eq!(one(vec![mac, app("unix", "", &["session:2"])]), None);
        assert_eq!(one(vec![app("unix", "connected", &[])]), None);
        let command = json!({"info": {"kind": "cli"}, "principal": {"transport": "unix"},
            "session_ids": ["session:1"]});
        assert_eq!(one(vec![command]), None);
        assert_eq!(session(""), None);
    }

    #[test]
    fn rex_s_block_is_the_active_window_s_focused_one() {
        assert_eq!(block(VIEW).as_deref(), Some("block:b"));
        assert_eq!(block(r#"{"windows": null}"#), None);
        assert_eq!(block(""), None);
    }

    #[test]
    fn no_line_break_reaches_a_terminal() {
        assert_eq!(line("One.\nTwo.\r\nThree\u{1b}."), "One. Two.  Three .");
        assert_eq!(line("Gülsu 😀 "), "Gülsu 😀 ");
    }

    const VIEW: &str = r#"{"revision": 7, "session_id": "session:1", "active_window_id": "window:2",
      "windows": [{"window_id": "window:1", "focused_block_id": "block:a", "layers": []},
                  {"window_id": "window:2", "focused_block_id": "block:b", "layers": []}]}"#;

    /// Commands that stand in for the apps', each a script that keeps the
    /// arguments it was run with in `args` and what it read in `input`.
    #[cfg(unix)]
    mod run {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        struct Apps(tempfile::TempDir);

        impl Apps {
            fn new() -> Apps {
                Apps(tempfile::tempdir().unwrap())
            }

            /// `body` as the program `path` names in the directory.
            fn script(&self, path: &str, body: &str) -> PathBuf {
                let path = self.0.path().join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                let dir = self.0.path().display();
                let script = format!("#!/bin/sh\ncd '{dir}'\necho \"$@\" >> args\n{body}\n");
                std::fs::write(&path, script).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
                path
            }

            fn kept(&self, name: &str) -> String {
                std::fs::read_to_string(self.0.path().join(name)).unwrap_or_default()
            }

            /// A Herdr whose focused terminal is `t4`, and whose core
            /// greets and then answers what it is told with `answer`.
            fn herdr(&self, answer: &str) -> PathBuf {
                let hello = r#"{"id":1,"jsonrpc":"2.0","result":{"generation":1}}"#;
                let core = format!(
                    "env | grep HC_TERMINAL_ID >> args\n\
                     read -r line; echo \"$line\" >> input; echo '{hello}'\n\
                     read -r line; echo \"$line\" >> input\n{answer}"
                );
                self.script(
                    ".local/share/herdr-core/current/Contents/MacOS/herdr-core",
                    &core,
                );
                let status = r#"{"space": "sp2", "focused_pane": "p4"}"#;
                let ls = r#"{"spaces": [{"id": "sp2", "machine": null, "tabs": [{"terminals": [
                    {"terminal": "t3", "pane": "p3"}, {"terminal": "t4", "pane": "p4"}]}]}]}"#;
                self.script(
                    "Herdr.app/Contents/MacOS/Herdr",
                    &format!("case $1 in status) echo '{status}';; ls) echo '{ls}';; esac"),
                )
            }

            /// A Rex whose focused block is `block:b`, and whose command
            /// does `send` and `key` as told to send text and a key.
            fn rex(&self, send: &str, key: &str) -> PathBuf {
                let clients = r#"{"clients": [{"info": {"kind": "app"},
                    "principal": {"transport": "unix"}, "session_ids": ["session:1"]}]}"#;
                self.script(
                    "Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex",
                    &format!(
                        "case \"$*\" in\n*client.list*) echo '{clients}';;\n\
                         *session.view*session:1*) echo '{VIEW}';;\n\
                         *send-key*) {key};;\n*send*) {send};;\nesac"
                    ),
                );
                self.0.path().join("Rex.app/Contents/MacOS/Rex")
            }

            fn send(&self, program: PathBuf, erase: usize, text: &str, enter: bool) -> Sent {
                let app = App::of(&program, true).expect("no such app");
                focused(app, program, self.0.path().into(), |_| true).send(erase, text, enter)
            }
        }

        fn error(kind: &str) -> String {
            format!(
                r#"echo '{{"id":2,"jsonrpc":"2.0","error":{{"code":-32000,"message":"no","data":{{"kind":"{kind}"}}}}}}'"#
            )
        }

        const OK: &str = r#"echo '{"method":"note"}'; echo '{"id":2,"jsonrpc":"2.0","result":{"turn":3}}'; sleep 5"#;

        /// The words go to the focused terminal as the core's input, whole
        /// and as one line, and never as an argument.
        #[test]
        fn herdr_s_core_is_told_the_words_in_its_input() {
            let apps = Apps::new();
            let herdr = apps.herdr(OK);
            let started = Instant::now();
            assert_eq!(apps.send(herdr, 0, "Say \"hi\"\nto it.", true), Sent::Yes);
            assert!(started.elapsed() < Duration::from_secs(4), "not let go");
            let input = apps.kept("input");
            let told: Vec<Value> = input
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert_eq!(told[0]["method"], "hello");
            assert_eq!(told[1]["method"], "terminal.send");
            assert_eq!(
                told[1]["params"],
                json!({"terminal": "t4", "text": "Say \"hi\" to it."})
            );
            let args = apps.kept("args");
            assert!(args.lines().any(|line| line == "connect"), "{args}");
            assert!(!args.contains("hi"), "{args}");
            assert!(!args.contains("HC_TERMINAL_ID"), "{args}");
        }

        /// A core that says no has typed nothing; one gone quiet once it
        /// has the words may have.
        #[test]
        fn herdr_s_core_says_whether_it_sent_them() {
            for (answer, sent) in [
                (error("finished"), Sent::No),
                (error("blocked"), Sent::No),
                (error("unavailable"), Sent::Unsure),
                ("exit 0".into(), Sent::Unsure),
            ] {
                let apps = Apps::new();
                let herdr = apps.herdr(&answer);
                assert_eq!(apps.send(herdr, 0, "Hi.", true), sent, "{answer}");
            }
        }

        /// With no core, one that does not greet, or no terminal in front,
        /// nothing was sent.
        #[test]
        fn a_herdr_that_cannot_be_reached_is_sent_nothing() {
            let core = ".local/share/herdr-core/current/Contents/MacOS/herdr-core";
            let apps = Apps::new();
            let herdr = apps.herdr(OK);
            apps.script(core, "echo 'no core'; exit 1");
            assert_eq!(apps.send(herdr.clone(), 0, "Hi.", true), Sent::No);
            std::fs::remove_file(apps.0.path().join(core)).unwrap();
            assert_eq!(apps.send(herdr.clone(), 0, "Hi.", true), Sent::No);
            apps.herdr(OK);
            apps.script("Herdr.app/Contents/MacOS/Herdr", "echo '{}'");
            assert_eq!(apps.send(herdr, 0, "Hi.", true), Sent::No);
            assert!(!apps.kept("input").contains("Hi."));
        }

        /// Neither app's command is run unless it is the app's own.
        #[test]
        fn a_command_that_is_not_the_app_s_own_is_never_run() {
            let apps = Apps::new();
            for program in [apps.herdr(OK), apps.rex("cat >> input", ":")] {
                let app = App::of(&program, true).unwrap();
                let terminal = focused(app, program, apps.0.path().into(), |_| false);
                assert_eq!(terminal.send(0, "Hi.", true), Sent::No);
            }
            assert_eq!(apps.kept("args"), "");
        }

        /// Rex types what its command reads, and nothing after it: Return
        /// is a command of its own, for a turn of live mode alone.
        #[test]
        fn rex_s_command_reads_the_words_and_presses_return_only_if_told() {
            for enter in [false, true] {
                let apps = Apps::new();
                let rex = apps.rex("cat >> input", "echo '<enter>' >> input");
                assert_eq!(apps.send(rex, 0, "Run the\ntests. ", enter), Sent::Yes);
                let end = if enter { "<enter>\n" } else { "" };
                assert_eq!(apps.kept("input"), format!("Run the tests. {end}"));
                let args = apps.kept("args");
                assert!(args.contains("send -b block:b"), "{args}");
                assert_eq!(args.contains("send-key -b block:b enter"), enter, "{args}");
                assert!(!args.contains("tests"), "{args}");
                let commands = args.lines().count();
                let local = args.matches("--autostart=false").count();
                assert_eq!(commands, local, "a server may be started: {args}");
            }
        }

        /// A dictation joined to the one before it takes its full stop
        /// back as Backspace would.
        #[test]
        fn rex_takes_back_what_stands_before_the_words() {
            let apps = Apps::new();
            let rex = apps.rex("cat >> input", ":");
            assert_eq!(apps.send(rex, 2, " and lint. ", false), Sent::Yes);
            assert_eq!(apps.kept("input"), "\u{7f}\u{7f} and lint. ");
        }

        /// Text Rex refused was not typed; with only Return refused, it
        /// was, and is not typed again.
        #[test]
        fn rex_says_whether_it_typed_them() {
            let apps = Apps::new();
            let rex = apps.rex("cat > /dev/null; exit 1", ":");
            assert_eq!(apps.send(rex, 0, "Hi.", true), Sent::No);
            assert!(!apps.kept("args").contains("send-key"));
            let rex = apps.rex("cat > /dev/null", "exit 1");
            assert_eq!(apps.send(rex, 0, "Hi.", true), Sent::Unsure);
        }
    }
}
