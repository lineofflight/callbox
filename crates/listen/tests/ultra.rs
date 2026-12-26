//! Parakeet Ultra through Core ML, the recogniser on a Mac, on the test
//! recordings: as it streams, and heard again whole as a dictation ends.
//! They need the model (`woofer models dictation --fetch`), so they are
//! ignored: `cargo test --release -p listen --test ultra -- --ignored`.
#![cfg(target_os = "macos")]

mod wer;

use common::paths;
use listen::config::Language;
use listen::engine::bias::Terms;
use listen::engine::ultra::{self, Ultra};
use listen::engine::{self, Recognizer, SAMPLE_RATE};
use listen::vocabulary::Vocabulary;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;
use wer::wer;

const FIXTURES: [&str; 6] = ["short", "refactor", "pause", "question", "review", "long"];
/// Names said by a macOS voice (`say -o`), which Parakeet writes as
/// "Ghosty" and "voice inc" until the vocabulary names them.
const NAMED: [(&str, &str); 2] = [("ghostty", "Ghostty"), ("voiceink", "VoiceInk")];
/// A list like one a user keeps, none of it said in `FIXTURES`.
const LIST: &str = "Herdr: herder, hurder\nGhostty\nKokoro\nVoiceInk: voice ink\nHyprland\nOmarchy\nFluidAudio\nTailscale\nKyutai\nMoshi, Mimi\nAntigravity\nNeovim\nratatui\nTokio\nSerde\nLima\nlaunchd\nParakeet\nSuperwhisper\nZellij\nNushell\nWaybar\nCodex\n";
/// 80 ms, as the microphone delivers it.
const PIECE: usize = SAMPLE_RATE as usize * 80 / 1000;

/// One recogniser for every test, as each holds the encoder in memory,
/// keeping each dictation to hear it again, and its words wanted as they
/// come, in any language, whatever the test before wanted.
fn engine() -> MutexGuard<'static, Ultra> {
    static ENGINE: OnceLock<Mutex<Ultra>> = OnceLock::new();
    let mut engine = ENGINE
        .get_or_init(|| {
            let started = Instant::now();
            let engine = ultra::load(&paths::cache_dir(), true).unwrap();
            println!("loaded in {:.2} s", started.elapsed().as_secs_f32());
            Mutex::new(engine)
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    engine.preview(true);
    engine.keep_to(Language::Any);
    engine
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

fn hear(engine: &mut Ultra, name: &str) -> String {
    engine::transcribe(engine, &audio(name), PIECE).unwrap()
}

/// The recordings twice over, half a second apart: 69 s, and what is said
/// in it.
fn minute() -> (Vec<f32>, String) {
    let gap = vec![0.0; SAMPLE_RATE as usize / 2];
    let (mut samples, mut texts) = (Vec::new(), Vec::new());
    for name in FIXTURES.iter().chain(&FIXTURES) {
        samples.extend(audio(name));
        samples.extend(&gap);
        texts.push(said(name).trim().to_string());
    }
    (samples, texts.join(" "))
}

/// Each recording as it streams, and heard again whole as it ends, which
/// is what is typed: both within a tenth, and the second hearing ready
/// the moment it is asked for, as the dictation's end heard it already.
#[test]
#[ignore = "needs the Core ML model"]
fn every_recording_is_heard_within_ten_percent_as_it_streams_and_again() {
    let mut engine = engine();
    engine.bias(&Vocabulary::default());
    for name in FIXTURES {
        let started = Instant::now();
        let streamed = hear(&mut engine, name);
        let took = started.elapsed().as_secs_f32();
        let asked = Instant::now();
        let again = engine.reread().unwrap().expect("heard again");
        let waited = asked.elapsed().as_secs_f64() * 1000.0;
        let seconds = audio(name).len() as f32 / SAMPLE_RATE as f32;
        let (rate, before) = (wer(&said(name), &again), wer(&said(name), &streamed));
        println!(
            "{name}: {:.1}% (streamed {:.1}%), {:.0}x real time, again in {waited:.2} ms, {again:?}",
            100.0 * rate,
            100.0 * before,
            seconds / took
        );
        assert!(before <= 0.10, "{name}: {streamed:?} for {:?}", said(name));
        assert!(rate <= 0.10, "{name}: {again:?} for {:?}", said(name));
        assert!(waited < 10.0, "{name}: {waited} ms");
    }
}

/// "Fix the bug.", said by a macOS voice with a Russian accent (`say -v
/// Milena`): heard in any language it is English spelt in Cyrillic, kept
/// to English it is what was said. What is English already is heard as
/// before.
#[test]
#[ignore = "needs the Core ML model"]
fn kept_to_english_a_short_dictation_is_spelt_in_its_letters() {
    let mut engine = engine();
    engine.bias(&Vocabulary::default());
    let mut heard = |language, name| {
        engine.keep_to(language);
        hear(&mut engine, name);
        engine.reread().unwrap().expect("heard again")
    };
    let any = heard(Language::Any, "accent");
    let english = heard(Language::English, "accent");
    println!("{any:?}, kept to English {english:?}");
    assert!(any.chars().any(|c| ('а'..='я').contains(&c)), "{any:?}");
    assert_eq!(english.trim(), said("accent").trim());
    for name in FIXTURES {
        let any = heard(Language::Any, name);
        assert_eq!(heard(Language::English, name), any, "{name}");
    }
}

/// `samples` heard with its words wanted as they come or not: what the
/// stream gave, what `finish` did, and the second hearing.
fn watched(engine: &mut Ultra, samples: &[f32], on: bool) -> (String, String, Option<String>) {
    engine.preview(on);
    engine.reset();
    let mut streamed = String::new();
    for piece in samples.chunks(PIECE) {
        streamed.push_str(&engine.push(piece).unwrap());
    }
    let finished = engine.finish().unwrap();
    (streamed, finished, engine.reread().unwrap())
}

/// With nobody watching, a dictation streams nothing, and is heard again
/// as it ends just as it is when it streams, over 15 s too; under 15 s,
/// that hearing is what it ends with.
#[test]
#[ignore = "needs the Core ML model"]
fn a_dictation_nobody_watches_streams_nothing_and_is_heard_again_the_same() {
    let mut engine = engine();
    engine.bias(&Vocabulary::default());
    let recordings = FIXTURES.iter().map(|name| (*name, audio(name), said(name)));
    let (samples, text) = minute();
    for (name, samples, said) in recordings.chain([("minute", samples, text)]) {
        let started = Instant::now();
        let (_, _, again) = watched(&mut engine, &samples, true);
        let streaming = started.elapsed().as_secs_f32();
        let started = Instant::now();
        let (streamed, finished, unwatched) = watched(&mut engine, &samples, false);
        let took = started.elapsed().as_secs_f32();
        println!("{name}: {took:.2} s unwatched, {streaming:.2} s streamed, {finished:?}");
        assert_eq!(streamed, "", "{name}");
        assert_eq!(unwatched, again, "{name}");
        if samples.len() <= 15 * SAMPLE_RATE as usize {
            assert!(wer(&said, &finished) <= 0.10, "{name}: {finished:?}");
        }
    }
}

/// Watched from halfway, as when the window shown while you dictate opens
/// late, the stream catches up and gives all it would have.
#[test]
#[ignore = "needs the Core ML model"]
fn a_stream_watched_from_halfway_catches_up() {
    let mut engine = engine();
    for name in FIXTURES {
        let samples = audio(name);
        let (streamed, finished, again) = watched(&mut engine, &samples, true);
        let (first, then) = samples.split_at(samples.len() / 2 / PIECE * PIECE);
        engine.preview(false);
        engine.reset();
        let mut caught = String::new();
        for piece in first.chunks(PIECE) {
            caught.push_str(&engine.push(piece).unwrap());
        }
        assert_eq!(caught, "", "{name}: streamed unwatched");
        engine.preview(true);
        for piece in then.chunks(PIECE) {
            caught.push_str(&engine.push(piece).unwrap());
        }
        caught.push_str(&engine.finish().unwrap());
        assert_eq!(caught, streamed.clone() + &finished, "{name}");
        assert_eq!(engine.reread().unwrap(), again, "{name}");
    }
}

/// With nobody watching, two presses are heard as one stretch just as
/// they are when they stream.
#[test]
#[ignore = "needs the Core ML model"]
fn two_dictations_nobody_watches_are_heard_as_one_the_same() {
    let mut engine = engine();
    let press = |name: &str| {
        let quiet = vec![0.0; SAMPLE_RATE as usize * 4 / 10];
        [&quiet[..], &audio(name), &quiet[..]].concat()
    };
    let as_one = |engine: &mut Ultra, on: bool| {
        engine.forget();
        watched(engine, &press("short"), on);
        watched(engine, &press("refactor"), on);
        engine.rejoin().unwrap()
    };
    let streamed = as_one(&mut engine, true);
    assert!(streamed.is_some(), "not heard as one");
    assert_eq!(as_one(&mut engine, false), streamed);
}

#[test]
#[ignore = "needs the Core ML model"]
fn the_size_of_the_pieces_does_not_change_the_text() {
    let mut engine = engine();
    for name in FIXTURES {
        let at = |engine: &mut Ultra, piece: usize| {
            let streamed = engine::transcribe(engine, &audio(name), piece).unwrap();
            (streamed, engine.reread().unwrap())
        };
        let small = at(&mut engine, PIECE);
        assert_eq!(small, at(&mut engine, SAMPLE_RATE as usize), "{name}");
        assert_eq!(small, at(&mut engine, 1_000), "{name}");
    }
}

/// Over 15 s, a dictation is heard again whole in pieces, each cut where
/// it is quietest.
#[test]
#[ignore = "needs the Core ML model"]
fn a_minute_is_heard_again_in_pieces() {
    let (samples, text) = minute();
    let mut engine = engine();
    let streamed = engine::transcribe(&mut *engine, &samples, PIECE).unwrap();
    let started = Instant::now();
    let again = engine.reread().unwrap().expect("heard again");
    let took = started.elapsed().as_secs_f64() * 1000.0;
    let (rate, before) = (wer(&text, &again), wer(&text, &streamed));
    println!(
        "{:.0} s: {:.1}% (streamed {:.1}%) in {took:.0} ms, {again:?}",
        samples.len() as f32 / SAMPLE_RATE as f32,
        100.0 * rate,
        100.0 * before,
    );
    assert!(before <= 0.10, "{streamed:?}");
    assert!(rate <= 0.10, "{again:?}");
}

#[test]
#[ignore = "needs the Core ML model"]
fn reset_forgets_the_last_dictation() {
    let mut engine = engine();
    let first = hear(&mut engine, "long");
    let other = hear(&mut engine, "refactor");
    assert_eq!(hear(&mut engine, "long"), first);

    // Halfway through, as when a dictation is cancelled.
    let long = audio("long");
    for piece in long[..long.len() / 2].chunks(PIECE) {
        engine.push(piece).unwrap();
    }
    engine.reset();
    assert_eq!(hear(&mut engine, "refactor"), other);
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
    assert_eq!(hear(&mut engine, "refactor"), text);
    // And with nothing heard at all.
    assert_eq!(engine.finish().unwrap(), "");
}

/// Forgotten, or with none before, nothing is heard again or as one
/// stretch.
#[test]
#[ignore = "needs the Core ML model"]
fn a_dictation_forgotten_is_not_heard_again() {
    let mut engine = engine();
    hear(&mut engine, "short");
    engine.forget();
    assert_eq!(engine.reread().unwrap(), None);
    // Two presses, each with the quiet of the microphone opening before
    // it and the tail after; the second's reset makes the first the one
    // before.
    let press = |name: &str| {
        let quiet = vec![0.0; SAMPLE_RATE as usize * 4 / 10];
        [&quiet[..], &audio(name), &quiet[..]].concat()
    };
    engine::transcribe(&mut *engine, &press("short"), PIECE).unwrap();
    engine::transcribe(&mut *engine, &press("refactor"), PIECE).unwrap();
    let (heard, then) = engine.rejoin().unwrap().expect("after the one before");
    println!("{heard:?} then {then:?}");
    assert_eq!(wer(&said("short"), &heard), 0.0, "{heard:?}");
    assert_eq!(wer(&said("refactor"), &then), 0.0, "{then:?}");
    engine.forget();
    assert_eq!(engine.rejoin().unwrap(), None);
}

#[test]
#[ignore = "needs the Core ML model"]
fn the_encoder_runs_on_the_neural_engine() {
    let placement = ultra::placement(&paths::cache_dir()).unwrap();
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

/// The vocabulary's names are heard as the second hearing, which is what
/// is typed, scores them.
#[test]
#[ignore = "needs the Core ML model"]
fn a_name_in_the_vocabulary_is_heard_where_its_letters_were_not() {
    let mut engine = engine();
    for (name, term) in NAMED {
        engine.bias(&Vocabulary::default());
        hear(&mut engine, name);
        let plain = engine.reread().unwrap().expect("heard again");
        assert!(
            !plain.contains(term),
            "{name}: {plain:?} with no vocabulary"
        );
        engine.bias(&Vocabulary::parse(LIST));
        hear(&mut engine, name);
        let heard = engine.reread().unwrap().expect("heard again");
        println!("{name}: {plain:?} -> {heard:?}");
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

/// A name with an accent is scored through Ultra's joint as written, and
/// heard where its plain letters were, in a sentence and ending one. A
/// word listed as a sound of it, "girls", stays as said for real: of 30
/// such recordings none became the name, and `girls` is one that came
/// near, 2 nats short of it.
#[test]
#[ignore = "needs the Core ML model"]
fn a_name_with_an_accent_is_heard_and_a_sound_of_it_said_for_real_stands() {
    let mut engine = engine();
    for name in ["gulsu", "gulsu-last", "girls"] {
        engine.bias(&Vocabulary::default());
        hear(&mut engine, name);
        let plain = engine.reread().unwrap().expect("heard again");
        assert!(!plain.contains("Gülsu"), "{name}: {plain:?}");
        engine.bias(&Vocabulary::parse("Gülsu: ~girls\n"));
        hear(&mut engine, name);
        let heard = engine.reread().unwrap().expect("heard again");
        println!("{name}: {plain:?} -> {heard:?}");
        assert_eq!(heard.trim(), said(name).trim(), "{name}");
    }
    engine.bias(&Vocabulary::default());
}

/// Ultra's pieces have no İ, so such a name is spelled plain to be scored.
#[test]
#[ignore = "needs the Core ML model"]
fn a_name_ultra_cannot_spell_as_written_is_still_a_term() {
    let path = paths::cache_dir()
        .join(ultra::DIR)
        .join("parakeet_v3_vocab.json");
    let map: HashMap<usize, String> =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut pieces = vec![String::new(); map.keys().max().unwrap() + 1];
    for (id, piece) in map {
        pieces[id] = piece.replace('\u{2581}', " ");
    }
    let names = [
        "İlyas",
        "İlker",
        "Oğuz",
        "Şule",
        "Gülsu",
        "Ĳssel",
        "François",
    ];
    let terms = Terms::compile(&Vocabulary::parse(&names.join("\n")), &pieces);
    for term in terms.terms() {
        let spelled: Vec<&str> = term.ids.iter().map(|&i| &*pieces[i as usize]).collect();
        println!("{}: {spelled:?}", term.text);
    }
    let compiled: Vec<&str> = terms.terms().iter().map(|t| t.text.as_str()).collect();
    assert_eq!(compiled, names);
}

#[test]
#[ignore = "needs the Core ML model"]
fn the_vocabulary_leaves_ordinary_speech_as_it_was() {
    let mut engine = engine();
    for name in FIXTURES {
        engine.bias(&Vocabulary::default());
        hear(&mut engine, name);
        let plain = engine.reread().unwrap();
        engine.bias(&Vocabulary::parse(LIST));
        hear(&mut engine, name);
        assert_eq!(engine.reread().unwrap(), plain, "{name}");
    }
    engine.bias(&Vocabulary::default());
}
