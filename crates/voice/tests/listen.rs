//! listen end to end: a recording heard as if spoken, dictations started
//! and stopped over the socket as a key would, and what it types written
//! to a file, or what `voice transcribe` prints; and the recording `voice
//! clone` takes of the same file. Needs the models: `cargo
//! test --release -p voice --test listen -- --ignored`. Each daemon's
//! home is a temporary directory whose cache links to the real cache's
//! Parakeet folders, read-only; its `VOICE_PORT` names a port nothing
//! answers on.

use common::Os;
use common::paths::Paths;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// listen's models, as the real cache names them; whichever are there
/// are linked into a daemon's home.
const MODELS: [&str; 4] = [
    "parakeet-unified-en-0.6b-coreml",
    "parakeet-unified-en-0.6b-onnx",
    "parakeet-tdt-0.6b-v3-coreml",
    "parakeet-tdt-0.6b-v3-onnx",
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
    /// `voice run dictation` hearing `fixture`.
    fn start(fixture: &str) -> Daemon {
        let port = free_port();
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::resolve(Os::HERE, |name| {
            (name == "HOME").then(|| home.path().as_os_str().to_owned())
        });
        std::fs::create_dir_all(&paths.config).unwrap();
        // Nothing typed into a file is fixed, so the offline encoder is
        // neither loaded nor, missing, fetched into the real cache.
        std::fs::write(
            paths.config.join("config.toml"),
            "[dictation]
sounds = false
fix = false
",
        )
        .unwrap();
        std::fs::create_dir_all(&paths.cache).unwrap();
        let real = Paths::here().cache;
        for model in MODELS.iter().filter(|model| real.join(model).is_dir()) {
            link(&real.join(model), &paths.cache.join(model));
        }
        let child = voice(home.path(), port)
            .args(["run", "dictation", "--no-keys", "--input"])
            .arg(fixtures().join(format!("{fixture}.wav")))
            .arg("--output")
            .arg(home.path().join("typed.txt"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Daemon { child, home, port };
        let deadline = Instant::now() + Duration::from_secs(120);
        while !daemon.cli(&["status"]).contains("\ndictation: on\n") {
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

    /// `voice transcribe`, with nothing on its stdin and its stdout a pipe.
    fn transcribe(&self) -> Client {
        let child = voice(self.home.path(), self.port)
            .arg("transcribe")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        Client(Some(child))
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

/// `voice transcribe`, killed when dropped, even when a test fails.
struct Client(Option<Child>);

impl Client {
    /// How it ended, which it must within `limit`, and what it printed.
    fn ended_within(mut self, limit: Duration) -> std::process::Output {
        let deadline = Instant::now() + limit;
        let child = self.0.as_mut().unwrap();
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "still listening after {limit:?}");
            sleep(Duration::from_millis(100));
        }
        self.0.take().unwrap().wait_with_output().unwrap()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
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
    held_key_types_as_you_speak(&Daemon::start("refactor"));
}

/// The key held over `refactor`: its words come while it is held, and
/// the rest when it is let go.
fn held_key_types_as_you_speak(d: &Daemon) {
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

#[test]
#[ignore = "needs the models"]
fn voice_transcribe_prints_a_fixture_s_words_and_types_nothing() {
    let d = Daemon::start("short");
    let heard = d.transcribe().ended_within(Duration::from_secs(40));
    let printed = String::from_utf8_lossy(&heard.stdout).to_lowercase();
    assert!(
        heard.status.success(),
        "{}",
        String::from_utf8_lossy(&heard.stderr)
    );
    assert!(printed.contains("tests again"), "{printed:?}");
    assert!(printed.ends_with('\n'), "{printed:?}");
    assert_eq!(d.typed(), "", "typed into the output file");
}

#[test]
#[ignore = "needs the models"]
fn a_client_that_goes_away_ends_its_dictation_and_the_key_still_works() {
    let d = Daemon::start("refactor");
    let client = d.transcribe();
    sleep(Duration::from_secs(1));
    let status = d.cli(&["status"]);
    assert!(status.contains("now         recording"), "{status}");
    drop(client);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !d.cli(&["status"]).contains("now         idle") {
        assert!(
            Instant::now() < deadline,
            "the dictation outlived its client"
        );
        sleep(Duration::from_millis(100));
    }
    assert_eq!(d.typed(), "", "the client's words were typed");
    held_key_types_as_you_speak(&d);
}

/// `voice clone`'s recording, of the file the daemon hears in place of
/// the microphone: 10 s of it at 24 kHz, the file and then silence, its
/// `ok` before them and the close after.
#[test]
#[ignore = "needs the models"]
fn a_recording_for_a_clone_is_10_s_of_the_file_at_24_khz() {
    let d = Daemon::start("short");
    let socket = Paths::resolve(Os::HERE, |name| {
        (name == "HOME").then(|| d.home.path().as_os_str().to_owned())
    })
    .socket;
    let samples = voice::clone::record(&socket, &mut Vec::new()).unwrap();
    assert_eq!(samples.len(), 240_000);
    let file = listen::engine::read_wav(&fixtures().join("short.wav")).unwrap();
    let heard = file.len() * 3 / 2;
    let energy = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>();
    assert!(energy(&samples[..heard]) > 1.0, "the file");
    assert_eq!(energy(&samples[heard + 10..]), 0.0, "then silence");
}

#[test]
fn wer_counts_words_not_case_or_punctuation() {
    assert_eq!(wer("Run the tests again.", "run the tests again"), 0.0);
    assert_eq!(wer("one two three four", "one two four"), 0.25);
}
