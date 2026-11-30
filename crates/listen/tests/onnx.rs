//! Parakeet TDT v3 through ONNX Runtime on the test recordings, as listen
//! hears off the Mac, where alone it builds ONNX Runtime. They need the
//! ONNX model in the cache (`callbox models dictation --fetch`), so they are
//! ignored: `cargo test --release -p listen --test onnx -- --ignored`.

#![cfg(not(target_os = "macos"))]

mod wer;

use common::paths;
use listen::engine::onnx::{self, Onnx};
use listen::engine::tdt::Tdt;
use listen::engine::window::{Layout, Windower};
use listen::engine::{self, SAMPLE_RATE};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;
use wer::wer;

const FIXTURES: [&str; 6] = ["short", "refactor", "pause", "question", "review", "long"];
/// 80 ms, as the microphone delivers it.
const PIECE: usize = SAMPLE_RATE as usize * 80 / 1000;
const LAYOUT: Layout = Layout::v3(engine::CHUNK, engine::HOLDBACK);

/// One recogniser for every test, as each holds the encoder in memory.
fn engine() -> MutexGuard<'static, Tdt<Onnx>> {
    static ENGINE: OnceLock<Mutex<Tdt<Onnx>>> = OnceLock::new();
    ENGINE
        .get_or_init(|| Mutex::new(onnx::load(&paths::cache_dir(), LAYOUT).unwrap()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/{name}"))
}

/// The steps a recording of `samples` takes, heard `PIECE` at a time.
fn steps(samples: usize) -> usize {
    let mut windower = Windower::new(LAYOUT);
    let mut steps = 0;
    for heard in (PIECE..samples).step_by(PIECE).chain([samples]) {
        steps += std::iter::from_fn(|| windower.next(heard, false)).count();
    }
    steps + std::iter::from_fn(|| windower.next(samples, true)).count()
}

#[test]
#[ignore = "needs the ONNX model"]
fn the_onnx_backend_hears_the_fixtures() {
    let mut engine = engine();
    for name in FIXTURES {
        let audio = engine::read_wav(&fixture(&format!("{name}.wav"))).unwrap();
        let said = std::fs::read_to_string(fixture(&format!("{name}.txt"))).unwrap();
        let started = Instant::now();
        let heard = engine::transcribe(&mut *engine, &audio, PIECE).unwrap();
        let step = started.elapsed() / steps(audio.len()) as u32;
        let rate = wer(&said, &heard);
        println!(
            "{name}: {:.1}%, {:.0} ms a step, {heard:?}",
            100.0 * rate,
            step.as_secs_f64() * 1000.0
        );
        assert!(rate <= 0.10, "{name}: {heard:?} for {said:?}");
    }
}

/// The mel front end pads each end by 256 samples, reflected, so it
/// refuses less audio than that.
#[test]
#[ignore = "needs the ONNX model"]
fn a_dictation_too_short_for_the_front_end_is_heard_as_nothing() {
    let mut engine = engine();
    for samples in [1, 100] {
        let heard = engine::transcribe(&mut *engine, &vec![0.0; samples], PIECE).unwrap();
        assert_eq!(heard, "", "{samples} samples");
    }
}
