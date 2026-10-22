//! The Core ML recogniser on the test recordings. They need the models
//! (`voice models listen --fetch`), so they are ignored: `cargo test
//! --release -p listen --test coreml -- --ignored`.
#![cfg(target_os = "macos")]

use common::paths;
use listen::engine::coreml::CoreMl;
use listen::engine::{self, Recognizer, SAMPLE_RATE};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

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

/// Spell out a number as it would be said: 400 is "four hundred".
fn spell(n: u64) -> String {
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 10] = [
        "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    match n {
        0..20 => ONES[n as usize].to_string(),
        20..100 if n.is_multiple_of(10) => TENS[n as usize / 10].to_string(),
        20..100 => format!("{} {}", TENS[n as usize / 10], ONES[n as usize % 10]),
        100..1000 if n.is_multiple_of(100) => format!("{} hundred", ONES[n as usize / 100]),
        100..1000 => format!("{} hundred {}", ONES[n as usize / 100], spell(n % 100)),
        _ if n.is_multiple_of(1000) => format!("{} thousand", spell(n / 1000)),
        _ => format!("{} thousand {}", spell(n / 1000), spell(n % 1000)),
    }
}

/// Lower case, without punctuation, numbers spelled out.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '\'' {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .flat_map(|w| match w.parse::<u64>() {
            Ok(n) if n < 1_000_000 => spell(n).split(' ').map(str::to_string).collect(),
            _ => vec![w.to_string()],
        })
        .collect()
}

/// Word error rate of `heard` against `said`.
fn wer(said: &str, heard: &str) -> f64 {
    let (said, heard) = (words(said), words(heard));
    let mut row: Vec<usize> = (0..=heard.len()).collect();
    for (i, s) in said.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, h) in heard.iter().enumerate() {
            let substitution = diagonal + usize::from(s != h);
            diagonal = row[j + 1];
            row[j + 1] = substitution.min(row[j] + 1).min(row[j + 1] + 1);
        }
    }
    row[heard.len()] as f64 / said.len().max(1) as f64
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
