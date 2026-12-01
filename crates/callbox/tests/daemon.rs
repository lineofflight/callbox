//! `callbox run`, the daemon, end to end: what it answers on its socket,
//! say on whenever it runs, listen as remembered, and how it stops. Each
//! daemon's home is a temporary directory, and say's port one a stand-in
//! holds, so no test fetches a model: none turns listen on, and say fails
//! to bind at once but in those that need the models, `cargo test
//! --release -p callbox --test daemon -- --ignored`, whose ports are free
//! and whose homes link to the real cache's Pocket files, one by one.

use common::Os;
use common::paths::Paths;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::thread::sleep;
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

/// `callbox`, with `home` as its home directory, so every file it reads or
/// writes is under there and never the user's own, and `port` as say's.
fn callbox(home: &Path, port: u16) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_callbox"));
    command
        .env("HOME", home)
        .env("CALLBOX_PORT", port.to_string());
    for xdg in XDG {
        command.env_remove(xdg);
    }
    #[cfg(windows)]
    command
        .env("USERPROFILE", home)
        .env("LOCALAPPDATA", home.join("AppData").join("Local"));
    command
}

/// Where callbox keeps its files under `home`.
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

/// `callbox <args>` under `home`, with `port` as say's.
fn cli(home: &Path, port: u16, args: &[&str]) -> Ran {
    callbox(home, port).args(args).output().unwrap().into()
}

/// `callbox run <args>` under a home, killed when dropped, even when a test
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
        while !daemon.answers() {
            assert!(Instant::now() < deadline, "the daemon never answered");
            sleep(Duration::from_millis(100));
        }
        daemon
    }

    /// Whether `callbox status` finds callbox running, or starting.
    fn answers(&self) -> bool {
        let status = self.cli(&["status"]).stdout;
        status.starts_with("callbox: running") || status.starts_with("callbox: starting")
    }

    fn spawn(home: &'a Path, port: u16, args: &[&str]) -> Daemon<'a> {
        let child = callbox(home, port)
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
    /// as stopping may take.
    fn send(&self, line: &str) -> String {
        let socket = paths(self.home).socket;
        common::ipc::send_within(&socket, line, Duration::from_secs(15)).unwrap()
    }

    /// Waits up to 60 s for say to come on, its `/health` under callbox's
    /// line, and returns what `callbox status` said then.
    fn wait_for_say(&self) -> String {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let status = self.cli(&["status"]).stdout;
            if status.starts_with("callbox: running") && status.contains("\n  State: idle\n") {
                return status;
            }
            assert!(Instant::now() < deadline, "say never came on: {status}");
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

/// say cannot bind, so it reads failed, with why, under callbox's line:
/// callbox runs on, listen with it, and nothing is saved.
#[test]
fn the_daemon_runs_with_say_failed_when_its_port_is_held() {
    let home = tempfile::tempdir().unwrap();
    let port = held_port();
    let daemon = Daemon::start(home.path(), port, &[]);
    let pid = daemon.pid();

    let status = daemon.cli(&["status"]);
    assert!(status.ok, "{}", status.stderr);
    assert_eq!(
        status.stdout,
        format!(
            "callbox: running, v{}, pid {pid}\n  speech: failed: port {port} is held by another service; stop it first\ndictation: off\n",
            env!("CARGO_PKG_VERSION")
        )
    );

    let json = daemon.cli(&["status", "--json"]);
    assert!(json.ok, "{}", json.stderr);
    let json: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
    assert_eq!(json["daemon"]["speech"]["state"], "failed", "{json}");
    assert_eq!(json["daemon"]["dictation"]["state"], "off", "{json}");
    assert_eq!(json["daemon"]["pid"], pid, "{json}");
    assert!(
        json["speech"].is_null(),
        "another service's, not speech's: {json}"
    );
    for old in ["say", "listen"] {
        assert!(json["daemon"].get(old).is_none(), "{old}: {json}");
        assert!(json.get(old).is_none(), "{old}: {json}");
    }

    let key = daemon.cli(&["key", "press"]);
    assert!(!key.ok);
    assert_eq!(
        key.stderr,
        "callbox: dictation is off; `callbox dictation on` turns it on\n"
    );
    let off = "dictation is off; `callbox dictation on` turns it on";
    assert_eq!(daemon.send("hear"), format!("error: {off}"));
    let heard = daemon.cli(&["transcribe"]);
    assert!(!heard.ok);
    assert_eq!(
        (heard.stdout.as_str(), heard.stderr),
        ("", format!("callbox: {off}\n"))
    );
    assert_eq!(daemon.send("on both"), "error: unknown command \"on both\"");

    let paths = paths(home.path());
    assert_eq!(cached(&paths), ["callbox.sock"]);
    let logs = names(&paths.logs);
    assert_eq!(logs.len(), 1, "{logs:?}");
    assert!(logs[0].starts_with("callbox.log."), "{logs:?}");
    let log = std::fs::read_to_string(paths.logs.join(&logs[0])).unwrap();
    assert!(
        log.contains(&format!("callbox running, pid {pid}")),
        "{log}"
    );
    assert_eq!(log.matches("speech failed: ").count(), 1, "{log}");
    assert!(!paths.data.exists(), "no parts.toml, and no data");
    assert!(!paths.config.exists(), "no config");
}

/// `callbox now` says what callbox is doing: with speech failed and
/// dictation off, nothing, at change 0. `--after` the change it is at
/// waits for the next, and a client killed meanwhile leaves callbox
/// answering; after any other, it answers at once.
#[test]
fn now_says_what_callbox_is_doing_and_waits_for_it_to_change() {
    let home = tempfile::tempdir().unwrap();
    let port = held_port();
    let daemon = Daemon::start(home.path(), port, &[]);
    let words = daemon.cli(&["now"]);
    assert!(words.ok, "{}", words.stderr);
    assert_eq!(words.stdout, "idle\n");
    let json = daemon.cli(&["now", "--json"]);
    assert!(json.ok, "{}", json.stderr);
    assert_eq!(
        json.stdout,
        "{\"n\":0,\"dictating\":false,\"speaking\":false,\"speaker\":null,\"muted\":false,\"live\":false}\n"
    );
    let ahead = daemon.cli(&["now", "--json", "--after", "5"]);
    assert_eq!(ahead.stdout, json.stdout, "answered at once");

    let mut waiting = callbox(home.path(), port)
        .args(["now", "--json", "--after", "0"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    sleep(Duration::from_millis(500));
    assert!(waiting.try_wait().unwrap().is_none(), "nothing has changed");
    waiting.kill().unwrap();
    waiting.wait().unwrap();
    assert_eq!(daemon.cli(&["now"]).stdout, "idle\n");
}

/// say is on whenever callbox runs: the daemon says how to silence it, or
/// stop callbox, and saves nothing.
#[test]
fn on_say_and_off_say_are_refused() {
    let home = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(home.path(), held_port(), &[]);
    let refused = "error: say is on whenever callbox runs; `callbox mute` silences it, `callbox stop` stops callbox";
    assert_eq!(daemon.send("on say"), refused);
    assert_eq!(daemon.send("off say"), refused);
    assert!(!paths(home.path()).data.join("parts.toml").exists());
}

#[test]
fn a_second_daemon_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let port = held_port();
    let _first = Daemon::start(home.path(), port, &[]);
    let second = Daemon::spawn(home.path(), port, &[]).ended_within(Duration::from_secs(5));
    assert!(!second.ok);
    assert!(
        second.stderr.contains("callbox is already running"),
        "{}",
        second.stderr
    );
}

/// What an older callbox cached, which nothing reads now, is gone once
/// callbox answers, and each is logged; the models it reads stay.
#[test]
fn the_daemon_removes_retired_models_as_it_starts() {
    let home = tempfile::tempdir().unwrap();
    let paths = paths(home.path());
    let charles =
        "pocket-tts-coreml-lineofflight/v2.1/english_2026-10/constants_bin/charles.safetensors";
    for path in [
        "kokoro-v1.0-fp32.onnx",
        "pocket-tts-kokoro-voices-lineofflight/english_2026-10/bf_emma.safetensors",
        charles,
    ] {
        let at = paths.cache.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, b"model").unwrap();
    }

    let _daemon = Daemon::start(home.path(), held_port(), &[]);

    assert_eq!(
        cached(&paths),
        ["callbox.sock", "pocket-tts-coreml-lineofflight"]
    );
    assert!(paths.cache.join(charles).is_file());
    let logs = names(&paths.logs);
    let log = std::fs::read_to_string(paths.logs.join(&logs[0])).unwrap();
    for gone in [
        "kokoro-v1.0-fp32.onnx",
        "pocket-tts-kokoro-voices-lineofflight",
    ] {
        let line = format!("removed retired cached model {gone} (0.0 MB)");
        assert!(log.contains(&line), "{line}: {log}");
    }
}

/// `callbox dictation off` switches listen alone, and `callbox stop` ends callbox
/// cleanly. Never run `callbox start` here: with no daemon answering it
/// would register a job with the real launchd under this home, and `callbox
/// listen on` fetches listen's model.
#[test]
fn stop_ends_callbox_and_listen_off_switches_listen() {
    let home = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(home.path(), held_port(), &[]);

    let listen = daemon.cli(&["dictation", "off"]);
    assert!(listen.ok, "{}", listen.stderr);
    assert_eq!(listen.stdout, "dictation is not running\n");
    assert!(daemon.answers(), "callbox runs on");

    let stop = daemon.cli(&["stop"]);
    assert!(stop.ok, "{}", stop.stderr);
    assert_eq!(stop.stdout, "callbox stopped\n");
    let run = daemon.ended_within(Duration::from_secs(15));
    assert!(run.ok, "{}", run.stderr);
}

#[test]
fn a_forced_run_leaves_the_saved_parts_alone_and_ends_when_its_part_fails() {
    let home = tempfile::tempdir().unwrap();
    let port = held_port();
    let paths = paths(home.path());
    let parts = paths.data.join("parts.toml");
    std::fs::create_dir_all(&paths.data).unwrap();
    std::fs::write(&parts, "listen = true\n").unwrap();

    let run = Daemon::spawn(home.path(), port, &["speech"]).ended_within(Duration::from_secs(10));
    assert!(!run.ok);
    assert_eq!(
        run.stderr,
        format!("callbox: port {port} is held by another service; stop it first\n")
    );
    assert_eq!(std::fs::read_to_string(&parts).unwrap(), "listen = true\n");
    let cache = cached(&paths);
    assert!(
        cache.is_empty() || cache == ["callbox.sock"],
        "listen was turned on: {cache:?}"
    );
}

/// `at` as a link to the file `to`.
fn link(to: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(to, at).unwrap();
}

/// say's models in `home`'s cache, as links to the real cache's files say
/// starts with, English's pack and its default voice, each a link of its
/// own under directories of `home`, read and checked against their pins,
/// never written. Where lineofflight's packs are not fetched, a Mac's come
/// from `target/pocket-packs/coreml`, where they were converted.
fn link_say_s_models(home: &Path) {
    let files =
        say::models::required(say::language::Language::English, say::voices::DEFAULT).unwrap();
    let files: Vec<&str> = files.iter().map(|f| f.file.as_ref()).collect();
    link_files(
        &files,
        &Paths::here().cache,
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pocket-packs/coreml"),
        &paths(home).cache,
    );
}

/// Each of `files` in `cache` as a link to it in `real`, or in `converted`
/// for lineofflight's packs where `real` lacks them; its directories made
/// in `cache`, so whatever is written there stays there.
fn link_files(files: &[&str], real: &Path, converted: &Path, cache: &Path) {
    let pack = say::models::POCKET_LINEOFFLIGHT_DIR;
    let fetched = real.join(pack).exists();
    for &file in files {
        let from = match file.strip_prefix(format!("{pack}/").as_str()) {
            Some(rest) if !fetched => converted.join(rest),
            _ => real.join(file),
        };
        let at = cache.join(file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        link(&from, &at);
    }
}

/// Each of say's files is a link of its own, under directories of the
/// test's home, so a file say writes there, as a download it resumes,
/// never reaches the real cache.
#[test]
fn say_s_models_are_linked_file_by_file() {
    let root = tempfile::tempdir().unwrap();
    let (real, converted) = (root.path().join("real"), root.path().join("converted"));
    let put = |path: &Path, text: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let pack = say::models::POCKET_LINEOFFLIGHT_DIR;
    let model = format!("{pack}/v2.1/english_2026-10/mimi_decoder.mlmodelc/model.mil");
    let voice = "voices/english_2026-10/charles.safetensors";
    put(&real.join(&model), "fetched");
    put(&real.join("other").join(voice), "voice");
    let voice = format!("other/{voice}");
    let cache = root.path().join("home");
    link_files(&[&model, &voice], &real, &converted, &cache);
    assert_eq!(
        std::fs::read_to_string(cache.join(&model)).unwrap(),
        "fetched"
    );
    assert_eq!(
        std::fs::read_to_string(cache.join(&voice)).unwrap(),
        "voice"
    );
    for dir in [pack, "other"] {
        let meta = std::fs::symlink_metadata(cache.join(dir)).unwrap();
        assert!(meta.is_dir(), "{dir} is a link: {meta:?}");
    }
    for file in [&model, &voice] {
        let meta = std::fs::symlink_metadata(cache.join(file)).unwrap();
        assert!(meta.file_type().is_symlink(), "{file}");
    }

    std::fs::remove_dir_all(real.join(pack)).unwrap();
    put(
        &converted.join("v2.1/english_2026-10/mimi_decoder.mlmodelc/model.mil"),
        "converted",
    );
    let cache = root.path().join("another");
    link_files(&[&model], &real, &converted, &cache);
    assert_eq!(
        std::fs::read_to_string(cache.join(&model)).unwrap(),
        "converted"
    );
    assert!(
        std::fs::symlink_metadata(cache.join(pack))
            .unwrap()
            .is_dir()
    );
}

/// `POST /shutdown` to say on `port`, as `psst stop` sent it.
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
fn callbox_runs_with_say_on_and_stops_on_request() {
    use rmcp::ServiceExt;
    use rmcp::model::{ClientCapabilities, Implementation, InitializeRequestParams};
    use rmcp::transport::StreamableHttpClientTransport;
    use say::mcp::{self, Probe};

    let home = tempfile::tempdir().unwrap();
    let port = free_port();
    let paths = paths(home.path());
    link_say_s_models(home.path());

    let daemon = Daemon::start(home.path(), port, &[]);
    let status = daemon.wait_for_say();
    assert!(
        status.starts_with(&format!(
            "callbox: running, v{}, pid ",
            env!("CARGO_PKG_VERSION")
        )),
        "{status}"
    );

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
    assert!(!paths.data.join("parts.toml").exists(), "nothing to save");

    let stop = daemon.cli(&["stop"]);
    assert!(stop.ok, "{}", stop.stderr);
    assert_eq!(stop.stdout, "callbox stopped\n");
    let run = daemon.ended_within(Duration::from_secs(15));
    assert!(run.ok, "{}", run.stderr);
    assert_eq!(runtime.block_on(mcp::probe(port)), Probe::Free);
}

/// A `/shutdown` to say, as `psst stop` sent it, stops callbox as `callbox
/// stop` does: cleanly, so launchd leaves it stopped.
#[test]
#[ignore = "needs the models"]
fn the_daemon_ends_once_say_is_shut_down() {
    let home = tempfile::tempdir().unwrap();
    let port = free_port();
    link_say_s_models(home.path());
    let daemon = Daemon::start(home.path(), port, &[]);
    daemon.wait_for_say();
    shut_down(port);
    let run = daemon.ended_within(Duration::from_secs(15));
    assert!(run.ok, "{}", run.stderr);
    assert!(!paths(home.path()).data.join("parts.toml").exists());
}

/// Quiet hours set while callbox runs mute agents within a second or so,
/// with no restart; `callbox unmute` lets them speak, and stays so through
/// callbox restarting; and turned off, they mute no more.
#[test]
#[ignore = "needs the models"]
fn quiet_hours_set_while_callbox_runs_mute_until_their_end_or_an_unmute() {
    let home = tempfile::tempdir().unwrap();
    let port = free_port();
    link_say_s_models(home.path());
    let hours = say::mute::hours_around(std::time::SystemTime::now());
    let quiet = format!("\n  Quiet hours until {}\n", hours.end);
    let status_has = |daemon: &Daemon, line: &str| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let status = daemon.cli(&["status"]).stdout;
            if status.contains(line) {
                return;
            }
            assert!(Instant::now() < deadline, "no {line:?} in {status}");
            sleep(Duration::from_millis(250));
        }
    };

    let daemon = Daemon::start(home.path(), port, &[]);
    let status = daemon.wait_for_say();
    assert!(status.contains("\n  Not muted\n"), "{status}");
    let set = daemon.cli(&["config", "set", "speech.quiet_hours", &hours.to_string()]);
    assert!(set.ok, "{}", set.stderr);
    status_has(&daemon, &quiet);
    let json = daemon.cli(&["status", "--json"]).stdout;
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["speech"]["muted"], true, "{json}");
    assert_eq!(json["speech"]["quiet_hours"], true, "{json}");

    let mute = daemon.cli(&["mute"]);
    assert!(mute.ok, "{}", mute.stderr);
    status_has(&daemon, "\n  Muted\n");
    let unmute = daemon.cli(&["unmute"]);
    assert!(unmute.ok, "{}", unmute.stderr);
    status_has(&daemon, "\n  Not muted\n");
    let stop = daemon.cli(&["stop"]);
    assert!(stop.ok, "{}", stop.stderr);
    assert!(daemon.ended_within(Duration::from_secs(15)).ok);

    let daemon = Daemon::start(home.path(), port, &[]);
    let status = daemon.wait_for_say();
    assert!(
        status.contains("\n  Not muted\n"),
        "still unmuted: {status}"
    );
    let mute = daemon.cli(&["mute", "1s"]);
    assert!(mute.ok, "{}", mute.stderr);
    status_has(&daemon, &quiet);
    let set = daemon.cli(&["config", "set", "speech.quiet_hours", "off"]);
    assert!(set.ok, "{}", set.stderr);
    status_has(&daemon, "\n  Not muted\n");
    let stop = daemon.cli(&["stop"]);
    assert!(stop.ok, "{}", stop.stderr);
}

/// The user's mute outlasts callbox: the next run is muted until the same
/// time, and `callbox unmute` clears what was kept.
#[test]
#[ignore = "needs the models"]
fn a_mute_until_a_time_outlasts_callbox_restarting() {
    let home = tempfile::tempdir().unwrap();
    let port = free_port();
    let kept = paths(home.path()).data.join("mute.json");
    link_say_s_models(home.path());

    let daemon = Daemon::start(home.path(), port, &[]);
    daemon.wait_for_say();
    let mute = daemon.cli(&["mute", "7:00"]);
    assert!(mute.ok, "{}", mute.stderr);
    let status = daemon.cli(&["status"]).stdout;
    assert!(status.contains("\n  Muted until 07:00\n"), "{status}");
    assert!(kept.exists());
    let stop = daemon.cli(&["stop"]);
    assert!(stop.ok, "{}", stop.stderr);
    assert!(daemon.ended_within(Duration::from_secs(15)).ok);

    let daemon = Daemon::start(home.path(), port, &[]);
    let status = daemon.wait_for_say();
    assert!(status.contains("\n  Muted until 07:00\n"), "{status}");
    let unmute = daemon.cli(&["unmute"]);
    assert!(unmute.ok, "{}", unmute.stderr);
    assert!(!kept.exists(), "unmuting clears it");
    let status = daemon.cli(&["status"]).stdout;
    assert!(status.contains("\n  Not muted\n"), "{status}");
    let stop = daemon.cli(&["stop"]);
    assert!(stop.ok, "{}", stop.stderr);
}
