//! Parakeet Unified, the recogniser for English off the Mac, on the test
//! recordings, through ONNX Runtime: in the Linux VM, as a Mac hears
//! through Parakeet Ultra and builds none of it. They need the model
//! (`scripts/fetch-models.sh`, or `callbox models dictation --fetch` with
//! `language = "english"`), so they are ignored: `cargo test --release -p
//! listen --test unified -- --ignored`.
#![cfg(not(target_os = "macos"))]

mod wer;

use common::paths;
use listen::engine::{self, Recognizer, SAMPLE_RATE};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;
use wer::wer;

const FIXTURES: [&str; 6] = ["short", "refactor", "pause", "question", "review", "long"];
/// 80 ms, as the microphone delivers it.
const PIECE: usize = SAMPLE_RATE as usize * 80 / 1000;

/// One recogniser for every test, as each holds the encoder in memory.
fn engine() -> MutexGuard<'static, Box<dyn Recognizer>> {
    static ENGINE: OnceLock<Mutex<Box<dyn Recognizer>>> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            let started = Instant::now();
            let engine = engine::unified::load(&paths::cache_dir()).unwrap();
            println!("loaded in {:.2} s", started.elapsed().as_secs_f32());
            Mutex::new(engine)
        })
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

fn hear(engine: &mut dyn Recognizer, name: &str, piece: usize) -> String {
    engine::transcribe(engine, &audio(name), piece).unwrap()
}

#[test]
#[ignore = "needs the Unified model"]
fn every_recording_is_heard_within_ten_percent() {
    let mut engine = engine();
    println!("{}", engine.name());
    for name in FIXTURES {
        let started = Instant::now();
        let heard = hear(engine.as_mut(), name, PIECE);
        let took = started.elapsed().as_secs_f32();
        let seconds = audio(name).len() as f32 / SAMPLE_RATE as f32;
        let rate = wer(&said(name), &heard);
        println!(
            "{name}: {:.1}%, {:.0}x real time, {heard:?}",
            100.0 * rate,
            seconds / took
        );
        assert!(rate <= 0.10, "{name}: {heard:?} for {:?}", said(name));
    }
}

#[test]
#[ignore = "needs the Unified model"]
fn the_size_of_the_pieces_does_not_change_the_text() {
    let mut engine = engine();
    for name in FIXTURES {
        let small = hear(engine.as_mut(), name, PIECE);
        let large = hear(engine.as_mut(), name, SAMPLE_RATE as usize);
        let odd = hear(engine.as_mut(), name, 1_000);
        assert_eq!(small, large, "{name}");
        assert_eq!(small, odd, "{name}");
    }
}

#[test]
#[ignore = "needs the Unified model"]
fn a_minute_is_heard_as_it_streams() {
    // The recordings twice over, half a second apart: 69 s.
    let gap = vec![0.0; SAMPLE_RATE as usize / 2];
    let (mut samples, mut texts) = (Vec::new(), Vec::new());
    for name in FIXTURES.iter().chain(&FIXTURES) {
        samples.extend(audio(name));
        samples.extend(&gap);
        texts.push(said(name).trim().to_string());
    }
    let mut engine = engine();
    let heard = engine::transcribe(engine.as_mut(), &samples, PIECE).unwrap();
    let rate = wer(&texts.join(" "), &heard);
    println!(
        "{:.0} s: {:.1}% {heard:?}",
        samples.len() as f32 / SAMPLE_RATE as f32,
        100.0 * rate
    );
    assert!(rate <= 0.10, "{heard:?}");
}

#[test]
#[ignore = "needs the Unified model"]
fn reset_forgets_the_last_dictation() {
    let mut engine = engine();
    let first = hear(engine.as_mut(), "long", PIECE);
    let other = hear(engine.as_mut(), "refactor", PIECE);
    assert_eq!(hear(engine.as_mut(), "long", PIECE), first);

    // Halfway through, as when a dictation is cancelled.
    let long = audio("long");
    for piece in long[..long.len() / 2].chunks(PIECE) {
        engine.push(piece).unwrap();
    }
    engine.reset();
    assert_eq!(hear(engine.as_mut(), "refactor", PIECE), other);
}

#[test]
#[ignore = "needs the Unified model"]
fn finishing_twice_is_harmless() {
    let mut engine = engine();
    engine.reset();
    let mut text = String::new();
    for piece in audio("refactor").chunks(PIECE) {
        text.push_str(&engine.push(piece).unwrap());
    }
    text.push_str(&engine.finish().unwrap());
    assert_eq!(engine.finish().unwrap(), "");
    assert_eq!(hear(engine.as_mut(), "refactor", PIECE), text);
    // And with nothing heard at all.
    assert_eq!(engine.finish().unwrap(), "");
}
