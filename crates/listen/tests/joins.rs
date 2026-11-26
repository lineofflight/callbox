//! A sentence said over two presses of the key: each dictation heard on
//! its own ends with a full stop and starts with a capital, and the two
//! heard again as one stretch (`Recognizer::rejoin`), before the second
//! is typed, say whether the sentence runs on. Needs the Mac's model,
//! Parakeet Ultra, so ignored: `cargo test --release -p listen --test
//! joins -- --ignored`.
#![cfg(target_os = "macos")]

use common::paths;
use listen::config::Language;
use listen::engine::{self, Recognizer, SAMPLE_RATE};
use listen::fix;
use listen::pauses::Pauses;
use listen::text::TextFilter;
use listen::vocabulary::Vocabulary;
use std::path::PathBuf;
use std::time::Instant;

/// 80 ms, as the microphone delivers it.
const PIECE: usize = SAMPLE_RATE as usize * 80 / 1000;

/// Each pair of recordings, said one after the other, and how the
/// second should start once they stand as one sentence; `None` for two
/// sentences, each typed as it is.
const PAIRS: [(&str, Option<&str>); 12] = [
    ("installment", Some("but actually")),
    ("daemon", Some("still crashes")),
    ("folder", Some("into the")),
    ("token", Some("the server")),
    ("commits", Some("and tell")),
    ("parser", Some("before we")),
    ("monday", Some("Monday")),
    ("linux", Some("Linux")),
    ("tests", None),
    ("build", None),
    ("server", None),
    ("right", None),
];

fn audio(name: &str) -> Vec<f32> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/{name}.wav"));
    engine::read_wav(&path).unwrap()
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

/// `speech` as a press records it: `lead` s of the room before it, as the
/// microphone opens, and `tail` s after, over room noise at -60 dBFS.
fn press(speech: &[f32], lead: f32, tail: f32, seed: &mut u32) -> Vec<f32> {
    let s = |seconds: f32| (seconds * SAMPLE_RATE as f32) as usize;
    let mut audio = vec![0.0; s(lead)];
    audio.extend(speech);
    audio.extend(vec![0.0; s(tail)]);
    let noise = room(audio.len(), -60.0, seed);
    audio.iter().zip(noise).map(|(s, n)| s + n).collect()
}

/// `heard`, as the session filters it.
fn filtered(heard: &str) -> String {
    let mut filter = TextFilter::new(&Vocabulary::default());
    filter.push(heard) + &filter.finish()
}

/// What a dictation of `audio` types, as the session does: as it
/// streamed, with the words heard otherwise again whole put right, or as
/// heard again whole, where that replaces the stream.
fn dictate(engine: &mut dyn Recognizer, audio: &[f32]) -> String {
    let streamed = filtered(&engine::transcribe(engine, audio, PIECE).unwrap());
    let again = filtered(&engine.reread().unwrap().expect("heard again"));
    if engine.replaces() && !again.trim().is_empty() {
        again
    } else {
        fix::corrected(&streamed, &again)
    }
}

/// The two presses of `name`, `tail` s of the room after the first's
/// speech and `lead` s before the second's: as each is typed on its own,
/// and as they stand with the second typed joined.
fn pair(engine: &mut dyn Recognizer, name: &str, tail: f32, lead: f32) -> (String, String) {
    let first = audio(&format!("joins/{name}-1"));
    let second = audio(&format!("joins/{name}-2"));
    presses(engine, &first, &second, tail, lead)
}

/// As `pair`, of the recordings `first` and `second`.
fn presses(
    engine: &mut dyn Recognizer,
    first: &[f32],
    second: &[f32],
    tail: f32,
    lead: f32,
) -> (String, String) {
    let mut seed = 7;
    let first = press(first, 0.4, tail, &mut seed);
    let second = press(second, lead, 0.4, &mut seed);
    let before = dictate(engine, &first);
    let after = dictate(engine, &second);
    let typed = format!("{before}{after}");
    let started = Instant::now();
    let (heard, then) = engine.rejoin().unwrap().expect("heard as one stretch");
    let took = started.elapsed().as_secs_f32();
    assert!(took < 0.1, "{took} s");
    let mut filter = TextFilter::new(&Vocabulary::default());
    let heard = filter.push(&heard) + &filter.flush();
    let then = filter.push(&then) + &filter.finish();
    let stands = match fix::join(&before, &after, &heard, &then) {
        Some(join) => join.apply(&before),
        None => typed.clone(),
    };
    (typed, stands)
}

/// Over 0.7 to 6.8 s of the room between the two, as a quick second
/// press leaves and a slow one, its pause cut short: no two sentences are
/// ever joined, and of the 8 said over two presses, 4 ways each, 15 are.
/// The rest are typed as they are: Ultra hears a full stop wherever the
/// quiet between the two runs to a second or more, so of the 8, 6 are
/// joined with 0.7 s between and 3 or 4 with more; "But actually" and
/// "Before we" are heard as new sentences each time. Unified joined 26:
/// it runs sentences together.
#[test]
#[ignore = "needs the Core ML model"]
fn a_sentence_said_over_two_presses_is_joined_and_two_sentences_are_not() {
    let inner = engine::load(Language::English, &paths::cache_dir(), true).unwrap();
    let mut engine = Pauses::new(inner);
    let (mut joined, mut missed, mut wrong) = (0, 0, 0);
    for (tail, lead) in [(0.3, 0.4), (0.8, 1.0), (0.8, 2.6), (0.8, 6.0)] {
        for (name, one) in PAIRS {
            let (typed, stands) = pair(&mut engine, name, tail, lead);
            let count = match one {
                Some(second) => {
                    let one = stands
                        .find(second)
                        .is_some_and(|at| !stands[..at].trim_end().ends_with(['.', '?', '!']));
                    if one { &mut joined } else { &mut missed }
                }
                None if stands == typed => continue,
                None => &mut wrong,
            };
            *count += 1;
            println!("{name}, {tail} s and {lead} s: {typed:?} -> {stands:?}");
        }
    }
    println!("{joined} joined, {missed} typed as they are, {wrong} sentences joined that are two");
    assert_eq!(wrong, 0);
    assert!(joined >= 15, "{joined} joined");
}

/// Listen's other recordings, each a sentence of its own, in every order
/// of two, though in two voices: none is joined to another.
#[test]
#[ignore = "needs the Core ML model"]
fn whole_sentences_are_never_joined() {
    const SENTENCES: [&str; 7] = [
        "refactor", "pause", "review", "question", "short", "ghostty", "voiceink",
    ];
    let inner = engine::load(Language::English, &paths::cache_dir(), true).unwrap();
    let mut engine = Pauses::new(inner);
    let mut wrong = 0;
    for first in SENTENCES {
        for second in SENTENCES.into_iter().filter(|second| *second != first) {
            let (typed, stands) = presses(&mut engine, &audio(first), &audio(second), 0.3, 0.4);
            if stands != typed {
                println!("{first} then {second}: {typed:?} -> {stands:?}");
                wrong += 1;
            }
        }
    }
    assert_eq!(wrong, 0);
}
