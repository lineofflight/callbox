//! The Core ML recogniser on the test recordings. They need the models
//! (`voice models listen --fetch`), so they are ignored: `cargo test
//! --release -p listen --test coreml -- --ignored`.
#![cfg(target_os = "macos")]

mod wer;

use common::paths;
use listen::engine::coreml::CoreMl;
use listen::engine::{self, Recognizer, SAMPLE_RATE};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use wer::wer;

const FIXTURES: [&str; 6] = ["short", "refactor", "pause", "question", "review", "long"];
/// 80 ms, as the microphone delivers it.
const PIECE: usize = SAMPLE_RATE as usize * 80 / 1000;

/// One recogniser for every test, as each holds the encoder in memory.
fn engine() -> MutexGuard<'static, CoreMl> {
    static ENGINE: OnceLock<Mutex<CoreMl>> = OnceLock::new();
    ENGINE
        .get_or_init(|| Mutex::new(CoreMl::load(&paths::cache_dir(), 640).unwrap()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/{name}"))
}

fn audio(name: &str) -> Vec<f32> {
    engine::read_wav(&fixture(&format!("{name}.wav"))).unwrap()
}

fn hear(engine: &mut CoreMl, name: &str, piece: usize) -> String {
    engine::transcribe(engine, &audio(name), piece).unwrap()
}

#[test]
#[ignore = "needs the Core ML models"]
fn every_recording_is_heard_within_ten_percent() {
    let mut engine = engine();
    for name in FIXTURES {
        let said = std::fs::read_to_string(fixture(&format!("{name}.txt"))).unwrap();
        let heard = hear(&mut engine, name, PIECE);
        let rate = wer(&said, &heard);
        println!("{name}: {:.1}% {heard:?}", 100.0 * rate);
        assert!(rate <= 0.10, "{name}: {heard:?} for {said:?}");
    }
}

#[test]
#[ignore = "needs the Core ML models"]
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
#[ignore = "needs the Core ML models"]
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
#[ignore = "needs the Core ML models"]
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
#[ignore = "needs the Core ML models"]
fn the_encoder_runs_on_the_neural_engine() {
    for latency in [640, 320] {
        let placement = CoreMl::placement(&paths::cache_dir(), latency).unwrap();
        println!(
            "{latency} ms: {} of {} operations on the Neural Engine ({:.1}%, {:.1}% of the estimated cost), {} on the GPU, {} on the CPU",
            placement.neural_engine,
            placement.operations(),
            100.0 * placement.neural_engine_share(),
            100.0 * placement.neural_engine_cost_share(),
            placement.gpu,
            placement.cpu,
        );
        assert!(placement.neural_engine_share() > 0.95);
        assert!(placement.neural_engine_cost_share() > 0.95);
    }
}

#[test]
#[ignore = "needs the Core ML models"]
fn the_shorter_latency_hears_as_well() {
    let mut engine = CoreMl::load(&paths::cache_dir(), 320).unwrap();
    for name in FIXTURES {
        let said = std::fs::read_to_string(fixture(&format!("{name}.txt"))).unwrap();
        let heard = hear(&mut engine, name, PIECE);
        let rate = wer(&said, &heard);
        println!("{name}: {:.1}% {heard:?}", 100.0 * rate);
        assert!(rate <= 0.10, "{name}: {heard:?} for {said:?}");
    }
}
