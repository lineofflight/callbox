//! Hands-free on the test recordings: each heard 80 ms at a time through
//! Parakeet Ultra, as a tapped dictation hears it, over the room, and
//! left for the pause after it to end it (`listen::turn`), by the words
//! alone and with Smart Turn hearing the voice. Needs the Core ML models,
//! Smart Turn's from `scripts/smart-turn.sh`, so ignored: `cargo test
//! --release -p listen --test turn -- --ignored --nocapture
//! --test-threads=1`.
//!
//! The recordings are a macOS voice's, cut between two words for a pause
//! mid-thought: harder than a person's pause, whose voice stays up.
#![cfg(target_os = "macos")]

use common::paths;
use listen::audio::speech::{FRAME, Floor};
use listen::config::Language;
use listen::engine::{self, Recognizer, SAMPLE_RATE, ultra};
use listen::pauses::Pauses;
use listen::smart_turn::SmartTurn;
use listen::tail::Tail;
use listen::turn::{self, Ending, Turn, Verdict};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// 80 ms, as the microphone delivers it.
const PIECE: usize = SAMPLE_RATE as usize * 80 / 1000;
/// Each said as one finished thought.
const FINISHED: [&str; 9] = [
    "short", "refactor", "pause", "question", "review", "long", "okay", "yes", "girls",
];
/// Each cut between every two words.
const CUT: [&str; 6] = ["short", "refactor", "pause", "question", "review", "girls"];

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/{name}"))
}

fn audio(name: &str) -> Vec<f32> {
    engine::read_wav(&fixture(&format!("{name}.wav"))).unwrap()
}

/// The room, at -60 dBFS, the same for the same `seed`.
fn room(n: usize, seed: &mut u32) -> Vec<f32> {
    let amplitude = 10f32.powf(-60.0 / 20.0) * 3f32.sqrt();
    (0..n)
        .map(|_| {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            amplitude * ((*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0)
        })
        .collect()
}

fn seconds(s: f32) -> usize {
    (s * SAMPLE_RATE as f32) as usize
}

/// How a dictation ended itself: the sample it ended at, how far into
/// its pause, and why; what it heard, the words held back in brackets;
/// and how long the look at them and the voice took.
struct Ended {
    at: usize,
    quiet: Duration,
    verdict: Verdict,
    heard: String,
    looked: Duration,
    judged: Duration,
}

/// What hears: Parakeet Ultra, and Smart Turn where the voice counts.
struct Ears {
    engine: Pauses,
    voice: SmartTurn,
}

fn load() -> Ears {
    let started = Instant::now();
    // Kept to be heard again as each ends, as on a Mac.
    let engine = Pauses::new(Box::new(ultra::load(&paths::cache_dir(), true).unwrap()));
    // `scripts/smart-turn.sh` puts it with the others, or where this says.
    let models = std::env::var_os("SMART_TURN_MODELS").map_or_else(paths::cache_dir, PathBuf::from);
    let voice = SmartTurn::load(&models).expect("Smart Turn: run scripts/smart-turn.sh");
    println!("loaded in {:.2} s", started.elapsed().as_secs_f32());
    Ears { engine, voice }
}

/// `audio`, heard as a tapped dictation hears it, until it ends itself,
/// the voice heard too `with_voice`.
fn hands_free(ears: &mut Ears, audio: &[f32], with_voice: bool) -> Option<Ended> {
    let step = engine::step(Language::English);
    let engine = &mut ears.engine;
    engine.reset();
    engine.preview(true);
    let (mut tail, mut turn, mut heard) = (Tail::default(), Turn::default(), String::new());
    let (mut looked, mut judged) = (Duration::ZERO, Duration::ZERO);
    let mut at = 0;
    for piece in audio.chunks(PIECE) {
        at += piece.len();
        tail.push(piece);
        turn.hear(piece);
        let text = engine.push(piece).unwrap();
        heard.push_str(&text);
        turn.push(&text);
        let Some(pause) = turn::pause(tail.quiet(), None, step) else {
            continue;
        };
        let peek = || {
            let asked = Instant::now();
            let held = engine.peek().unwrap();
            looked = asked.elapsed();
            if let Some(held) = &held {
                heard.push_str(&format!(" [{held}]"));
            }
            held
        };
        let voice = &mut ears.voice;
        let judge = |audio: &[f32]| {
            let asked = Instant::now();
            let finished = with_voice.then(|| voice.finished(audio).unwrap());
            judged = asked.elapsed();
            finished
        };
        if let Some(verdict) = turn.verdict(pause, step, peek, judge)
            && pause.quiet >= verdict.wait
        {
            engine.finish().unwrap();
            return Some(Ended {
                at,
                quiet: pause.quiet,
                verdict,
                heard,
                looked,
                judged,
            });
        }
    }
    engine.finish().unwrap();
    None
}

/// The room, `name`, and 10 s of the room; and where `name` ends.
fn said(name: &str, seed: &mut u32) -> (Vec<f32>, usize) {
    let clip = audio(name);
    let mut samples = room(seconds(0.3), seed);
    samples.extend(clip.iter().zip(room(clip.len(), seed)).map(|(s, r)| s + r));
    let end = samples.len();
    samples.extend(room(seconds(10.0), seed));
    (samples, end)
}

fn voice(finished: Option<f32>) -> String {
    finished.map_or("unheard".into(), |p| format!("{p:.2}"))
}

/// By the words alone, every finished thought ends a second into its
/// pause; with the voice, those it sounds finished in do, and the rest
/// wait longer, none past `DOUBTED`.
#[test]
#[ignore = "needs the Core ML models"]
fn a_finished_thought_ends_a_second_into_its_pause() {
    let mut ears = load();
    for with_voice in [false, true] {
        let (mut seed, mut soon) = (1, 0);
        for name in FINISHED {
            let (samples, end) = said(name, &mut seed);
            let ended = hands_free(&mut ears, &samples, with_voice).expect("never ended");
            let v = ended.verdict;
            println!(
                "{name}: {:?}, the voice {}, {:.2} s into its pause, the look {:.0} ms, the voice {:.0} ms: {}",
                v.ending,
                voice(v.finished),
                ended.quiet.as_secs_f32(),
                ended.looked.as_secs_f64() * 1000.0,
                ended.judged.as_secs_f64() * 1000.0,
                ended.heard
            );
            assert!(ended.at >= end, "{name}: ended within it");
            assert_eq!(v.ending, Ending::Finished, "{name}");
            assert!(ended.quiet < v.wait + Duration::from_millis(100), "{name}");
            soon += usize::from(v.wait == turn::FINISHED);
        }
        println!(
            "{}: {soon} of {} ended a second in",
            if with_voice {
                "words and voice"
            } else {
                "words"
            },
            FINISHED.len()
        );
        if !with_voice {
            assert_eq!(soon, FINISHED.len());
        }
    }
}

/// Where in `audio` speech stops for a moment, between words: the
/// middle sample of each stretch of 40 ms or more without speech, from
/// the first speech to the last.
fn gaps(audio: &[f32]) -> Vec<usize> {
    let mut floor = Floor::default();
    let speech: Vec<bool> = audio
        .as_chunks::<FRAME>()
        .0
        .iter()
        .map(|frame| floor.level(frame).speech)
        .collect();
    let first = speech.iter().position(|&s| s).unwrap();
    let last = speech.iter().rposition(|&s| s).unwrap();
    let (mut gaps, mut from) = (Vec::new(), None);
    for (frame, &is) in speech.iter().enumerate().take(last + 1).skip(first) {
        match (is, from) {
            (false, None) => from = Some(frame),
            (true, Some(start)) => {
                if frame - start >= 2 {
                    gaps.push((start + frame) / 2 * FRAME);
                }
                from = None;
            }
            _ => {}
        }
    }
    gaps
}

/// Each recording with a pause of 4 s put between two of its words, at
/// each place it stops for a moment: how often the pause ends it. Parakeet
/// puts a full stop after almost any word a pause follows, so by the
/// words alone most do; the voice waits most out.
#[test]
#[ignore = "needs the Core ML models"]
fn a_pause_mid_thought_is_mostly_waited_out_with_the_voice() {
    let mut ears = load();
    let mut cuts = [0, 0];
    let mut pauses = 0;
    let mut seed = 2;
    for name in CUT {
        let clip = audio(name);
        let clip: Vec<f32> = clip
            .iter()
            .zip(room(clip.len(), &mut seed))
            .map(|(s, r)| s + r)
            .collect();
        for at in gaps(&clip) {
            let mut samples = room(seconds(0.3), &mut seed);
            samples.extend(&clip[..at]);
            samples.extend(room(seconds(4.0), &mut seed));
            samples.extend(&clip[at..]);
            let end = samples.len();
            samples.extend(room(seconds(10.0), &mut seed));
            pauses += 1;
            for (cut, with_voice) in cuts.iter_mut().zip([false, true]) {
                let ended = hands_free(&mut ears, &samples, with_voice).expect("never ended");
                let early = ended.at < end;
                *cut += usize::from(early);
                println!(
                    "{name} paused {:.2} s in, {}: {}, {:?}, the voice {}, {:.2} s into a pause: {}",
                    at as f32 / SAMPLE_RATE as f32,
                    if with_voice {
                        "words and voice"
                    } else {
                        "words"
                    },
                    if early { "CUT" } else { "waited" },
                    ended.verdict.ending,
                    voice(ended.verdict.finished),
                    ended.quiet.as_secs_f32(),
                    ended.heard
                );
            }
        }
    }
    let [words, both] = cuts;
    println!(
        "of {pauses} pauses between words, {words} ended the dictation by the words alone, {both} with the voice"
    );
    assert!(both < words, "the voice waited out no more");
    assert!(both * 2 <= pauses, "{both} of {pauses}");
}
