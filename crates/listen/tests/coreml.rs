//! Parakeet TDT v3 through Core ML on the test recordings. They need the
//! model (`callbox models dictation --fetch`), so they are ignored: `cargo test
//! --release -p listen --test coreml -- --ignored`.
#![cfg(target_os = "macos")]

mod wer;

use common::paths;
use listen::engine::coreml::{self, CoreMl};
use listen::engine::tdt::Tdt;
use listen::engine::window::Layout;
use listen::engine::{self, Recognizer, SAMPLE_RATE};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use wer::{spell, wer};

const FIXTURES: [&str; 6] = ["short", "refactor", "pause", "question", "review", "long"];
/// 80 ms, as the microphone delivers it.
const PIECE: usize = SAMPLE_RATE as usize * 80 / 1000;
/// The window listen hears through.
const LAYOUT: Layout = Layout::v3(engine::CHUNK, engine::HOLDBACK);

/// One recogniser for every test, as each holds the encoder in memory.
fn engine() -> MutexGuard<'static, Tdt<CoreMl>> {
    static ENGINE: OnceLock<Mutex<Tdt<CoreMl>>> = OnceLock::new();
    ENGINE
        .get_or_init(|| Mutex::new(coreml::load(&paths::cache_dir(), LAYOUT).unwrap()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/{name}"))
}

fn audio(name: &str) -> Vec<f32> {
    engine::read_wav(&fixture(&format!("{name}.wav"))).unwrap()
}

fn said(name: &str) -> String {
    std::fs::read_to_string(fixture(&format!("{name}.txt"))).unwrap()
}

fn hear(engine: &mut Tdt<CoreMl>, name: &str, piece: usize) -> String {
    engine::transcribe(engine, &audio(name), piece).unwrap()
}

#[test]
fn the_error_rate_counts_words_not_punctuation_or_digits() {
    assert_eq!(spell(400), "four hundred");
    assert_eq!(spell(1_042), "one thousand forty two");
    assert_eq!(wer("Run the tests again.", "run the tests, again"), 0.0);
    assert_eq!(wer("a four hundred error", "A 400 error."), 0.0);
    assert_eq!(wer("one two three four", "one three four five"), 0.5);
}

#[test]
#[ignore = "needs the Core ML model"]
fn every_recording_is_heard_within_ten_percent() {
    let mut engine = engine();
    for name in FIXTURES {
        let heard = hear(&mut engine, name, PIECE);
        let rate = wer(&said(name), &heard);
        println!("{name}: {:.1}% {heard:?}", 100.0 * rate);
        assert!(rate <= 0.10, "{name}: {heard:?} for {:?}", said(name));
    }
}

#[test]
#[ignore = "needs the Core ML model"]
fn the_size_of_the_pieces_does_not_change_the_text() {
    let mut engine = engine();
    for name in FIXTURES {
        let small = hear(&mut engine, name, PIECE);
        let large = hear(&mut engine, name, SAMPLE_RATE as usize);
        let odd = hear(&mut engine, name, 1_000);
        assert_eq!(small, large, "{name}");
        assert_eq!(small, odd, "{name}");
    }
}

#[test]
#[ignore = "needs the Core ML model"]
fn a_short_dictation_is_heard_whole() {
    let mut engine = engine();
    for _ in 0..2 {
        let heard = hear(&mut engine, "short", PIECE);
        let rate = wer(&said("short"), &heard);
        println!("short: {:.1}% {heard:?}", 100.0 * rate);
        assert!(rate <= 0.10, "{heard:?}");
    }
}

#[test]
#[ignore = "needs the Core ML model"]
fn a_minute_is_heard_through_the_sliding_window() {
    // The recordings twice over, half a second apart: 69 s.
    let gap = vec![0.0; SAMPLE_RATE as usize / 2];
    let (mut samples, mut texts) = (Vec::new(), Vec::new());
    for name in FIXTURES.iter().chain(&FIXTURES) {
        samples.extend(audio(name));
        samples.extend(&gap);
        texts.push(said(name).trim().to_string());
    }
    let mut engine = engine();
    engine.reset();
    let mut heard = String::new();
    for piece in samples.chunks(PIECE) {
        heard.push_str(&engine.push(piece).unwrap());
        assert!(engine.kept() <= LAYOUT.window_samples() + 16_000);
    }
    heard.push_str(&engine.finish().unwrap());
    let rate = wer(&texts.join(" "), &heard);
    println!(
        "{:.0} s: {:.1}% {heard:?}",
        samples.len() as f32 / SAMPLE_RATE as f32,
        100.0 * rate
    );
    assert!(rate <= 0.10, "{heard:?}");
}

#[test]
#[ignore = "needs the Core ML model"]
fn reset_forgets_the_last_dictation() {
    let mut engine = engine();
    let first = hear(&mut engine, "long", PIECE);
    let other = hear(&mut engine, "refactor", PIECE);
    assert_eq!(hear(&mut engine, "long", PIECE), first);

    // Halfway through, as when a dictation is cancelled.
    let long = audio("long");
    for piece in long[..long.len() / 2].chunks(PIECE) {
        engine.push(piece).unwrap();
    }
    engine.reset();
    assert_eq!(hear(&mut engine, "refactor", PIECE), other);
}

#[test]
#[ignore = "needs the Core ML model"]
fn finishing_twice_is_harmless() {
    let mut engine = engine();
    engine.reset();
    let mut text = String::new();
    for piece in audio("refactor").chunks(PIECE) {
        text.push_str(&engine.push(piece).unwrap());
    }
    text.push_str(&engine.finish().unwrap());
    assert_eq!(engine.finish().unwrap(), "");
    assert_eq!(hear(&mut engine, "refactor", PIECE), text);
    // And with nothing heard at all.
    assert_eq!(engine.finish().unwrap(), "");
}

#[test]
#[ignore = "needs the Core ML model"]
fn the_encoder_runs_on_the_neural_engine() {
    let placement = CoreMl::placement(&paths::cache_dir()).unwrap();
    println!(
        "{} of {} operations on the Neural Engine ({:.1}%, {:.1}% of the estimated cost), {} on the GPU, {} on the CPU",
        placement.neural_engine,
        placement.operations(),
        100.0 * placement.neural_engine_share(),
        100.0 * placement.neural_engine_cost_share(),
        placement.gpu,
        placement.cpu,
    );
    assert!(placement.neural_engine_share() > 0.9);
    assert!(placement.neural_engine_cost_share() > 0.9);
}
