//! Agents' speech muted until unmuted, or for a while. In memory only, so
//! a restart unmutes.

use anyhow::{Result, bail};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

#[derive(Default)]
pub struct Mute(Mutex<State>);

#[derive(Default, Clone, Copy)]
enum State {
    #[default]
    Off,
    On,
    /// Wall-clock, not `Instant`: `Instant` is uptime on macOS, so a
    /// timed mute held over a closed lid would outlast the span asked
    /// for.
    Until(SystemTime),
}

impl Mute {
    /// Mutes until `clear`, or for `span` when given.
    pub fn set(&self, span: Option<Duration>) {
        self.set_at(span, SystemTime::now());
    }

    fn set_at(&self, span: Option<Duration>, now: SystemTime) {
        *self.state() = match span {
            Some(span) => State::Until(now + span),
            None => State::On,
        };
    }

    pub fn clear(&self) {
        *self.state() = State::Off;
    }

    pub fn is_on(&self) -> bool {
        self.is_on_at(SystemTime::now())
    }

    fn is_on_at(&self, now: SystemTime) -> bool {
        match *self.state() {
            State::Off => false,
            State::On => true,
            State::Until(end) => now < end,
        }
    }

    /// How long a timed mute has left; `None` when off, untimed, or
    /// already past.
    pub fn left(&self) -> Option<Duration> {
        self.left_at(SystemTime::now())
    }

    fn left_at(&self, now: SystemTime) -> Option<Duration> {
        match *self.state() {
            State::Until(end) if now < end => end.duration_since(now).ok(),
            _ => None,
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A span such as `90s`, `30m`, `1h` or `1h30m`.
pub fn parse(text: &str) -> Result<Duration> {
    let usage = || anyhow::anyhow!("{text:?} is not a duration; try 30m, 1h or 1h30m");
    let mut secs = 0u64;
    let mut digits = String::new();
    for c in text.trim().chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let unit = match c {
            's' => 1,
            'm' => 60,
            'h' => 3600,
            _ => return Err(usage()),
        };
        let n: u64 = digits.parse().map_err(|_| usage())?;
        secs = n
            .checked_mul(unit)
            .and_then(|s| secs.checked_add(s))
            .ok_or_else(usage)?;
        digits.clear();
    }
    if !digits.is_empty() || secs == 0 {
        bail!(usage());
    }
    Ok(Duration::from_secs(secs))
}

/// `span` in words, as in "1 hour 30 minutes".
pub fn words(span: Duration) -> String {
    let secs = span.as_secs();
    let parts = [
        (secs / 3600, "hour"),
        (secs % 3600 / 60, "minute"),
        (secs % 60, "second"),
    ];
    let words: Vec<String> = parts
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, unit)| format!("{n} {unit}{}", if *n == 1 { "" } else { "s" }))
        .collect();
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untimed_lasts_until_cleared() {
        let (mute, now) = (Mute::default(), SystemTime::now());
        assert!(!mute.is_on_at(now));
        mute.set_at(None, now);
        assert!(mute.is_on_at(now + Duration::from_secs(86_400)));
        assert_eq!(mute.left_at(now), None);
        mute.clear();
        assert!(!mute.is_on_at(now));
    }

    #[test]
    fn timed_ends_by_itself() {
        let (mute, now) = (Mute::default(), SystemTime::now());
        mute.set_at(Some(Duration::from_secs(60)), now);
        assert!(mute.is_on_at(now + Duration::from_secs(59)));
        assert_eq!(
            mute.left_at(now + Duration::from_secs(20)),
            Some(Duration::from_secs(40))
        );
        assert!(!mute.is_on_at(now + Duration::from_secs(60)));
        assert_eq!(mute.left_at(now + Duration::from_secs(60)), None);
    }

    #[test]
    fn muting_again_replaces_the_span() {
        let (mute, now) = (Mute::default(), SystemTime::now());
        mute.set_at(Some(Duration::from_secs(60)), now);
        mute.set_at(None, now);
        assert!(mute.is_on_at(now + Duration::from_secs(120)));
        mute.set_at(Some(Duration::from_secs(10)), now);
        assert!(!mute.is_on_at(now + Duration::from_secs(10)));
    }

    #[test]
    fn parses_spans() {
        assert_eq!(parse("90s").unwrap(), Duration::from_secs(90));
        assert_eq!(parse("30m").unwrap(), Duration::from_secs(1800));
        assert_eq!(parse("1h").unwrap(), Duration::from_secs(3600));
        assert_eq!(parse("1h30m").unwrap(), Duration::from_secs(5400));
        assert_eq!(parse(" 2h ").unwrap(), Duration::from_secs(7200));
    }

    #[test]
    fn rejects_what_is_not_a_span() {
        for text in [
            "",
            "30",
            "m",
            "0m",
            "1d",
            "1.5h",
            "-1h",
            "h1",
            "99999999999999999999h",
        ] {
            let err = parse(text).unwrap_err().to_string();
            assert!(err.contains("try 30m, 1h or 1h30m"), "{text:?}: {err}");
        }
    }

    #[test]
    fn says_spans_in_words() {
        assert_eq!(words(Duration::from_secs(1800)), "30 minutes");
        assert_eq!(words(Duration::from_secs(3600)), "1 hour");
        assert_eq!(words(Duration::from_secs(5460)), "1 hour 31 minutes");
        assert_eq!(words(Duration::from_secs(61)), "1 minute 1 second");
    }
}
