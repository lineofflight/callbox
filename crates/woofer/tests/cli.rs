use common::Os;
use common::paths::Paths;
use rmcp::ServiceExt;
use rmcp::model::{ClientCapabilities, Implementation, InitializeRequestParams};
use rmcp::transport::StreamableHttpClientTransport;
use say::mcp::Probe;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// The variables that would move woofer's files out from under its home.
const XDG: [&str; 4] = [
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
];

/// Where `woofer clone` finds a Hugging Face token, but under home.
const HF: [&str; 3] = ["HF_TOKEN", "HF_TOKEN_PATH", "HF_HOME"];

/// A port nothing listens on: bound and released at once.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// `woofer`, with `home` as its home directory, so every file it reads or
/// writes is under there and never the user's own, and `port` as say's.
fn woofer(home: &Path, port: u16) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_woofer"));
    command
        .env("HOME", home)
        .env("WOOFER_PORT", port.to_string());
    // What would move woofer's files out from under home, or hand it the
    // user's Hugging Face token.
    for xdg in XDG.iter().chain(&HF) {
        command.env_remove(xdg);
    }
    #[cfg(windows)]
    command
        .env("USERPROFILE", home)
        .env("LOCALAPPDATA", home.join("AppData").join("Local"));
    command
}

/// `woofer` run with `args` under `home`: what it printed to stdout and
/// stderr, and its exit status.
fn run(home: &Path, args: &[&str]) -> (String, String, Option<i32>) {
    let output = woofer(home, free_port()).args(args).output().unwrap();
    (
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
        output.status.code(),
    )
}

/// woofer's paths with `home` as the home directory.
fn paths(home: &Path) -> Paths {
    Paths::resolve(Os::HERE, |name| {
        (name == "HOME").then(|| home.as_os_str().to_owned())
    })
}

#[test]
fn prompt_prints_the_mcp_instructions() {
    // An empty home: the default settings, never the user's own.
    let home = tempfile::tempdir().unwrap();
    let output = woofer(home.path(), free_port())
        .arg("prompt")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{}\n", say::mcp::instructions(None))
    );
    let personas = woofer(home.path(), free_port())
        .args(["prompt", "--personas"])
        .output()
        .unwrap();
    assert!(
        !personas.status.success(),
        "one persona, so no list of them"
    );

    let config = paths(home.path()).config;
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("config.toml"),
        "[speech]\ncharacter = \"Calm.\"\n",
    )
    .unwrap();
    assert_eq!(
        run(home.path(), &["prompt"]).0,
        format!("{}\n", say::mcp::instructions(Some("Calm.")))
    );
}

/// Piped, so stdout (or, without a command, stderr) is not a terminal:
/// "woofer" and the tagline print plain, with no ANSI, above the usual clap
/// help, whether asked for with `--help` or by running `woofer` bare.
#[test]
fn help_shows_woofer_and_the_tagline_plain_above_the_usage() {
    let home = tempfile::tempdir().unwrap();
    for (args, on_stdout) in [(["--help"].as_slice(), true), ([].as_slice(), false)] {
        let output = woofer(home.path(), free_port())
            .args(args)
            .output()
            .unwrap();
        let bytes = if on_stdout {
            output.stdout
        } else {
            output.stderr
        };
        let text = String::from_utf8(bytes).unwrap();
        assert!(
            text.starts_with("woofer\nVoice in, voice out, for your agents.\n\nUsage: woofer"),
            "{args:?}: {text:?}"
        );
        assert!(!text.contains('\x1b'), "{args:?}: no ANSI when piped");
    }
}

#[test]
fn config_needs_a_terminal() {
    // An empty home: never the user's own config.
    let home = tempfile::tempdir().unwrap();
    let output = woofer(home.path(), free_port())
        .arg("config")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("woofer config needs a terminal"),
        "stdout is a pipe here"
    );
}

/// The daemon's fresh check of Accessibility: 0 granted, 1 not, as this
/// test's own process has it on a Mac, which it never prompts for; 0
/// elsewhere, with nothing to grant. Nothing is printed to stdout.
#[test]
fn trusted_exits_0_or_1_by_accessibility() {
    let home = tempfile::tempdir().unwrap();
    let output = woofer(home.path(), free_port())
        .arg(listen::grants::TRUSTED)
        .output()
        .unwrap();
    let code = output.status.code();
    if cfg!(target_os = "macos") {
        assert!(matches!(code, Some(0 | 1)), "{:?}", output.status);
    } else {
        assert_eq!(code, Some(0));
    }
    assert!(output.stdout.is_empty());
}

/// Refused before the daemon is asked, so nothing is spoken.
#[test]
fn say_refuses_an_unknown_voice() {
    // An empty home, so the user's own file can't add warnings.
    let home = tempfile::tempdir().unwrap();
    let output = woofer(home.path(), free_port())
        .args(["say", "--voice", "xx_nobody", "hello"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "woofer: --voice \"xx_nobody\" is not a voice (see `woofer config`)\n"
    );
}

/// A voice in the voices folder is one `--voice` takes: refused only
/// because no daemon runs to speak it.
#[test]
fn say_takes_a_voice_of_your_own() {
    let home = tempfile::tempdir().unwrap();
    let voices = paths(home.path()).voices;
    std::fs::create_dir_all(voices.join("me")).unwrap();
    let output = woofer(home.path(), free_port())
        .args(["say", "--voice", "me", "hello"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "woofer: not running; `woofer start` starts it\n"
    );
}

/// A name that is no id, no token, or a file that is not there, is
/// refused before anything is fetched or written: Kyutai's line, then
/// why.
#[test]
fn clone_refuses_a_bad_name_and_touches_nothing() {
    let home = tempfile::tempdir().unwrap();
    let clone_with = |token: Option<&str>, args: &[&str]| {
        let mut command = woofer(home.path(), free_port());
        if let Some(token) = token {
            command.env("HF_TOKEN", token);
        }
        command
            .current_dir(home.path())
            .arg("clone")
            .args(args)
            .output()
            .unwrap()
    };
    let clone = |args: &[&str]| clone_with(Some("hf_test"), args);
    let output = clone_with(None, &["me", "--from", "x.wav"]);
    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("woofer: {}\n", say::tts::pocket::hub::TERMS)
    );
    let output = clone(&["Emma", "--from", "x.wav"]);
    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{}\n", say::clone::CONSENT)
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "woofer: \"Emma\" is not a voice id: lower-case letters, digits and hyphens only\n"
    );
    let output = clone(&["me", "--from", "missing.wav"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("woofer: read missing.wav: "), "{stderr}");
    assert_eq!(
        std::fs::read_dir(home.path()).unwrap().count(),
        0,
        "no voices folder, nor anything else"
    );
}

/// dictation's settings line for `dictation.language`, which a system
/// whose language picks the model has, after `dictation.key`.
fn language_line() -> &'static str {
    if listen::config::Language::offered(Os::HERE) {
        "dictation.language = \"english\"\n"
    } else {
        ""
    }
}

/// The built-in vocabulary and learning a project's, which only a Mac
/// offers, as `config get` prints them untouched.
fn learning_line() -> &'static str {
    if cfg!(target_os = "macos") {
        "dictation.builtin_vocabulary = true\ndictation.learn_vocabulary = false\n"
    } else {
        ""
    }
}

/// The apps dictation types into, which only a Mac offers, as `config get`
/// prints them untouched.
fn apps_line() -> &'static str {
    if cfg!(target_os = "macos") {
        "dictation.apps = []\n"
    } else {
        ""
    }
}

#[test]
fn config_set_writes_a_setting_that_get_reads_back() {
    let home = tempfile::tempdir().unwrap();
    let file = paths(home.path()).config.join("config.toml");
    let quiet = (String::new(), String::new(), Some(0));
    assert_eq!(
        run(home.path(), &["config", "set", "speech.volume", "0.5"]),
        quiet
    );
    assert_eq!(
        run(home.path(), &["config", "get", "speech.volume"]),
        ("0.5\n".into(), String::new(), Some(0))
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "[speech]\nvolume = 0.5\n"
    );

    assert_eq!(
        run(
            home.path(),
            &["config", "set", "dictation.key", "right-option"]
        ),
        quiet
    );
    assert_eq!(
        run(home.path(), &["config", "get", "dictation.key"]).0,
        "right-option\n"
    );
    assert_eq!(
        run(
            home.path(),
            &["config", "set", "dictation.background.volume", "20"]
        ),
        quiet
    );
    assert_eq!(
        run(home.path(), &["config", "get"]).0,
        format!(
            "speech.voice = \"charles\"\nspeech.volume = 0.5\nspeech.quiet_hours = \"off\"\nspeech.character = \"{}\"\ndictation.key = \"right-option\"\n{}dictation.sounds = true\ndictation.background.volume = 20\ndictation.history = true\n{}{}",
            say::mcp::PERSONA,
            language_line(),
            learning_line(),
            apps_line(),
        )
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "[speech]\nvolume = 0.5\n\n[dictation]\nkey = \"right-option\"\nbackground.volume = 20\n"
    );
}

#[test]
fn config_set_refuses_what_a_setting_cannot_take_and_leaves_the_file() {
    let home = tempfile::tempdir().unwrap();
    let file = paths(home.path()).config.join("config.toml");
    run(home.path(), &["config", "set", "speech.volume", "0.5"]);
    assert_eq!(
        run(home.path(), &["config", "set", "speech.volume", "2"]),
        (
            String::new(),
            "woofer: speech.volume: 2.0 is outside 0.1 to 1.0\n".into(),
            Some(1)
        )
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "[speech]\nvolume = 0.5\n"
    );

    let (stdout, stderr, code) = run(home.path(), &["config", "get", "colour"]);
    assert_eq!((stdout.as_str(), code), ("", Some(1)));
    let language = if language_line().is_empty() {
        ""
    } else {
        "dictation.language, "
    };
    let learning = if learning_line().is_empty() {
        ""
    } else {
        ", dictation.builtin_vocabulary, dictation.learn_vocabulary"
    };
    let live = if apps_line().is_empty() {
        ""
    } else {
        ", dictation.apps"
    };
    assert_eq!(
        stderr,
        format!(
            "woofer: no setting \"colour\"; the settings are speech.voice, speech.volume, speech.quiet_hours, speech.character, dictation.key, {language}dictation.sounds, dictation.background.volume, dictation.history{learning}{live}\n"
        )
    );
}

/// What the menu bar app reads: every setting with its help and what it
/// can be, a voice of your own among the voices.
#[test]
fn config_get_json_shows_every_setting_and_what_it_can_be() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(paths(home.path()).voices.join("me")).unwrap();
    let (stdout, stderr, code) = run(home.path(), &["config", "get", "--json"]);
    assert_eq!(code, Some(0), "{stderr}");
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let sep = std::path::MAIN_SEPARATOR;
    assert_eq!(
        json["file"],
        format!("~{sep}.config{sep}woofer{sep}config.toml")
    );
    let keys = |part: &str| -> Vec<String> {
        let mut keys: Vec<_> = json[part].as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    assert_eq!(
        keys("speech"),
        ["character", "quiet_hours", "voice", "volume"]
    );
    let mut dictation = vec!["background", "history", "key", "sounds"];
    if !language_line().is_empty() {
        dictation.push("language");
    }
    if !learning_line().is_empty() {
        dictation.push("builtin_vocabulary");
        dictation.push("learn_vocabulary");
    }
    if !apps_line().is_empty() {
        dictation.push("apps");
    }
    dictation.sort();
    assert_eq!(keys("dictation"), dictation);

    let voices = json["speech"]["voice"]["choices"].as_array().unwrap();
    assert!(voices.len() >= 21, "{}", voices.len());
    assert_eq!(
        voices.last().unwrap(),
        &serde_json::json!({"id": "me", "name": "Me", "language": null, "gender": null})
    );
    assert_eq!(json["speech"]["voice"]["value"], "charles");
    assert_eq!(json["speech"]["volume"]["min"], 0.1);
    assert_eq!(json["speech"]["volume"]["max"], 1.0);
    assert_eq!(json["speech"]["volume"]["step"], 0.05);
    assert_eq!(json["speech"]["character"]["value"], say::mcp::PERSONA);
    assert_eq!(json["speech"]["character"]["max"], 500);

    let listen = &json["dictation"];
    assert_eq!(listen["key"]["choices"].as_array().unwrap().len(), 5);
    if language_line().is_empty() {
        assert!(listen.get("language").is_none(), "one model on a Mac");
    } else {
        assert_eq!(
            listen["language"]["choices"],
            serde_json::json!([
                {"id": "english", "label": "English"},
                {"id": "any", "label": "Any language"},
            ])
        );
    }
    let volume = &listen["background"]["volume"];
    assert_eq!(volume["value"], 50);
    assert_eq!(volume["min"], 0);
    assert_eq!(volume["max"], 100);
    assert_eq!(volume["step"], 5);
    assert!(volume.get("choices").is_none());
}

#[test]
fn history_json_is_an_empty_list_in_an_empty_home() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(
        run(home.path(), &["history", "--json"]),
        ("[]\n".into(), String::new(), Some(0))
    );
}

#[test]
fn a_reader_that_stops_early_ends_a_command_quietly() {
    let home = tempfile::tempdir().unwrap();
    for args in [
        &["status"][..],
        &["config", "get"],
        &["history", "--json"],
        &["prompt"],
    ] {
        // A pipe whose reader is gone before woofer prints, as `head`'s is
        // once it has its lines.
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = woofer(home.path(), free_port())
            .args(args)
            .stdout(writer)
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(
            (stderr.as_str(), output.status.code()),
            ("", Some(0)),
            "{args:?}"
        );
    }
}

/// A daemon still downloading its models, on a free port, as `woofer run
/// speech` serves one: over fakes, its speech waiting for an engine that
/// never comes.
async fn starting_daemon() -> (u16, say::mcp::Startup, CancellationToken) {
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
    let startup = say::mcp::Startup::default();
    let shutdown = CancellationToken::new();
    let router = say::mcp::router(
        speech,
        say::agents::AgentHosts::default(),
        projects,
        &config,
        startup.clone(),
        common::Feeds::default(),
        shutdown.clone(),
    );
    tokio::spawn(say::mcp::serve(listener, router, shutdown.clone()));
    (port, startup, shutdown)
}

/// Runs `woofer <args>` against the daemon on `port`, with an empty home:
/// its stdout, its stderr, and whether it succeeded.
async fn woofer_at(port: u16, args: &'static [&'static str]) -> (String, String, bool) {
    woofer_in(Vec::new(), port, args).await
}

/// As `woofer_at`, in a shell that exports a proxy for plain HTTP, with no
/// exception for this machine. Nothing listens at `proxy`.
async fn woofer_behind(
    proxy: u16,
    port: u16,
    args: &'static [&'static str],
) -> (String, String, bool) {
    let proxy = format!("http://127.0.0.1:{proxy}");
    let env = ["http_proxy", "HTTP_PROXY", "all_proxy", "ALL_PROXY"];
    woofer_in(env.map(|name| (name, proxy.clone())).to_vec(), port, args).await
}

/// As `woofer_at`, with `env` in its environment too.
async fn woofer_in(
    env: Vec<(&'static str, String)>,
    port: u16,
    args: &'static [&'static str],
) -> (String, String, bool) {
    tokio::task::spawn_blocking(move || {
        let home = tempfile::tempdir().unwrap();
        let output = woofer(home.path(), port)
            .args(args)
            .env_remove("NO_PROXY")
            .env_remove("no_proxy")
            .envs(env)
            .output()
            .unwrap();
        (
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
            output.status.success(),
        )
    })
    .await
    .unwrap()
}

/// With no daemon on the socket under its empty home, a say on the port
/// is outside woofer: named by its port and pid, and how far it has got.
#[tokio::test]
async fn status_says_speech_is_starting_and_how_far_the_download_has_got() {
    let (port, startup, shutdown) = starting_daemon().await;
    startup.downloading("Pocket TTS, English", 100 << 20, Some(310 << 20));
    let (stdout, stderr, ok) = woofer_at(port, &["status"]).await;
    assert!(ok, "{stderr}");
    assert_eq!(
        stdout,
        format!(
            "woofer: not running; `woofer start` starts it\n\
             speech answers on port {port} (pid {}) outside woofer: downloading Pocket TTS, English (100 of 310 MB)\n\
             dictation: off\n",
            std::process::id()
        )
    );
    shutdown.cancel();
}

/// `woofer stop` with a say on its port but no daemon on the socket under
/// its empty home: it asks say to shut down and waits for the port.
#[tokio::test]
async fn stop_stops_a_daemon_still_starting() {
    let (port, _startup, shutdown) = starting_daemon().await;
    let (stdout, stderr, ok) = woofer_at(port, &["stop"]).await;
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "woofer stopped\n");
    assert!(shutdown.is_cancelled());
}

/// `woofer run speech` beside a say already on its port, even one still
/// starting, cannot turn say on, and ends saying why.
#[tokio::test]
async fn run_say_beside_a_running_say_ends_with_why() {
    let (port, _startup, shutdown) = starting_daemon().await;
    let (_, stderr, ok) = woofer_at(port, &["run", "speech"]).await;
    assert!(!ok);
    assert!(
        stderr.starts_with("woofer: speech is already running (pid "),
        "{stderr}"
    );
    shutdown.cancel();
}

/// `woofer stop` with nothing on say's port and no daemon on the socket
/// under its empty home: nothing to stop, and no error.
#[tokio::test]
async fn stop_says_woofer_is_not_running_with_nothing_on_its_port() {
    let (stdout, stderr, ok) = woofer_at(free_port(), &["stop"]).await;
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "woofer is not running\n");
}

/// `woofer dictation off` with no daemon on the socket: listen is not
/// running, and is saved off, so the next start of woofer leaves it off.
#[test]
fn listen_off_without_woofer_saves_listen_off() {
    let home = tempfile::tempdir().unwrap();
    let data = paths(home.path()).data;
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("parts.toml"), "listen = true\n").unwrap();
    let output = woofer(home.path(), free_port())
        .args(["dictation", "off"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "dictation is not running\n"
    );
    assert_eq!(
        std::fs::read_to_string(data.join("parts.toml")).unwrap(),
        "listen = false\n"
    );
}

#[tokio::test]
async fn a_command_for_the_daemon_says_it_is_still_starting() {
    let (port, _startup, shutdown) = starting_daemon().await;
    let (_, stderr, ok) = woofer_at(port, &["mute"]).await;
    assert!(!ok);
    assert_eq!(stderr, "woofer: still starting: loading the models\n");
    shutdown.cancel();
}

/// `woofer run speech --serve-only` on a free port, killed when dropped.
struct ServeOnly {
    child: std::process::Child,
    port: u16,
}

impl Drop for ServeOnly {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts `woofer run speech --serve-only` with `home` as its home, logging
/// each `say` to `home/speak.jsonl`, and waits until it answers.
async fn serve_only(home: &Path) -> ServeOnly {
    serve_only_logging(home, Stdio::null()).await
}

/// As `serve_only`, logging to `log`.
async fn serve_only_logging(home: &Path, log: Stdio) -> ServeOnly {
    let port = free_port();
    let child = woofer(home, port)
        .args(["run", "speech", "--serve-only", "--speak-log"])
        .arg(home.join("speak.jsonl"))
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .unwrap();
    let daemon = ServeOnly { child, port };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Probe::Running(health) = say::mcp::probe(port).await {
            assert_eq!(health["state"], "idle", "never starting: {health}");
            return daemon;
        }
        assert!(Instant::now() < deadline, "say did not answer");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// What an eval talks to: the instructions and `say`'s usual reply, with
/// no models downloaded or loaded, no reply recorded and no log files
/// written, since nothing else appears under home.
#[tokio::test]
async fn serve_only_serves_the_instructions_and_speak_and_nothing_else() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config/woofer");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("config.toml"),
        "[speech]\nvoice = \"michael\"\n",
    )
    .unwrap();
    let daemon = serve_only(home.path()).await;

    let uri = format!("http://127.0.0.1:{}/mcp", daemon.port);
    let client = InitializeRequestParams::new(
        ClientCapabilities::default(),
        Implementation::new("eval", "1.0"),
    )
    .serve(StreamableHttpClientTransport::from_uri(uri))
    .await
    .unwrap();
    assert_eq!(
        client.peer_info().unwrap().instructions.as_deref(),
        Some(say::mcp::instructions(None).as_str())
    );
    let speak = serde_json::from_value(serde_json::json!({
        "name": "say",
        "arguments": { "text": "Hola, ya está.", "language": "es" },
    }))
    .unwrap();
    let result = client.call_tool(speak).await.unwrap();
    assert_eq!(result.content[0].as_text().unwrap().text, "Queued.");
    client.cancel().await.unwrap();

    let log = std::fs::read_to_string(home.path().join("speak.jsonl")).unwrap();
    let lines: Vec<serde_json::Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        lines,
        [serde_json::json!({ "agent": "eval", "text": "Hola, ya está.", "language": "es" })]
    );
    let mut left: Vec<_> = std::fs::read_dir(home.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, [".config", "speak.jsonl"], "nothing else under home");
}

/// `woofer mute` takes a span or a time of day and says which; say tells
/// when a mute until a time ends. A daemon serving only, as an eval's
/// does, keeps no mute under its home.
#[tokio::test]
async fn mute_takes_a_span_or_a_time_of_day() {
    let home = tempfile::tempdir().unwrap();
    let daemon = serve_only(home.path()).await;

    let (stdout, stderr, ok) = woofer_at(daemon.port, &["mute", "7:00"]).await;
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "Agents are muted until 07:00.\n");
    let Probe::Running(health) = say::mcp::probe(daemon.port).await else {
        panic!("say is not running");
    };
    assert_eq!(health["muted"], true);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let until = health["unmute_at"].as_u64().unwrap();
    // Within a day, and an hour more should the clocks change.
    assert!(
        until > now && until <= now + 25 * 3600,
        "{until} from {now}"
    );
    assert!(!home.path().join(".local").exists(), "nothing kept");

    let (stdout, stderr, ok) = woofer_at(daemon.port, &["mute", "30m"]).await;
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "Agents are muted for 30 minutes.\n");
    let (stdout, stderr, ok) = woofer_at(daemon.port, &["mute"]).await;
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "Agents are muted until `woofer unmute`.\n");
    let (_, stderr, ok) = woofer_at(daemon.port, &["mute", "soon"]).await;
    assert!(!ok);
    assert!(stderr.contains("try 30m, 1h30m or 7:00"), "{stderr}");
}

/// The last mutes asked for are remembered under the user's home, and
/// `woofer status --json` lists them for the menu bar: newest first, each
/// once, as `woofer mute` takes it and as the menu says it. One that
/// failed is not.
#[tokio::test]
async fn the_last_mutes_are_remembered_for_the_menu_bar() {
    let daemon_home = tempfile::tempdir().unwrap();
    let daemon = serve_only(daemon_home.path()).await;
    let home = tempfile::tempdir().unwrap();
    let mute = |args: &'static [&'static str]| {
        let (port, home) = (daemon.port, home.path().to_path_buf());
        tokio::task::spawn_blocking(move || woofer(&home, port).args(args).output().unwrap())
    };
    for args in [
        &["mute", "90m"][..],
        &["mute", "7am"],
        &["mute", "1h30m"],
        &["mute"],
    ] {
        let output = mute(args).await.unwrap();
        assert!(output.status.success(), "{args:?}");
    }
    let output = mute(&["mute", "soon"]).await.unwrap();
    assert!(!output.status.success());

    let output = mute(&["status", "--json"]).await.unwrap();
    let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        status["recent_mutes"],
        serde_json::json!([
            {"when": "1h30m", "title": "1 hour 30 minutes"},
            {"when": "07:00", "title": "Until 7:00"},
        ])
    );
}

/// A file may name a setting where say no longer reads it, such as its
/// voice at the top of the file: say says so, starts, and uses the rest
/// of the file.
#[tokio::test]
async fn say_starts_with_a_setting_it_no_longer_has_in_its_file() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config/woofer");
    std::fs::create_dir_all(&config).unwrap();
    let text = "voice = \"eve\"\n[speech]\nsounds = false\nvoice = \"michael\"\n";
    std::fs::write(config.join("config.toml"), text).unwrap();
    let log = home.path().join("log");
    let daemon = serve_only_logging(home.path(), std::fs::File::create(&log).unwrap().into()).await;

    let Probe::Running(health) = say::mcp::probe(daemon.port).await else {
        panic!("say is not running");
    };
    assert_eq!(health["voice"], "michael", "the rest of the file counts");
    let log = std::fs::read_to_string(log).unwrap();
    for warning in [
        "speech.sounds: unknown key, ignored",
        "voice: unknown key, ignored",
    ] {
        assert!(log.contains(warning), "{warning}: {log}");
    }
}

/// A proxy the shell exports is for other machines. A command still
/// reaches the daemon on this one: to ask after it, to tell it something,
/// and to stop it.
#[tokio::test]
async fn commands_reach_the_daemon_past_a_proxy_in_the_environment() {
    let home = tempfile::tempdir().unwrap();
    let daemon = serve_only(home.path()).await;
    let proxy = free_port();

    let (stdout, stderr, ok) = woofer_behind(proxy, daemon.port, &["status"]).await;
    assert!(ok, "{stderr}");
    assert!(stdout.contains("\nspeech answers on port "), "{stdout:?}");
    let (stdout, stderr, ok) = woofer_behind(proxy, daemon.port, &["mute"]).await;
    assert!(ok, "{stderr}");
    assert!(stdout.starts_with("Agents are muted"), "{stdout:?}");
    let (stdout, stderr, ok) = woofer_behind(proxy, daemon.port, &["stop"]).await;
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "woofer stopped\n");
}

/// `woofer grant` has the daemon ask, never itself: with none on the
/// socket under its empty home, nothing is asked, and it fails.
#[test]
fn grant_asks_nothing_without_a_daemon() {
    let home = tempfile::tempdir().unwrap();
    for grant in ["microphone", "accessibility"] {
        let (stdout, stderr, code) = run(home.path(), &["grant", grant]);
        assert_eq!(stdout, "", "{grant}");
        assert!(
            stderr.starts_with("woofer: woofer is not running; `woofer start` starts it"),
            "{grant}: {stderr}"
        );
        assert_eq!(code, Some(1), "{grant}");
    }
}

/// `woofer now` with no daemon on the socket under its empty home says
/// woofer is not running, as the other commands do, and fails.
#[test]
fn now_says_woofer_is_not_running() {
    let home = tempfile::tempdir().unwrap();
    for args in [&["now"][..], &["now", "--json", "--after", "3"]] {
        let (stdout, stderr, code) = run(home.path(), args);
        assert_eq!(stdout, "", "{args:?}");
        assert!(
            stderr.starts_with("woofer: woofer is not running; `woofer start` starts it"),
            "{args:?}: {stderr}"
        );
        assert_eq!(code, Some(1), "{args:?}");
    }
}
