//! `voice run`, the daemon, end to end: what it answers on its socket,
//! which parts it turns on as it starts, and what it remembers of them.
//! Each daemon's home is a temporary directory, and say's port one
//! nothing answers on or a stand-in holds, so no test fetches a model:
//! none turns listen on, and none turns say on where it could bind but
//! those that need the models, `cargo test --release -p voice --test
//! daemon -- --ignored`, whose homes link to the real cache's Kokoro.

use common::Os;
use common::paths::Paths;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The variables that would move voice's files out from under its home.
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

/// A port another service holds: what answers `/health` there is no say.
fn held_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let mut head = Vec::new();
            let mut byte = [0u8];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
            }
            let body = r#"{"name":"psst"}"#;
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    port
}

/// `voice`, with `home` as its home directory, so every file it reads or
/// writes is under there and never the user's own, and `port` as say's.
fn voice(home: &Path, port: u16) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_voice"));
    command
        .env("HOME", home)
        .env("VOICE_PORT", port.to_string());
    for xdg in XDG {
        command.env_remove(xdg);
    }
    #[cfg(windows)]
    command
        .env("USERPROFILE", home)
        .env("LOCALAPPDATA", home.join("AppData").join("Local"));
    command
}

/// Where voice keeps its files under `home`.
fn paths(home: &Path) -> Paths {
    Paths::resolve(Os::HERE, |name| {
        (name == "HOME").then(|| home.as_os_str().to_owned())
    })
}

/// What a command printed, and whether it succeeded.
struct Ran {
    stdout: String,
    stderr: String,
    ok: bool,
}

impl From<Output> for Ran {
    fn from(output: Output) -> Ran {
        Ran {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            ok: output.status.success(),
        }
    }
}

/// `voice <args>` under `home`, with `port` as say's.
fn cli(home: &Path, port: u16, args: &[&str]) -> Ran {
    voice(home, port).args(args).output().unwrap().into()
}

/// `voice run <args>` under a home, killed when dropped, even when a test
/// fails. Its stdout is a pipe, so it logs to the daily files.
struct Daemon<'a> {
    /// Taken once it has ended.
    child: Option<Child>,
    home: &'a Path,
    port: u16,
}

impl<'a> Daemon<'a> {
    /// Starts it and waits until it answers.
    fn start(home: &'a Path, port: u16, args: &[&str]) -> Daemon<'a> {
        let daemon = Daemon::spawn(home, port, args);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !daemon.cli(&["status"]).stdout.contains("voice: running") {
            assert!(Instant::now() < deadline, "the daemon never answered");
            sleep(Duration::from_millis(100));
        }
        daemon
    }

    fn spawn(home: &'a Path, port: u16, args: &[&str]) -> Daemon<'a> {
        let child = voice(home, port)
            .arg("run")
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        Daemon {
            child: Some(child),
            home,
            port,
        }
    }

    fn pid(&self) -> u32 {
        self.child.as_ref().unwrap().id()
    }

    fn cli(&self, args: &[&str]) -> Ran {
        cli(self.home, self.port, args)
    }

    /// `line` over the socket, and the daemon's reply, waited for as long
    /// as turning say off may take.
    fn send(&self, line: &str) -> String {
        let socket = paths(self.home).socket;
        common::ipc::send_within(&socket, line, Duration::from_secs(15)).unwrap()
    }

    /// Waits up to 60 s for say to come on.
    fn wait_for_say(&self) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !self.cli(&["status"]).stdout.contains("\nsay: on\n") {
            assert!(Instant::now() < deadline, "say never came on");
            sleep(Duration::from_millis(250));
        }
    }

    /// How it ended, if it does within `limit`, and what it printed.
    fn ended_within(mut self, limit: Duration) -> Ran {
        let deadline = Instant::now() + limit;
        let child = self.child.as_mut().unwrap();
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "still running after {limit:?}");
            sleep(Duration::from_millis(50));
        }
        let child = self.child.take().unwrap();
        child.wait_with_output().unwrap().into()
    }
}

impl Drop for Daemon<'_> {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The names of what is in `dir`, sorted; none when it is not there.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// What is in the cache under `paths`, but for the log directory, which
/// sits in it on Linux.
fn cached(paths: &Paths) -> Vec<String> {
    let names = names(&paths.cache).into_iter();
    names
        .filter(|name| paths.cache.join(name) != paths.logs)
        .collect()
}

#[test]
fn the_daemon_runs_with_nothing_on_and_answers() {
    let home = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(home.path(), free_port(), &[]);
    let pid = daemon.pid();

    let status = daemon.cli(&["status"]);
    assert!(status.ok, "{}", status.stderr);
    assert_eq!(
        status.stdout,
        format!(
            "voice: running, v{}, pid {pid}\nsay: off\nlisten: off\n",
            env!("CARGO_PKG_VERSION")
        )
    );

    let json = daemon.cli(&["status", "--json"]);
    assert!(json.ok, "{}", json.stderr);
    let json: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
    assert_eq!(json["daemon"]["say"]["state"], "off", "{json}");
    assert_eq!(json["daemon"]["listen"]["state"], "off", "{json}");
    assert_eq!(json["daemon"]["pid"], pid, "{json}");
    assert!(json["say"].is_null(), "{json}");

    let key = daemon.cli(&["key", "press"]);
    assert!(!key.ok);
    assert_eq!(
        key.stderr,
        "voice: listen is off; `voice start listen` turns it on\n"
    );
    assert_eq!(daemon.send("off say"), "not running");
    assert_eq!(daemon.send("hear"), "error: not yet");
    assert_eq!(daemon.send("on both"), "error: unknown command \"on both\"");

    let paths = paths(home.path());
    assert_eq!(cached(&paths), ["voice.sock"]);
    let logs = names(&paths.logs);
    assert_eq!(logs.len(), 1, "{logs:?}");
    assert!(logs[0].starts_with("voice.log."), "{logs:?}");
    let log = std::fs::read_to_string(paths.logs.join(&logs[0])).unwrap();
    assert!(log.contains(&format!("voice running, pid {pid}")), "{log}");
    assert!(!paths.data.exists(), "no parts.toml, and no data");
    assert!(!paths.config.exists(), "no config");
}

#[test]
fn a_second_daemon_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let port = free_port();
    let _first = Daemon::start(home.path(), port, &[]);
    let second = Daemon::spawn(home.path(), port, &[]).ended_within(Duration::from_secs(5));
    assert!(!second.ok);
    assert!(
        second.stderr.contains("voice is already running"),
        "{}",
        second.stderr
    );
}

#[test]
fn turning_say_on_against_a_held_port_is_refused_and_not_saved() {
    let home = tempfile::tempdir().unwrap();
    let port = held_port();
    let daemon = Daemon::start(home.path(), port, &[]);
    assert_eq!(
        daemon.send("on say"),
        format!("error: port {port} is held by another service; stop it first")
    );
    let status = daemon.cli(&["status"]).stdout;
    assert_eq!(status.lines().nth(1), Some("say: off"), "{status}");
    assert!(!paths(home.path()).data.join("parts.toml").exists());
}

#[test]
fn a_part_saved_on_is_tried_at_start_and_its_failure_is_reported() {
    let home = tempfile::tempdir().unwrap();
    let port = held_port();
    let parts = paths(home.path()).data.join("parts.toml");
    std::fs::create_dir_all(parts.parent().unwrap()).unwrap();
    std::fs::write(&parts, "say = true\nlisten = false\n").unwrap();

    let daemon = Daemon::start(home.path(), port, &[]);
    let status = daemon.cli(&["status"]).stdout;
    assert!(
        status.contains(&format!(
            "\nsay: failed: port {port} is held by another service; stop it first\n"
        )),
        "{status}"
    );
    assert!(status.ends_with("\nlisten: off\n"), "{status}");

    assert_eq!(daemon.send("off say"), "stopped");
    assert_eq!(
        std::fs::read_to_string(&parts).unwrap(),
        "say = false\nlisten = false\n"
    );
    let status = daemon.cli(&["status"]).stdout;
    assert_eq!(status.lines().nth(1), Some("say: off"), "{status}");

    drop(daemon);
    let again = Daemon::start(home.path(), port, &[]);
    let status = again.cli(&["status"]).stdout;
    assert_eq!(status.lines().nth(1), Some("say: off"), "{status}");
}

#[test]
fn a_forced_run_leaves_the_saved_parts_alone_and_ends_when_its_part_fails() {
    let home = tempfile::tempdir().unwrap();
    let port = held_port();
    let paths = paths(home.path());
    let parts = paths.data.join("parts.toml");
    std::fs::create_dir_all(&paths.data).unwrap();
    std::fs::write(&parts, "say = false\nlisten = true\n").unwrap();

    let run = Daemon::spawn(home.path(), port, &["say"]).ended_within(Duration::from_secs(10));
    assert!(!run.ok);
    assert_eq!(
        run.stderr,
        format!("voice: port {port} is held by another service; stop it first\n")
    );
    assert_eq!(
        std::fs::read_to_string(&parts).unwrap(),
        "say = false\nlisten = true\n"
    );
    let cache = cached(&paths);
    assert!(
        cache.is_empty() || cache == ["voice.sock"],
        "listen was turned on: {cache:?}"
    );
}

/// `voice stop` and `voice start` ask the daemon that answers: never run
/// `voice start` here without one, or it would register a job with the
/// real launchd under this home, nor `voice start listen`, which fetches
/// listen's model.
#[test]
fn stop_and_start_turn_a_part_off_and_on_in_the_running_daemon() {
    let home = tempfile::tempdir().unwrap();
    let port = held_port();
    let parts = paths(home.path()).data.join("parts.toml");
    std::fs::create_dir_all(parts.parent().unwrap()).unwrap();
    std::fs::write(&parts, "say = true\nlisten = false\n").unwrap();
    let daemon = Daemon::start(home.path(), port, &[]);

    let stop = daemon.cli(&["stop", "say"]);
    assert!(stop.ok, "{}", stop.stderr);
    assert_eq!(stop.stdout, "say stopped\n");
    let again = daemon.cli(&["stop", "say"]);
    assert!(again.ok, "{}", again.stderr);
    assert_eq!(again.stdout, "say is not running\n");
    assert_eq!(
        std::fs::read_to_string(&parts).unwrap(),
        "say = false\nlisten = false\n"
    );

    // Refused before the daemon is asked.
    let start = daemon.cli(&["start", "say"]);
    assert!(!start.ok);
    assert!(
        start.stderr.contains("is held by another service"),
        "{}",
        start.stderr
    );
    let status = daemon.cli(&["status"]).stdout;
    assert_eq!(status.lines().nth(1), Some("say: off"), "{status}");
}

/// `at` as a link to the real cache's `model`.
fn link(model: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(model, at).unwrap();
    #[cfg(windows)]
    if model.is_dir() {
        std::os::windows::fs::symlink_dir(model, at).unwrap();
    } else {
        std::os::windows::fs::symlink_file(model, at).unwrap();
    }
}

/// say's models in `home`'s cache, as links to the real cache's Kokoro,
/// its voices and naist-jdic.
fn link_say_s_models(home: &Path) {
    let cache = paths(home).cache;
    std::fs::create_dir_all(&cache).unwrap();
    let real = Paths::here().cache;
    for name in names(&real) {
        if name.starts_with("kokoro-") || name == "naist-jdic-0.15.0" {
            link(&real.join(&name), &cache.join(&name));
        }
    }
}

/// `POST /shutdown` to say on `port`, as an old `voice stop` sends it.
fn shut_down(port: u16) {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        stream,
        "POST /shutdown HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut reply = String::new();
    let _ = stream.read_to_string(&mut reply);
    assert!(reply.starts_with("HTTP/1.1 2"), "{reply}");
}

#[test]
#[ignore = "needs the models"]
fn say_turns_on_and_off_in_the_running_daemon() {
    use rmcp::ServiceExt;
    use rmcp::model::{ClientCapabilities, Implementation, InitializeRequestParams};
    use rmcp::transport::StreamableHttpClientTransport;
    use say::mcp::{self, Probe};

    let home = tempfile::tempdir().unwrap();
    let port = free_port();
    let paths = paths(home.path());
    link_say_s_models(home.path());

    let daemon = Daemon::start(home.path(), port, &[]);
    assert_eq!(daemon.send("on say"), "ok");
    daemon.wait_for_say();

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let tools = runtime.block_on(async {
        let uri = format!("http://127.0.0.1:{port}/mcp");
        let client = InitializeRequestParams::new(
            ClientCapabilities::default(),
            Implementation::new("test", "1.0"),
        )
        .serve(StreamableHttpClientTransport::from_uri(uri))
        .await
        .unwrap();
        let tools = client.list_all_tools().await.unwrap();
        client.cancel().await.unwrap();
        tools
    });
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    assert_eq!(names, ["say"]);
    assert_eq!(
        std::fs::read_to_string(paths.data.join("parts.toml")).unwrap(),
        "say = true\nlisten = false\n"
    );

    assert_eq!(daemon.send("off say"), "stopped");
    let deadline = Instant::now() + Duration::from_secs(15);
    while runtime.block_on(mcp::probe(port)) != Probe::Free {
        assert!(Instant::now() < deadline, "say's port is still answered");
        sleep(Duration::from_millis(100));
    }
    let status = daemon.cli(&["status"]).stdout;
    assert!(status.contains("\nsay: off\n"), "{status}");
    assert!(
        status.starts_with("voice: running"),
        "still answers: {status}"
    );

    // A `/shutdown` is an off too, and saved as one.
    assert_eq!(daemon.send("on say"), "ok");
    daemon.wait_for_say();
    shut_down(port);
    let deadline = Instant::now() + Duration::from_secs(15);
    while !daemon.cli(&["status"]).stdout.contains("\nsay: off\n") {
        assert!(Instant::now() < deadline, "say still on after /shutdown");
        sleep(Duration::from_millis(250));
    }
    assert_eq!(
        std::fs::read_to_string(paths.data.join("parts.toml")).unwrap(),
        "say = false\nlisten = false\n"
    );
}

/// `voice run say` is a developer run of say alone: it ends, cleanly,
/// once say does, as on a `/shutdown`.
#[test]
#[ignore = "needs the models"]
fn the_daemon_ends_once_say_is_shut_down() {
    let home = tempfile::tempdir().unwrap();
    let port = free_port();
    link_say_s_models(home.path());
    let daemon = Daemon::start(home.path(), port, &["say"]);
    daemon.wait_for_say();
    shut_down(port);
    let run = daemon.ended_within(Duration::from_secs(15));
    assert!(run.ok, "{}", run.stderr);
    assert!(!paths(home.path()).data.join("parts.toml").exists());
}
