//! Long pauses: speech, a pause of room noise, and more speech, heard 80
//! ms at a time through both recognisers, as listen hears them, the pause
//! cut short, and whole. Whole, past about 5 s, Parakeet Unified drops the
//! first word or so after it, and v3 now and then past 14. Needs both
//! models, so ignored: `cargo test --release -p listen --test pauses --
//! --ignored`.

mod wer;

use common::paths;
use listen::config::Language;
use listen::engine::{self, Recognizer, SAMPLE_RATE};
use listen::pauses::Pauses;
use std::path::PathBuf;
use wer::{wer, words};

/// 80 ms, as the microphone delivers it.
const PIECE: usize = SAMPLE_RATE as usize * 80 / 1000;
/// Each recording, then the one after it, a pause apart.
const PAIRS: [(&str, &str); 6] = [
    ("refactor", "question"),
    ("review", "short"),
    ("long", "refactor"),
    ("question", "review"),
    ("short", "long"),
    ("pause", "question"),
];

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/{name}"))
}

fn audio(name: &str) -> Vec<f32> {
    engine::read_wav(&fixture(&format!("{name}.wav"))).unwrap()
}

fn said(name: &str) -> String {
    std::fs::read_to_string(fixture(&format!("{name}.txt")))
        .unwrap()
        .trim()
        .to_string()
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

/// `first`, a pause of `seconds`, then `second`, all over room noise at
/// `db`.
fn dictation(first: &[f32], seconds: f32, second: &[f32], db: f32) -> Vec<f32> {
    let pause = (seconds * SAMPLE_RATE as f32) as usize;
    let lead = SAMPLE_RATE as usize * 3 / 10;
    let end = SAMPLE_RATE as usize / 2;
    let mut audio = vec![0.0; lead];
    audio.extend(first);
    audio.extend(vec![0.0; pause]);
    audio.extend(second);
    audio.extend(vec![0.0; end]);
    let noise = room(audio.len(), db, &mut 7);
    audio.iter().zip(noise).map(|(s, n)| s + n).collect()
}

/// Words wrong, as the recognisers' tests count them.
fn errors(said: &str, heard: &str) -> usize {
    (wer(said, heard) * words(said).len() as f64).round() as usize
}

/// Words wrong over the pairs, a pause of `seconds` between, at `db`.
fn wrong(engine: &mut dyn Recognizer, seconds: f32, db: f32) -> usize {
    let mut wrong = 0;
    for (a, b) in PAIRS {
        let audio = dictation(&audio(a), seconds, &audio(b), db);
        let heard = engine::transcribe(engine, &audio, PIECE).unwrap();
        let text = format!("{} {}", said(a), said(b));
        let e = errors(&text, &heard);
        if e > 0 {
            println!("  {db} dB, {seconds} s, {a} then {b}: {e} wrong, {heard:?}");
        }
        wrong += e;
    }
    wrong
}

#[test]
#[ignore = "needs both models"]
fn no_word_is_lost_after_a_long_pause() {
    let words: usize = PAIRS
        .iter()
        .map(|(a, b)| wer::words(&format!("{} {}", said(a), said(b))).len())
        .sum();
    let pauses = [3.0, 6.0, 10.0, 14.0, 30.0];
    for language in [Language::English, Language::Any] {
        let load = || engine::load(language, &paths::cache_dir(), false).unwrap();
        for db in [-60.0, -50.0] {
            let mut whole = load();
            let lost: Vec<usize> = pauses
                .iter()
                .map(|&seconds| wrong(whole.as_mut(), seconds, db))
                .collect();
            drop(whole);
            let mut cut = Pauses::new(load());
            let before = wrong(&mut cut, 0.9, db);
            for (seconds, lost) in pauses.into_iter().zip(lost) {
                let cut_wrong = wrong(&mut cut, seconds, db);
                println!(
                    "{language:?}, {db} dB, a pause of {seconds} s: of {words} words, {lost} wrong whole, {cut_wrong} cut short, {before} after 0.9 s"
                );
                assert!(cut_wrong <= before, "{language:?}, {db} dB, {seconds} s");
            }
        }
    }
}
