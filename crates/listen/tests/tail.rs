//! The tail a stopped dictation records past the key, through both
//! recognisers: when the key comes up early, while a word is still being
//! said, the base tail alone cuts it, and the tail it grows hears it whole.
//! Needs both models, so ignored: `cargo test --release -p listen --test
//! tail -- --ignored`.

mod wer;

use common::paths;
use listen::audio::cue::Cue;
use listen::config::Language;
use listen::engine::{self, SAMPLE_RATE};
use listen::tail::{self, Tail};
use std::path::PathBuf;
use std::time::Duration;

const FIXTURES: [&str; 6] = ["short", "refactor", "pause", "question", "review", "long"];
/// 80 ms, as the microphone delivers it and the session takes it.
const PIECE: usize = SAMPLE_RATE as usize * 80 / 1000;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/{name}"))
}

fn samples(ms: u64) -> usize {
    SAMPLE_RATE as usize * ms as usize / 1000
}

fn seconds(n: usize) -> Duration {
    Duration::from_secs_f64(n as f64 / f64::from(SAMPLE_RATE))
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

/// Speech ends with its last 10 ms louder than 2% of its loudest.
fn speech_end(audio: &[f32]) -> usize {
    let frame = samples(10);
    let loudness: Vec<f32> = audio
        .chunks(frame)
        .map(|f| (f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32).sqrt())
        .collect();
    let top = loudness.iter().fold(0.0, |top: f32, l| top.max(*l));
    let last = loudness.iter().rposition(|&l| l > 0.02 * top).unwrap();
    (last + 1) * frame
}

/// How much a dictation records, the key up at sample `release`, as the
/// session ticks: each poll, and once more as the base tail ends.
fn recorded(audio: &[f32], release: usize) -> usize {
    let mut tail = Tail::default();
    let taken = release / PIECE * PIECE;
    for piece in audio[..taken].chunks(PIECE) {
        tail.push(piece);
    }
    tail.stop(seconds(release - taken));
    let (mut waited, mut heard) = (Duration::ZERO, taken);
    loop {
        let now = release + samples(waited.as_millis() as u64);
        tail.push(&audio[heard..now]);
        heard = now;
        if tail.over(waited) {
            return now;
        }
        let poll = Duration::from_millis(80);
        waited = if waited < tail::BASE {
            (waited + poll).min(tail::BASE)
        } else {
            waited + poll
        };
    }
}

/// Words wrong, as the recognisers' tests count them.
fn errors(said: &str, heard: &str) -> usize {
    (wer::wer(said, heard) * wer::words(said).len() as f64).round() as usize
}

#[test]
#[ignore = "needs both models"]
fn a_word_the_base_tail_cuts_is_heard_whole_in_a_grown_one() {
    let stop = Cue::Stop.heard();
    for language in [Language::English, Language::Any] {
        let mut engine = engine::load(language, &paths::cache_dir(), false).unwrap();
        let (mut cut, mut whole) = (0, 0);
        for (n, name) in FIXTURES.iter().enumerate() {
            let clean = engine::read_wav(&fixture(&format!("{name}.wav"))).unwrap();
            let said = std::fs::read_to_string(fixture(&format!("{name}.txt"))).unwrap();
            let lead = samples(300);
            let mut audio = vec![0.0; lead];
            audio.extend(&clean);
            audio.extend(vec![0.0; samples(2000)]);
            let floor = room(audio.len(), -60.0, &mut (n as u32 + 1));
            for (s, r) in audio.iter_mut().zip(floor) {
                *s += r;
            }
            let end = lead + speech_end(&clean);
            for early in [400, 500, 600] {
                let release = end - samples(early);
                // The stop sound, at its own level, once the speakers are up.
                let mut audio = audio.clone();
                for (s, c) in audio[release + samples(100)..].iter_mut().zip(&stop) {
                    *s += c;
                }
                let base = release + samples(tail::BASE.as_millis() as u64);
                let grown = recorded(&audio, release);
                let mut hear = |len: usize| {
                    let heard = engine::transcribe(engine.as_mut(), &audio[..len], PIECE).unwrap();
                    errors(&said, &heard)
                };
                let (on_base, on_grown) = (hear(base), hear(grown));
                println!(
                    "{language:?}, {name}, the key {early} ms early: {on_base} words wrong on the base tail, {on_grown} on {} ms",
                    (grown - release) * 1000 / SAMPLE_RATE as usize
                );
                assert!(on_grown <= on_base, "{language:?}, {name}, {early} ms");
                cut += on_base;
                whole += on_grown;
            }
        }
        println!("{language:?}: {cut} words wrong on the base tail, {whole} on the grown one");
        assert!(whole < cut, "{language:?}");
    }
}
