//! The terms an agent said, heard in what the user says back: Pocket says
//! a reply, and Parakeet Ultra hears it as a dictation is heard, with the
//! terms the agent's words gave (`common::spoken`), heard again whole and
//! through the text filter. Ordinary words near them, or that the agent
//! wrote in a name's case, stay as heard without them. They need the
//! Pocket packs and Ultra, and fetch nothing:
//! `cargo test --release -p say --test spoken -- --ignored --nocapture`.
#![cfg(target_os = "macos")]

mod common;

use crate::common::pocket;
use listen::engine::ultra::{self, Ultra};
use listen::engine::{self, Recognizer, SAMPLE_RATE as HEARS};
use listen::text::TextFilter;
use listen::vocabulary::Vocabulary;
use say::engine::Tts;
use say::language::Language;
use say::tts::pocket::{Pocket, SAMPLE_RATE};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// What the agent said: three names, and ordinary words in a name's case.
const AGENT: &str = "I can host it on Hetzner, on Scaleway, or behind Coolify. \
    I opened Claude Code, checked Settings on the Studio Display, and asked Mark.";

/// Replies with the names, each with the name it must be typed with.
/// Ultra writes the last two in lower case without them.
const REPLIES: [(&str, &str); 4] = [
    ("Let's go with Hetzner for now.", "Hetzner"),
    ("Is Scaleway cheaper than the other one?", "Scaleway"),
    ("Then set up Coolify on the new box.", "Coolify"),
    ("I think Scaleway and Coolify are both fine.", "Coolify"),
];

/// Ordinary words, near the names or written by the agent in a name's
/// case: none may change.
const ORDINARY: [&str; 4] = [
    "We made some cool finds at the market on a small scale.",
    "The scale on the way in was broken, so we found another.",
    "The code in the settings file looks fine.",
    "Put the display in the studio and mark it done.",
];

/// 80 ms, as the microphone delivers it.
const PIECE: usize = HEARS as usize * 80 / 1000;

/// The seeds of Pocket's noise: two ways of saying each.
const SEEDS: [u64; 2] = [1, 2];

fn loaded() -> &'static Pocket {
    static POCKET: OnceLock<Pocket> = OnceLock::new();
    POCKET.get_or_init(pocket)
}

fn ear() -> MutexGuard<'static, Ultra> {
    static EAR: OnceLock<Mutex<Ultra>> = OnceLock::new();
    EAR.get_or_init(|| Mutex::new(ultra::load(&::common::paths::cache_dir(), true).unwrap()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// `text` said by the default voice, at 16 kHz.
fn said(text: &str, seed: u64) -> Vec<f32> {
    let pocket = loaded();
    pocket.reseed(seed);
    let voice = say::voices::find(say::voices::DEFAULT).unwrap();
    let pcm = pocket
        .synthesize_in(text, Language::English, voice)
        .unwrap()
        .samples;
    ::common::resample::resample(&pcm, SAMPLE_RATE, HEARS).unwrap()
}

/// `samples` heard as a dictation with `vocabulary`: heard again whole,
/// then through the text filter, as the session types it.
fn heard(ear: &mut Ultra, samples: &[f32], vocabulary: &Vocabulary) -> String {
    ear.bias(vocabulary);
    engine::transcribe(ear, samples, PIECE).unwrap();
    let again = ear.reread().unwrap().expect("heard again");
    let mut filter = TextFilter::new(vocabulary);
    let typed = filter.push(&again) + &filter.finish();
    typed.trim().to_string()
}

/// The vocabulary a dictation is heard with after `AGENT`.
fn after_the_agent() -> Vocabulary {
    let terms = ::common::spoken::terms(AGENT);
    assert_eq!(
        terms,
        [
            "Hetzner", "Scaleway", "Coolify", "Claude", "Code", "Settings", "Studio", "Display",
            "Mark"
        ]
    );
    Vocabulary::default().and_said(&terms)
}

/// Each name the agent said is typed as the agent spelled it, in lower
/// case as Ultra hears it on its own too.
#[test]
#[ignore = "needs the Pocket packs and Parakeet Ultra"]
fn the_names_an_agent_said_are_typed_as_it_spelled_them() {
    let with = after_the_agent();
    let mut ear = ear();
    let mut missed = Vec::new();
    for (reply, name) in REPLIES {
        for seed in SEEDS {
            let samples = said(reply, seed);
            let plain = heard(&mut ear, &samples, &Vocabulary::default());
            let typed = heard(&mut ear, &samples, &with);
            println!("said  {reply}\nplain {plain}\ntyped {typed}");
            if !typed.contains(name) {
                missed.push(format!("{name}: {typed:?}"));
            }
        }
    }
    assert!(missed.is_empty(), "{missed:?}");
}

/// Ordinary words stay as heard without the agent's terms.
#[test]
#[ignore = "needs the Pocket packs and Parakeet Ultra"]
fn ordinary_words_stay_as_heard_without_them() {
    let with = after_the_agent();
    let mut ear = ear();
    for sentence in ORDINARY {
        for seed in SEEDS {
            let samples = said(sentence, 100 + seed);
            let plain = heard(&mut ear, &samples, &Vocabulary::default());
            let typed = heard(&mut ear, &samples, &with);
            println!("said  {sentence}\nplain {plain}\ntyped {typed}");
            assert_eq!(typed, plain, "{sentence}");
        }
    }
}
