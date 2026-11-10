//! Presses through the whole session, Parakeet Unified hearing them, and
//! on a Mac hearing them again whole as each ends. The microphone opens
//! 0.5 s after the key, as the Studio Display's does, so a press held 0.75
//! s records its last 0.25 s and the tail: on the room alone Unified often
//! hears "Okay." or "Yeah.", whatever else sounds in it. Such a press types
//! nothing, and a word said quietly is still typed. Needs the model, so
//! ignored: `cargo test --release -p listen --test phantom -- --ignored`.

use anyhow::{Context, Result};
use common::paths;
use listen::audio::cue::Cue;
use listen::audio::{Capturer, Recorded};
use listen::config::{Config, Language};
use listen::engine::{self, Recognizer, SAMPLE_RATE};
use listen::keys::KeyEvent;
use listen::output::Output;
use listen::session::{Event, Files, Session, Status};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long the microphone takes to open.
const OPEN: Duration = Duration::from_millis(500);

fn samples(ms: usize) -> usize {
    SAMPLE_RATE as usize * ms / 1000
}

/// One recogniser for every press, as it holds the encoders in memory.
#[derive(Clone)]
struct Shared(Arc<Mutex<Box<dyn Recognizer>>>);

fn shared() -> Shared {
    static ENGINE: OnceLock<Shared> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            let reread = cfg!(target_os = "macos");
            let engine = engine::load(Language::English, &paths::cache_dir(), reread).unwrap();
            Shared(Arc::new(Mutex::new(engine)))
        })
        .clone()
}

impl Shared {
    fn with<T>(&self, f: impl FnOnce(&mut dyn Recognizer) -> T) -> T {
        f(self.0.lock().unwrap_or_else(|e| e.into_inner()).as_mut())
    }
}

impl Recognizer for Shared {
    fn name(&self) -> &'static str {
        "shared"
    }
    fn reset(&mut self) {
        self.with(|e| e.reset())
    }
    fn push(&mut self, samples: &[f32]) -> Result<String> {
        self.with(|e| e.push(samples))
    }
    fn finish(&mut self) -> Result<String> {
        self.with(|e| e.finish())
    }
    fn reread(&mut self) -> Result<Option<String>> {
        self.with(|e| e.reread())
    }
}

/// Records `audio` at its pace once open, `OPEN` after it is asked to.
struct Played(Vec<f32>);

impl Capturer for Played {
    fn start(&self) -> Result<Box<dyn Recorded>> {
        std::thread::sleep(OPEN);
        Ok(Box::new(Playing {
            audio: self.0.clone(),
            started: Instant::now(),
            given: 0,
        }))
    }
}

struct Playing {
    audio: Vec<f32>,
    started: Instant,
    given: usize,
}

impl Playing {
    fn due(&mut self) -> Vec<f32> {
        let upto = (self.started.elapsed().as_secs_f64() * f64::from(SAMPLE_RATE)) as usize;
        let upto = upto.min(self.audio.len()).max(self.given);
        let due = self.audio[self.given..upto].to_vec();
        self.given = upto;
        due
    }
}

impl Recorded for Playing {
    fn take_new(&mut self) -> Result<Vec<f32>> {
        Ok(self.due())
    }
    fn stop(mut self: Box<Self>) -> Result<Vec<f32>> {
        Ok(self.due())
    }
    fn cancel(self: Box<Self>) {}
}

/// A text field: what is typed into it, and the cursor, by characters
/// back from the end.
#[derive(Clone, Default)]
struct Field(Arc<Mutex<(Vec<char>, usize)>>);

impl Field {
    fn text(&self) -> String {
        self.0.lock().unwrap().0.iter().collect()
    }
}

impl Output for Field {
    fn front(&self) -> Option<i64> {
        None
    }
    fn secure(&self) -> bool {
        false
    }
    fn type_text(&mut self, text: &str) -> Result<()> {
        let (field, back) = &mut *self.0.lock().unwrap();
        let at = field.len() - *back;
        field.splice(at..at, text.chars());
        Ok(())
    }
    fn ignores_held_keys(&self) -> bool {
        true
    }
    fn erases(&self) -> bool {
        true
    }
    fn erase(&mut self, chars: usize) -> Result<()> {
        let (field, back) = &mut *self.0.lock().unwrap();
        let at = field.len() - *back;
        let from = at.checked_sub(chars).context("nothing to erase")?;
        field.drain(from..at);
        Ok(())
    }
    fn left(&mut self, chars: usize) -> Result<()> {
        let (field, back) = &mut *self.0.lock().unwrap();
        anyhow::ensure!(*back + chars <= field.len(), "past the start");
        *back += chars;
        Ok(())
    }
    fn right(&mut self, chars: usize) -> Result<()> {
        let (_, back) = &mut *self.0.lock().unwrap();
        *back = back.checked_sub(chars).context("past the end")?;
        Ok(())
    }
}

/// The key held `held` over `audio`, which the microphone records once
/// open: what is typed once the dictation has ended, fixed or not.
fn press(audio: Vec<f32>, held: Duration) -> String {
    let field = Field::default();
    let status = Arc::new(Mutex::new(Status::default()));
    let config = Config {
        sounds: false,
        history: false,
        ..Config::default()
    };
    let session = Session::new(
        config,
        Files {
            vocabulary: PathBuf::from("/nonexistent/vocabulary.txt"),
            history: PathBuf::from("/nonexistent/history.txt"),
        },
        Box::new(shared()),
        Box::new(Played(audio)),
        Box::new(field.clone()),
        Arc::new(AtomicBool::new(false)),
        status.clone(),
    )
    .watching(Arc::new(AtomicU64::new(0)));
    let (tx, rx) = channel();
    let thread = std::thread::spawn(move || session.run(rx));
    let down = Instant::now();
    tx.send(Event::Key(KeyEvent::Down, down)).unwrap();
    std::thread::sleep((down + held).saturating_duration_since(Instant::now()));
    tx.send(Event::Key(KeyEvent::Up, down + held)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while status.lock().unwrap().dictations == 0 {
        assert!(Instant::now() < deadline, "the dictation never ended");
        std::thread::sleep(Duration::from_millis(10));
    }
    // Taken once the dictation has ended, typed and fixed.
    tx.send(Event::Off).unwrap();
    thread.join().unwrap();
    field.text()
}

/// Room noise, `n` samples at `db` dBFS: white noise through a one-pole
/// low-pass, as a microphone's floor leans to the low end.
fn room(n: usize, db: f32, seed: &mut u32) -> Vec<f32> {
    let mut last = 0.0f32;
    let raw: Vec<f32> = (0..n)
        .map(|_| {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let white = (*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
            last = 0.9 * last + 0.1 * white;
            last
        })
        .collect();
    let rms = (raw.iter().map(|s| s * s).sum::<f32>() / n.max(1) as f32).sqrt();
    let gain = 10f32.powf(db / 20.0) / rms.max(1e-12);
    raw.iter().map(|s| s * gain).collect()
}

/// A key's click: two sharp bursts of noise 40 ms apart, dying away in
/// 3 ms, peaking at `peak`.
fn click(peak: f32, seed: &mut u32) -> Vec<f32> {
    let mut out = vec![0.0; samples(60)];
    for (at, gain) in [(0, 1.0), (samples(40), 0.5)] {
        for i in 0..samples(15) {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let white = (*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
            let decay = (-(i as f32) / samples(3) as f32).exp();
            out[at + i] += peak * gain * decay * white;
        }
    }
    out
}

/// `sound` added into `audio` at sample `at`, times `gain`.
fn mix(audio: &mut [f32], sound: &[f32], at: usize, gain: f32) {
    for (s, x) in audio[at..].iter_mut().zip(sound) {
        *s += gain * x;
    }
}

/// Held 0.7 to 0.9 s, the microphone open for the last 0.2 to 0.4 s of
/// it: nothing is typed of the room, the start sound's end, a key's click
/// or the stop sound. Unified hears a word in about half of such presses
/// on the room alone, by their length.
#[test]
#[ignore = "needs the Unified model"]
fn an_empty_press_types_nothing() {
    let n = samples(3000);
    let mut seed = 1;
    let mut sounds = Vec::new();
    for db in [-65.0, -55.0] {
        sounds.push((format!("the room at {db} dBFS"), room(n, db, &mut seed)));
    }
    let floor = room(n, -65.0, &mut seed);
    let release = samples(300);
    for gain in [1.0, 0.1] {
        let mut audio = floor.clone();
        mix(&mut audio, &Cue::Stop.heard(), release + samples(100), gain);
        sounds.push((format!("the stop sound at {gain}x"), audio));
    }
    let mut audio = floor.clone();
    mix(&mut audio, &Cue::Start.heard()[samples(150)..], 0, 0.3);
    sounds.push(("the start sound's end".to_string(), audio));
    let mut audio = floor.clone();
    mix(&mut audio, &click(0.1, &mut seed), release, 1.0);
    mix(&mut audio, &Cue::Stop.heard(), release + samples(100), 0.3);
    sounds.push(("a click and the stop sound".to_string(), audio));
    let mut typed = Vec::new();
    for (name, audio) in &sounds {
        for ms in [700, 800, 900] {
            let text = press(audio.clone(), Duration::from_millis(ms));
            if !text.is_empty() {
                typed.push(format!("{name}, held {ms} ms: {text:?}"));
            }
        }
    }
    assert!(typed.is_empty(), "typed:\n{}", typed.join("\n"));
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/{name}"))
}

/// The words of `text`, without case or punctuation.
fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
        })
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect()
}

/// `audio` its loudest 20 ms at `db` dBFS.
fn at_level(audio: &[f32], db: f32) -> Vec<f32> {
    let loudest = audio
        .chunks(samples(20))
        .map(|f| (f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32).sqrt())
        .fold(0.0, f32::max);
    let gain = 10f32.powf(db / 20.0) / loudest;
    audio.iter().map(|s| s * gain).collect()
}

/// One word said quietly, its loudest at -40 dBFS, 0.1 s after the
/// microphone opens over a room at -65, the key up 0.2 s after it: typed.
#[test]
#[ignore = "needs the Unified model"]
fn a_word_said_quietly_is_typed() {
    let mut seed = 2;
    let mut wrong = Vec::new();
    for name in ["yes", "no", "okay"] {
        let word = engine::read_wav(&fixture(&format!("{name}.wav"))).unwrap();
        let said = std::fs::read_to_string(fixture(&format!("{name}.txt"))).unwrap();
        let mut audio = room(samples(3000), -65.0, &mut seed);
        mix(&mut audio, &at_level(&word, -40.0), samples(100), 1.0);
        let spoken = Duration::from_secs_f64(word.len() as f64 / f64::from(SAMPLE_RATE));
        let held = OPEN + Duration::from_millis(100) + spoken + Duration::from_millis(200);
        let typed = press(audio, held);
        if words(&typed) != words(&said) {
            wrong.push(format!("{name}: {typed:?}"));
        }
    }
    assert!(wrong.is_empty(), "typed:\n{}", wrong.join("\n"));
}
