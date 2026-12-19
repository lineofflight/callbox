//! English as an agent speaks it, and how its numbers are read: what
//! English's round trip measures, and a clone's beside Kyutai's state.

use super::numbers::english::normalize;
use regex::Regex;
use std::sync::LazyLock;

/// As an agent speaks: counts, durations, a date, a race and a lock, and a
/// dry aside; the bake-off's 5 first.
pub const SENTENCES: [&str; 10] = [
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

/// A month, a day and a year of this century.
static DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(January|February|March|April|May|June|July|August|September|October|November|December) ([0-9]{1,2}), (20)([1-9][0-9])\b",
    )
    .unwrap()
});

/// Per cent, as the ear spells percent at times.
static PER_CENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bper cent\b").unwrap());

/// README as say says it, which the ear spells as two words at times.
static READ_ME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bread me(s?)\b").unwrap());

/// Numbers as English says them: say's reader, but for a date, whose day
/// is said as an ordinal and whose year in pairs, as Pocket says them.
/// README is one word however the ear spells it.
pub fn read(text: &str) -> String {
    let text = PER_CENT.replace_all(text, "percent");
    let text = READ_ME.replace_all(&text, "readme$1");
    normalize(&DATE.replace_all(&text, "$1 ${2}th, $3 $4"))
}
