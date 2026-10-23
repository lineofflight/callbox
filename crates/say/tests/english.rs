//! English through Pocket, heard back by listen's Parakeet v3.

mod common;

use common::{Held, assert_no_worse, measuring, round_trip_in, wer};
use regex::Regex;
use say::language::Language;
use say::tts::numbers::english::normalize;
use say::voices::Voice;
use std::sync::LazyLock;

/// As an agent speaks: counts, durations, a date, a race and a lock, and a
/// dry aside; the bake-off's 5 first.
const SENTENCES: [&str; 10] = [
    "Done. The tests pass.",
    "The suite now runs in 42 seconds, down from 3 minutes, and the last release went out on March 3, 2026.",
    "I've pushed the fix to the README and bumped Kubernetes to 1.31.",
    "The failure was a race between the two listeners, not the parser. I've put a lock around the socket, and the test that caught it now passes fifty runs in a row.",
    "Well, that's one way to find out the config file was empty.",
    "I've updated the API client, and the JSON parser now handles empty arrays.",
    "The nginx config was sending every request to the old server, so I've pointed it at the new one.",
    "There are 3 open pull requests, and the oldest one has been waiting for 12 days.",
    "The build took 14 minutes, so I've split the integration tests across 4 runners.",
    "I've bumped the timeout to 30 seconds, and the flaky test hasn't failed since.",
];

/// Versions, paths as a person says them, acronyms, numbers with units,
/// and a question.
const HARD: [&str; 10] = [
    "I've upgraded Node from 18.2 to 20.5, and nothing else had to change.",
    "Version 2.7 of the SDK drops the old auth flow, so we'll need to migrate.",
    "The settings live in the config folder, in the file next to the main script.",
    "I've moved the helpers out of the source folder and into a new utils folder.",
    "The SSH key on the CI server had expired, so every deploy failed.",
    "The URL in the README still pointed at the old docs, so I've fixed it.",
    "The image is down to 500 megabytes, and it now starts in 2 seconds.",
    "Memory peaked at 6 gigabytes, and the CPU sat at 80% for an hour.",
    "The cache hit rate went from 60% to 95% after the fix.",
    "Do you want me to roll back the migration, or leave it until tomorrow?",
];

/// The rates first measured through Core ML, the mean of two runs; Task 8
/// fills in ONNX. Most of what is missed: README, "Done. The tests pass."
/// heard as passed, Kubernetes 1.31 read as one point thirty one, which
/// the reader says digit by digit, and a percent sign dropped.
const MAIN: Held = Held {
    coreml: 0.03,
    onnx: f64::NAN,
};
const HARD_NOW: Held = Held {
    coreml: 0.035625,
    onnx: f64::NAN,
};

/// A month, a day and a year of this century.
static DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(January|February|March|April|May|June|July|August|September|October|November|December) ([0-9]{1,2}), (20)([1-9][0-9])\b",
    )
    .unwrap()
});

/// Per cent, as the ear spells percent at times.
static PER_CENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bper cent\b").unwrap());

/// Numbers as English says them: say's reader, but for a date, whose day
/// is said as an ordinal and whose year in pairs, as Pocket says them.
fn read(text: &str) -> String {
    let text = PER_CENT.replace_all(text, "percent");
    normalize(&DATE.replace_all(&text, "$1 ${2}th, $3 $4"))
}

/// The voice measured: English's, or the one `VOICE` names, as the default
/// was picked; another voice's rates are printed, not held.
fn voice() -> &'static Voice {
    match std::env::var("VOICE") {
        Ok(id) => say::voices::find(&id).unwrap_or_else(|| panic!("{id} is not a voice")),
        Err(_) => measuring(Language::English),
    }
}

#[test]
fn numbers_count_as_the_speech_says_them() {
    let wer = |said, heard| wer(said, heard, read);
    assert_eq!(wer("runs in 42 seconds", "runs in forty two seconds"), 0.0);
    assert_eq!(
        wer(
            "went out on March 3, 2026.",
            "went out on march third, twenty twenty six"
        ),
        0.0
    );
    assert_eq!(wer("Kubernetes 1.31", "Kubernetes 1.31."), 0.0);
    assert_eq!(wer("at 80% for", "at eighty percent for"), 0.0);
    assert_eq!(
        wer("from 60% to 95%", "from sixty per cent to 95 Per Cent"),
        0.0
    );
    assert_eq!(wer("a b c d", "a x c d"), 0.25);
    assert_eq!(wer("a b c d", "a c d"), 0.25);
    assert_eq!(wer("a b", "a b c d"), 1.0);
}

#[test]
#[ignore = "needs the Pocket packs and listen's model"]
fn english_round_trips_no_worse_than_measured() {
    let voice = voice();
    let main = round_trip_in(voice, Language::English, "en", &SENTENCES, read);
    let hard = round_trip_in(voice, Language::English, "en_hard", &HARD, read);
    if voice != measuring(Language::English) {
        eprintln!("{}: not held", voice.id);
        return;
    }
    assert_no_worse(main, MAIN);
    assert_no_worse(hard, HARD_NOW);
}
