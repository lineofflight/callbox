//! listen end to end: a recording heard as if spoken, dictations started
//! and stopped over the socket as a key would, and what it types written
//! to a file. Needs the models: `cargo test --release -p voice --test
//! listen -- --ignored`. Each daemon's home is a temporary directory whose
//! cache links to the real cache's Parakeet folders, read-only; its
//! `VOICE_PORT` names a port nothing answers on, unless a test is say.

use common::Os;
use common::paths::Paths;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// listen's models, as the real cache names them; whichever are there
/// are linked into a daemon's home.
const MODELS: [&str; 2] = [
    "parakeet-unified-en-0.6b-coreml",
    "parakeet-unified-en-0.6b-onnx",
];

/// A port nothing listens on: bound and released at once.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

struct Daemon {
    child: Child,
    home: tempfile::TempDir,
    port: u16,
}

impl Daemon {
    fn start(fixture: &str) -> Daemon {
        Daemon::start_at(fixture, free_port())
    }

    /// `voice run listen` hearing `fixture`, with `port` as say's.
    fn start_at(fixture: &str, port: u16) -> Daemon {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::resolve(Os::HERE, |name| {
            (name == "HOME").then(|| home.path().as_os_str().to_owned())
        });
        std::fs::create_dir_all(&paths.config).unwrap();
        std::fs::write(
            paths.config.join("config.toml"),
            "[listen]\nsounds = false\n",
        )
        .unwrap();
        std::fs::create_dir_all(&paths.cache).unwrap();
        let real = Paths::here().cache;
        for model in MODELS.iter().filter(|model| real.join(model).is_dir()) {
            link(&real.join(model), &paths.cache.join(model));
        }
        let child = voice(home.path(), port)
            .args(["run", "listen", "--no-keys", "--input"])
            .arg(fixtures().join(format!("{fixture}.wav")))
            .arg("--output")
            .arg(home.path().join("typed.txt"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Daemon { child, home, port };
        let deadline = Instant::now() + Duration::from_secs(120);
        while !daemon.cli(&["status"]).contains("listen: running") {
            assert!(Instant::now() < deadline, "the daemon never answered");
            sleep(Duration::from_millis(250));
        }
        daemon
    }

    fn cli(&self, args: &[&str]) -> String {
        let out = voice(self.home.path(), self.port)
            .args(args)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn typed(&self) -> String {
        std::fs::read_to_string(self.home.path().join("typed.txt")).unwrap_or_default()
    }

    /// What it typed once a dictation has ended, which ends in a space.
    fn typed_when_done(&self) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let typed = self.typed();
            if typed.ends_with(' ') || Instant::now() > deadline {
                return typed;
            }
            sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `at` as a link to the real cache's `model` directory.
fn link(model: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(model, at).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(model, at).unwrap();
}

/// `voice`, with every file under `home` and say on `port`.
fn voice(home: &Path, port: u16) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_voice"));
    command
        .env("HOME", home)
        .env("VOICE_PORT", port.to_string());
    // What would move voice's files out from under home.
    for xdg in [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_RUNTIME_DIR",
    ] {
        command.env_remove(xdg);
    }
    #[cfg(windows)]
    command
        .env("USERPROFILE", home)
        .env("LOCALAPPDATA", home.join("AppData").join("Local"));
    command
}

/// listen's recordings, beside its own tests.
fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../listen/tests/fixtures")
}

fn reference(fixture: &str) -> String {
    std::fs::read_to_string(fixtures().join(format!("{fixture}.txt"))).unwrap()
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_alphanumeric() || *c == '\'')
                .collect::<String>()
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// Word error rate of `heard` against `truth`.
fn wer(truth: &str, heard: &str) -> f32 {
    let (t, h) = (words(truth), words(heard));
    let mut row: Vec<usize> = (0..=h.len()).collect();
    for i in 1..=t.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=h.len() {
            let here = row[j];
            row[j] = (prev + usize::from(t[i - 1] != h[j - 1]))
                .min(row[j] + 1)
                .min(row[j - 1] + 1);
            prev = here;
        }
    }
    row[h.len()] as f32 / t.len().max(1) as f32
}

#[test]
#[ignore = "needs the models"]
fn a_held_key_types_as_you_speak() {
    let d = Daemon::start("refactor");
    assert_eq!(d.cli(&["key", "press"]).trim(), "");
    sleep(Duration::from_secs(3));
    let early = d.typed();
    assert!(
        words(&early).len() >= 3,
        "words come while the key is held: {early:?}"
    );
    sleep(Duration::from_millis(2500));
    d.cli(&["key", "release"]);
    let typed = d.typed_when_done();
    assert!(
        typed.starts_with(early.trim_end()),
        "{early:?} then {typed:?}"
    );
    let error = wer(&reference("refactor"), &typed);
    assert!(error <= 0.1, "word error {error:.2}: {typed:?}");
    assert!(typed.ends_with(' '), "{typed:?}");
}

#[test]
#[ignore = "needs the models"]
fn a_tapped_key_types_as_you_speak() {
    let d = Daemon::start("long");
    d.cli(&["key", "toggle"]);
    sleep(Duration::from_secs(6));
    let early = d.typed();
    assert!(
        words(&early).len() >= 5,
        "words come while still speaking: {early:?}"
    );
    sleep(Duration::from_secs(7));
    d.cli(&["key", "toggle"]);
    let typed = d.typed_when_done();
    assert!(
        typed.starts_with(early.trim_end()),
        "{early:?} then {typed:?}"
    );
    let error = wer(&reference("long"), &typed);
    assert!(error <= 0.1, "word error {error:.2}: {typed:?}");
}

#[test]
#[ignore = "needs the models"]
fn a_cancelled_dictation_types_no_more() {
    let d = Daemon::start("refactor");
    d.cli(&["key", "press"]);
    sleep(Duration::from_secs(3));
    d.cli(&["key", "cancel"]);
    d.cli(&["key", "release"]);
    sleep(Duration::from_secs(2));
    let typed = d.typed();
    assert!(
        words(&typed).len() < words(&reference("refactor")).len(),
        "{typed:?}"
    );
}

#[test]
#[ignore = "needs the models"]
fn the_vocabulary_is_read_at_each_dictation() {
    let d = Daemon::start("short");
    std::fs::write(
        d.home.path().join(".config/voice/vocabulary.txt"),
        "Tests: tests\nSuite: again\n",
    )
    .unwrap();
    d.cli(&["key", "press"]);
    sleep(Duration::from_millis(2500));
    d.cli(&["key", "release"]);
    let typed = d.typed_when_done();
    assert!(typed.contains("Tests Suite"), "{typed:?}");
}

/// A listener standing in for say on a port, handing over the first line
/// of every request it gets: `voice status`'s `/health` probes among the
/// hushes.
fn say() -> (u16, mpsc::Receiver<String>) {
    let say = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = say.local_addr().unwrap().port();
    let (requests, received) = mpsc::channel();
    std::thread::spawn(move || {
        for mut stream in say.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let mut head = [0u8; 512];
            let n = stream.read(&mut head).unwrap_or(0);
            let request = String::from_utf8_lossy(&head[..n]);
            let line = request.lines().next().unwrap_or_default().to_string();
            if requests.send(line).is_err() {
                return;
            }
        }
    });
    (port, received)
}

#[test]
#[ignore = "needs the models"]
fn a_dictation_hushes_say_on_the_port_voice_port_names() {
    let (port, requests) = say();
    let d = Daemon::start_at("refactor", port);
    d.cli(&["key", "press"]);
    // Until typing begins, or a second has passed.
    let deadline = Instant::now() + Duration::from_secs(1);
    while d.typed().is_empty() && Instant::now() < deadline {
        sleep(Duration::from_millis(50));
    }
    d.cli(&["key", "release"]);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let request = requests.recv_timeout(left).expect("say was never hushed");
        if request.starts_with("POST /hush") {
            break;
        }
    }
}

#[test]
fn wer_counts_words_not_case_or_punctuation() {
    assert_eq!(wer("Run the tests again.", "run the tests again"), 0.0);
    assert_eq!(wer("one two three four", "one two four"), 0.25);
}
