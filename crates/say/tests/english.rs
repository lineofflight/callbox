//! English through Pocket, heard back by listen's Parakeet v3.

mod common;

use common::sentences::{SENTENCES, read};
use common::{Held, assert_held, round_trip, wer};
use say::language::Language;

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

/// The rates last measured through Core ML, and first through ONNX on
/// Linux, the mean of two runs each. Most of what is missed: "Done. The
/// tests pass." heard as passed, docs as docks, cache as cash, a The that
/// starts a sentence dropped, Kubernetes 1.31 read as one point thirty
/// one, which the reader says digit by digit, and a percent sign dropped;
/// through ONNX also build heard as bill.
const MAIN: Held = Held {
    coreml: 0.020624999999999998,
    onnx: 0.01583333333333333,
};
const HARD_NOW: Held = Held {
    coreml: 0.0325,
    onnx: 0.03159722222222222,
};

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

/// say reads README as "reed me", which the ear writes as one word or two.
#[test]
fn readme_counts_as_it_is_said() {
    let wer = |said, heard| wer(said, heard, read);
    assert_eq!(wer("to the README and", "to the read me and"), 0.0);
    assert_eq!(wer("to the README and", "to the Readme and"), 0.0);
    assert_eq!(wer("both READMEs agree", "both read mes agree"), 0.0);
    assert!(wer("to the README and", "to the red me and") > 0.0);
}

#[test]
#[ignore = "needs the Pocket packs and listen's model"]
fn english_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::English, "en", &SENTENCES, read);
    let hard = round_trip(Language::English, "en_hard", &HARD, read);
    assert_held(Language::English, main, MAIN);
    assert_held(Language::English, hard, HARD_NOW);
}
