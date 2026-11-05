//! Parakeet Unified, the recogniser for English, on the test recordings:
//! through Core ML on a Mac and ONNX Runtime elsewhere, in the Linux VM.
//! They need the model (`voice models listen --fetch` with `language =
//! "english"`, the default), so they are ignored: `cargo test --release -p
//! listen --test unified -- --ignored`.

mod wer;

use common::paths;
use listen::config::Language;
use listen::engine::{self, Recognizer, SAMPLE_RATE};
use listen::vocabulary::Vocabulary;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;
use wer::wer;

const FIXTURES: [&str; 6] = ["short", "refactor", "pause", "question", "review", "long"];
/// Names said by a macOS voice (`say -o`), which Parakeet writes as
/// "GOSTI" and "voice inc" until the vocabulary names them.
#[cfg(target_os = "macos")]
const NAMED: [(&str, &str); 2] = [("ghostty", "Ghostty"), ("voiceink", "VoiceInk")];
/// A list like one a user keeps, none of it said in `FIXTURES`.
const LIST: &str = "Herdr: herder, hurder\nGhostty\nKokoro\nVoiceInk: voice ink\nHyprland\nOmarchy\nFluidAudio\nTailscale\nKyutai\nMoshi, Mimi\nAntigravity\nNeovim\nratatui\nTokio\nSerde\nLima\nlaunchd\nParakeet\nSuperwhisper\nZellij\nNushell\nWaybar\nCodex\n";
/// 80 ms, as the microphone delivers it.
const PIECE: usize = SAMPLE_RATE as usize * 80 / 1000;

/// One recogniser for every test, as each holds the encoder in memory.
fn engine() -> MutexGuard<'static, Box<dyn Recognizer>> {
    static ENGINE: OnceLock<Mutex<Box<dyn Recognizer>>> = OnceLock::new();
    ENGINE
        .get_or_init(|| Mutex::new(engine::load(Language::English, &paths::cache_dir()).unwrap()))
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

#[test]
#[ignore = "needs the Unified model"]
#[cfg(target_os = "macos")]
fn the_encoder_runs_on_the_neural_engine() {
    use listen::engine::unified::coreml::CoreMl;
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
    assert!(placement.neural_engine_share() > 0.95);
    assert!(placement.neural_engine_cost_share() > 0.95);
}

#[test]
#[ignore = "needs the Unified model"]
// Only Core ML rescores; ONNX hears the names as the text filter has them.
#[cfg(target_os = "macos")]
fn a_name_in_the_vocabulary_is_heard_where_its_letters_were_not() {
    let mut engine = engine();
    for (name, term) in NAMED {
        engine.bias(&Vocabulary::default());
        let plain = hear(engine.as_mut(), name, PIECE);
        assert!(
            !plain.contains(term),
            "{name}: {plain:?} with no vocabulary"
        );
        engine.bias(&Vocabulary::parse(LIST));
        let heard = hear(engine.as_mut(), name, PIECE);
        assert!(
            heard.contains(term),
            "{name}: {heard:?} for {:?}",
            said(name)
        );
        // The rest of the sentence as it was.
        assert!(
            wer(&said(name), &heard) <= wer(&said(name), &plain),
            "{heard:?}"
        );
    }
    engine.bias(&Vocabulary::default());
}

#[test]
#[ignore = "needs the Unified model"]
fn the_vocabulary_leaves_ordinary_speech_as_it_was() {
    let mut engine = engine();
    for name in FIXTURES {
        engine.bias(&Vocabulary::default());
        let plain = hear(engine.as_mut(), name, PIECE);
        engine.bias(&Vocabulary::parse(LIST));
        assert_eq!(hear(engine.as_mut(), name, PIECE), plain, "{name}");
    }
    engine.bias(&Vocabulary::default());
}
