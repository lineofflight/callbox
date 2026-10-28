//! Agents' speech muted until unmuted, for a span, or until a time of
//! day. The user's mute is kept in a file, so voice restarting leaves it
//! as it was; a hold's lives in memory alone.

use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DAY: i64 = 86_400;

#[derive(Default)]
pub struct Mute {
    state: Mutex<State>,
    /// Where it is kept, if anywhere.
    file: Option<PathBuf>,
}

/// Wall-clock, not `Instant`: `Instant` is uptime on macOS, so a timed
/// mute held over a closed lid would outlast the span asked for, and one
/// until 7:00 would end hours late.
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    #[default]
    Off,
    On,
    /// After a span.
    Until(SystemTime),
    /// At a time of day, as `voice mute 7:00` names one.
    At(SystemTime),
}

impl Mute {
    /// The mute kept in `file`, off when there is none or it cannot be
    /// read; and kept there from now on.
    pub fn kept(file: PathBuf) -> Mute {
        Mute {
            state: Mutex::new(load(&file)),
            file: Some(file),
        }
    }

    /// Mutes until `clear`, or for `span` when given.
    pub fn set(&self, span: Option<Duration>) {
        self.set_at(span, SystemTime::now());
    }

    fn set_at(&self, span: Option<Duration>, now: SystemTime) {
        // A span past the end of time is as good as none.
        let end = span.and_then(|span| now.checked_add(span));
        self.put(end.map_or(State::On, State::Until));
    }

    /// Mutes until `end`, the time of day it was asked to end at.
    pub fn set_until(&self, end: SystemTime) {
        self.put(State::At(end));
    }

    pub fn clear(&self) {
        self.put(State::Off);
    }

    fn put(&self, state: State) {
        let mut current = self.state();
        *current = state;
        if let Some(file) = &self.file {
            keep(file, state);
        }
    }

    pub fn is_on(&self) -> bool {
        self.is_on_at(SystemTime::now())
    }

    fn is_on_at(&self, now: SystemTime) -> bool {
        match *self.state() {
            State::Off => false,
            State::On => true,
            State::Until(end) | State::At(end) => now < end,
        }
    }

    /// How long a timed mute has left; `None` when off, untimed, or
    /// already past.
    pub fn left(&self) -> Option<Duration> {
        self.left_at(SystemTime::now())
    }

    fn left_at(&self, now: SystemTime) -> Option<Duration> {
        match *self.state() {
            State::Until(end) | State::At(end) if now < end => end.duration_since(now).ok(),
            _ => None,
        }
    }

    /// When a mute until a time of day ends; `None` for any other, or one
    /// already past.
    pub fn until(&self) -> Option<SystemTime> {
        self.until_at(SystemTime::now())
    }

    fn until_at(&self, now: SystemTime) -> Option<SystemTime> {
        match *self.state() {
            State::At(end) if now < end => Some(end),
            _ => None,
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where the user's mute is kept, beside `parts.toml`.
pub fn file() -> PathBuf {
    common::paths::data_dir().join("mute.json")
}

/// The mute kept in `file`: off when there is none, and when it cannot
/// be read, which is logged. One that has ended reads as off, as it would
/// have been.
fn load(file: &Path) -> State {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return State::Off,
        Err(e) => {
            tracing::warn!("cannot read {}: {e}; not muted", file.display());
            return State::Off;
        }
    };
    serde_json::from_str(&text).unwrap_or_else(|e| {
        tracing::warn!("{} is not valid: {e}; not muted", file.display());
        State::Off
    })
}

/// Keeps `state` in `file`, written beside it and put in its place, so a
/// crash never leaves half of one; off, removes it. Logged when it
/// cannot, and muted all the same until voice ends.
fn keep(file: &Path, state: State) {
    let kept = match state {
        State::Off => match std::fs::remove_file(file) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
        state => write(file, state),
    };
    if let Err(e) = kept {
        tracing::warn!("cannot keep the mute in {}: {e}", file.display());
    }
}

fn write(file: &Path, state: State) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let written = file.with_extension("json.part");
    std::fs::write(&written, serde_json::to_string(&state)?)?;
    std::fs::rename(&written, file)
}

/// When a mute `voice mute` asks for ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// After a span.
    After(Duration),
    /// The next time the clock reads this.
    At(Time),
}

/// A time of day, on the 24-hour clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Time {
    pub hour: u32,
    pub minute: u32,
}

impl Time {
    fn secs(self) -> i64 {
        i64::from(self.hour * 3600 + self.minute * 60)
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

impl fmt::Display for Ending {
    /// As `voice mute` takes it, the same however it was typed: `1h30m`
    /// for `90m`, `07:00` for `7am`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ending::After(span) => {
                let secs = span.as_secs();
                for (n, unit) in [
                    (secs / 3600, 'h'),
                    (secs % 3600 / 60, 'm'),
                    (secs % 60, 's'),
                ] {
                    if n > 0 {
                        write!(f, "{n}{unit}")?;
                    }
                }
                Ok(())
            }
            Ending::At(time) => time.fmt(f),
        }
    }
}

impl Ending {
    /// As the menu bar's Mute lists it: "30 minutes", "Until 7:00".
    pub fn title(self) -> String {
        match self {
            Ending::After(span) => words(span),
            Ending::At(Time { hour, minute }) => format!("Until {hour}:{minute:02}"),
        }
    }
}

/// How many mutes are remembered.
const RECENT: usize = 5;

/// Where the last mutes asked for are remembered, beside the mute.
pub fn recent_file() -> PathBuf {
    common::paths::data_dir().join("mutes.json")
}

/// The mutes remembered in `file`, newest first: none when there is no
/// file or it cannot be read, and one that cannot be read is skipped.
pub fn recent(file: &Path) -> Vec<Ending> {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    let written: Vec<String> = serde_json::from_str(&text).unwrap_or_default();
    written.iter().filter_map(|w| parse(w).ok()).collect()
}

/// Remembers `ending` in `file`, first, once, among the last 5; logged
/// when it cannot be.
pub fn remember(file: &Path, ending: Ending) {
    let mut endings = recent(file);
    endings.retain(|e| *e != ending);
    endings.insert(0, ending);
    endings.truncate(RECENT);
    let written: Vec<String> = endings.iter().map(Ending::to_string).collect();
    let kept = serde_json::to_string(&written)
        .map_err(std::io::Error::other)
        .and_then(|json| {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(file, json)
        });
    if let Err(e) = kept {
        tracing::warn!("cannot remember the mute in {}: {e}", file.display());
    }
}

/// What `voice mute` takes: a span, such as `30m` or `1h30m`, or a time
/// of day, such as `7:00` or `7pm`.
pub fn parse(text: &str) -> Result<Ending> {
    let trimmed = text.trim();
    time(trimmed)
        .map(Ending::At)
        .or_else(|| span(trimmed).map(Ending::After))
        .ok_or_else(|| anyhow!("{text:?} is neither a span nor a time; try 30m, 1h30m or 7:00"))
}

/// A span such as `90s`, `30m`, `1h` or `1h30m`.
fn span(text: &str) -> Option<Duration> {
    let mut secs = 0u64;
    let mut digits = String::new();
    for c in text.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let unit = match c {
            's' => 1,
            'm' => 60,
            'h' => 3600,
            _ => return None,
        };
        let n: u64 = digits.parse().ok()?;
        secs = n.checked_mul(unit).and_then(|s| secs.checked_add(s))?;
        digits.clear();
    }
    (digits.is_empty() && secs > 0).then(|| Duration::from_secs(secs))
}

/// A time of day: `7:00` or `19:30` on the 24-hour clock, `7am` or
/// `7:30pm` on the 12-hour one.
fn time(text: &str) -> Option<Time> {
    let text = text.to_ascii_lowercase();
    let (clock, pm) = match (text.strip_suffix("am"), text.strip_suffix("pm")) {
        (Some(clock), _) => (clock, Some(false)),
        (_, Some(clock)) => (clock, Some(true)),
        _ => (text.as_str(), None),
    };
    let (hour, minute) = match clock.split_once(':') {
        Some((hour, minute)) if minute.len() == 2 => (hour, minute),
        None if pm.is_some() => (clock, "00"),
        _ => return None,
    };
    let (hour, minute) = (number(hour)?, number(minute)?);
    let hour = match pm {
        None => hour,
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some(pm) => hour % 12 + if pm { 12 } else { 0 },
    };
    (hour < 24 && minute < 60).then_some(Time { hour, minute })
}

/// One or two digits as a number; no sign.
fn number(digits: &str) -> Option<u32> {
    let digital = (1..=2).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    digital.then(|| digits.parse().ok())?
}

/// When the local clock next reads `time`: later today, else tomorrow.
pub fn next(time: Time) -> SystemTime {
    let next = next_in(time, secs(SystemTime::now()), local_offset);
    UNIX_EPOCH + Duration::from_secs(next.max(0) as u64)
}

/// `end` as the local clock reads it, as in `07:00`.
pub fn clock(end: SystemTime) -> String {
    clock_in(secs(end), local_offset)
}

/// The first second after `now` at which a clock `offset` seconds east of
/// UTC reads `time`, all in seconds since 1970: later today, else
/// tomorrow. A time the clock skips as it springs forward is not read
/// that day; of one it reads twice as it falls back, the first comes
/// first.
fn next_in(time: Time, now: i64, offset: impl Fn(i64) -> i64) -> i64 {
    let today = (now + offset(now)).div_euclid(DAY);
    let mut next = None;
    for day in today..today + 3 {
        let reads = day * DAY + time.secs();
        // The offsets on either side of a change of clocks that day.
        for before_or_after in [offset(reads - DAY), offset(reads + DAY)] {
            let at = reads - before_or_after;
            if at > now && at + offset(at) == reads && next.is_none_or(|next| at < next) {
                next = Some(at);
            }
        }
    }
    next.unwrap_or(now + DAY)
}

/// `at`, in seconds since 1970, as a clock `offset` seconds east of UTC
/// reads it.
fn clock_in(at: i64, offset: impl Fn(i64) -> i64) -> String {
    let secs = (at + offset(at)).rem_euclid(DAY);
    let (hour, minute) = ((secs / 3600) as u32, (secs % 3600 / 60) as u32);
    Time { hour, minute }.to_string()
}

/// The local zone's offset from UTC at `at`, in seconds east, as its
/// clocks stood then.
fn local_offset(at: i64) -> i64 {
    let (y, m, d, hour, minute, second) = crate::db::local(at.max(0) as u64);
    let reads = crate::db::days_from_civil(y, m, d) * DAY;
    reads + i64::from(hour * 3600 + minute * 60 + second) - at
}

/// `at` in whole seconds since 1970.
fn secs(at: SystemTime) -> i64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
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
    fn a_span_past_the_end_of_time_lasts_until_cleared() {
        let (mute, now) = (Mute::default(), SystemTime::now());
        mute.set_at(Some(Duration::from_secs(u64::MAX)), now);
        assert!(mute.is_on_at(now + Duration::from_secs(86_400)));
        assert_eq!(mute.left_at(now), None);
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
        let after = |secs| Ending::After(Duration::from_secs(secs));
        assert_eq!(parse("90s").unwrap(), after(90));
        assert_eq!(parse("30m").unwrap(), after(1800));
        assert_eq!(parse("1h").unwrap(), after(3600));
        assert_eq!(parse("1h30m").unwrap(), after(5400));
        assert_eq!(parse(" 2h ").unwrap(), after(7200));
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
            assert!(err.contains("try 30m, 1h30m or 7:00"), "{text:?}: {err}");
        }
    }

    #[test]
    fn parses_times_of_day_and_spans_alike() {
        let at = |hour, minute| Ending::At(Time { hour, minute });
        for (text, ending) in [
            ("7:00", at(7, 0)),
            ("07:00", at(7, 0)),
            ("0:00", at(0, 0)),
            ("23:59", at(23, 59)),
            ("7am", at(7, 0)),
            ("7AM", at(7, 0)),
            ("12am", at(0, 0)),
            ("12pm", at(12, 0)),
            ("7:30pm", at(19, 30)),
            ("11:59pm", at(23, 59)),
            (" 7:00 ", at(7, 0)),
            ("30m", Ending::After(Duration::from_secs(1800))),
            ("1h30m", Ending::After(Duration::from_secs(5400))),
        ] {
            assert_eq!(parse(text).unwrap(), ending, "{text:?}");
        }
    }

    #[test]
    fn rejects_what_is_neither_a_span_nor_a_time() {
        for text in [
            "24:00", "7:60", "7:0", "7:000", "7", ":30", "7:", "+7:00", "7:+5", "13pm", "0am",
            "7 am", "7:30xm", "am", "soon",
        ] {
            let err = parse(text).unwrap_err().to_string();
            assert!(err.contains("try 30m, 1h30m or 7:00"), "{text:?}: {err}");
        }
    }

    #[test]
    fn a_time_shows_on_the_24_hour_clock() {
        assert_eq!(Time { hour: 7, minute: 0 }.to_string(), "07:00");
        assert_eq!(
            Time {
                hour: 19,
                minute: 5
            }
            .to_string(),
            "19:05"
        );
    }

    /// Seconds since 1970 at `hour:minute` UTC on the day given.
    fn utc(y: i64, m: u32, d: u32, hour: i64, minute: i64) -> i64 {
        crate::db::days_from_civil(y, m, d) * DAY + hour * 3600 + minute * 60
    }

    const fn time(hour: u32, minute: u32) -> Time {
        Time { hour, minute }
    }

    #[test]
    fn a_time_still_to_come_today_is_today() {
        let cet = |_| 3600;
        let now = utc(2026, 10, 27, 21, 5);
        assert_eq!(next_in(time(23, 30), now, cet), utc(2026, 10, 27, 22, 30));
    }

    #[test]
    fn a_time_gone_by_today_is_tomorrow() {
        let cet = |_| 3600;
        let now = utc(2026, 10, 27, 21, 5);
        assert_eq!(next_in(time(7, 0), now, cet), utc(2026, 10, 28, 6, 0));
        let seven = utc(2026, 10, 28, 6, 0);
        assert_eq!(
            next_in(time(7, 0), seven, cet),
            utc(2026, 10, 29, 6, 0),
            "the time it is now"
        );
    }

    #[test]
    fn the_day_is_the_zone_s_not_utc_s() {
        let est = |_| -5 * 3600;
        // 21:00 on the 27th in New York, 02:00 on the 28th in UTC.
        let now = utc(2026, 10, 28, 2, 0);
        assert_eq!(next_in(time(23, 0), now, est), utc(2026, 10, 28, 4, 0));
        assert_eq!(next_in(time(7, 0), now, est), utc(2026, 10, 28, 12, 0));
        let ist = |_| 5 * 3600 + 1800;
        // 01:00 on the 28th in Delhi, 19:30 on the 27th in UTC.
        let now = utc(2026, 10, 27, 19, 30);
        assert_eq!(next_in(time(7, 0), now, ist), utc(2026, 10, 28, 1, 30));
    }

    #[test]
    fn falling_back_reads_a_time_twice_and_the_first_comes_first() {
        // Berlin: 03:00 summer time is 02:00 winter time at 01:00 UTC.
        let change = utc(2026, 10, 25, 1, 0);
        let berlin = move |at| if at < change { 7200 } else { 3600 };
        let evening = utc(2026, 10, 24, 20, 0);
        assert_eq!(
            next_in(time(7, 0), evening, berlin),
            utc(2026, 10, 25, 6, 0)
        );
        assert_eq!(
            next_in(time(2, 30), evening, berlin),
            utc(2026, 10, 25, 0, 30)
        );
        let between = utc(2026, 10, 25, 0, 45);
        assert_eq!(
            next_in(time(2, 30), between, berlin),
            utc(2026, 10, 25, 1, 30),
            "read again within the hour that repeats"
        );
    }

    #[test]
    fn springing_forward_skips_a_time_until_the_next_day() {
        // Berlin: 02:00 winter time is 03:00 summer time at 01:00 UTC.
        let change = utc(2026, 3, 29, 1, 0);
        let berlin = move |at| if at < change { 3600 } else { 7200 };
        let evening = utc(2026, 3, 28, 21, 0);
        assert_eq!(next_in(time(7, 0), evening, berlin), utc(2026, 3, 29, 5, 0));
        assert_eq!(
            next_in(time(2, 30), evening, berlin),
            utc(2026, 3, 30, 0, 30),
            "no 02:30 on the 29th"
        );
    }

    #[test]
    fn an_end_shows_as_its_zone_s_clock_reads_it() {
        let end = utc(2026, 10, 28, 6, 0);
        assert_eq!(clock_in(end, |_| 3600), "07:00");
        assert_eq!(clock_in(end, |_| -5 * 3600), "01:00");
        assert_eq!(clock_in(end, |_| 5 * 3600 + 1800), "11:30");
    }

    #[test]
    fn a_mute_until_a_time_says_when_it_ends() {
        let (mute, now) = (Mute::default(), SystemTime::now());
        let end = now + Duration::from_secs(3600);
        mute.set_until(end);
        assert!(mute.is_on_at(now));
        assert_eq!(mute.until_at(now), Some(end));
        assert_eq!(mute.left_at(now), Some(Duration::from_secs(3600)));
        assert!(!mute.is_on_at(end));
        assert_eq!(mute.until_at(end), None);

        mute.set_at(Some(Duration::from_secs(60)), now);
        assert_eq!(mute.until_at(now), None, "a span's end is not a time named");
    }

    #[test]
    fn a_kept_mute_outlasts_its_process() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("share/voice/mute.json");
        let now = SystemTime::now();
        let end = now + Duration::from_secs(3600);

        Mute::kept(file.clone()).set_until(end);
        let again = Mute::kept(file.clone());
        assert!(again.is_on_at(now));
        assert_eq!(again.until_at(now), Some(end));

        again.set_at(Some(Duration::from_secs(60)), now);
        let again = Mute::kept(file.clone());
        assert_eq!(again.left_at(now), Some(Duration::from_secs(60)));

        again.set(None);
        let again = Mute::kept(file.clone());
        assert!(again.is_on_at(now + Duration::from_secs(86_400)));

        again.clear();
        assert!(!file.exists(), "unmuting clears it");
        assert!(!Mute::kept(file.clone()).is_on_at(now));
        let names: Vec<_> = std::fs::read_dir(file.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(names.is_empty(), "nothing left beside it: {names:?}");
    }

    #[test]
    fn a_kept_mute_that_has_ended_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mute.json");
        let now = SystemTime::now();
        Mute::kept(file.clone()).set_until(now + Duration::from_secs(60));
        let after = now + Duration::from_secs(61);
        let again = Mute::kept(file);
        assert!(!again.is_on_at(after));
        assert_eq!(again.until_at(after), None);
        assert_eq!(again.left_at(after), None);
    }

    #[test]
    fn a_kept_mute_that_cannot_be_read_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mute.json");
        std::fs::write(&file, "not json").unwrap();
        assert!(!Mute::kept(file).is_on());
    }

    #[test]
    fn says_spans_in_words() {
        assert_eq!(words(Duration::from_secs(1800)), "30 minutes");
        assert_eq!(words(Duration::from_secs(3600)), "1 hour");
        assert_eq!(words(Duration::from_secs(5460)), "1 hour 31 minutes");
        assert_eq!(words(Duration::from_secs(61)), "1 minute 1 second");
    }

    #[test]
    fn an_ending_is_written_as_voice_mute_takes_it_and_titled_as_the_menu_says_it() {
        let after = |secs| Ending::After(Duration::from_secs(secs));
        let at = |hour, minute| Ending::At(Time { hour, minute });
        for (ending, written, title) in [
            (after(1800), "30m", "30 minutes"),
            (after(3600), "1h", "1 hour"),
            (after(5400), "1h30m", "1 hour 30 minutes"),
            (after(90), "1m30s", "1 minute 30 seconds"),
            (at(7, 0), "07:00", "Until 7:00"),
            (at(18, 30), "18:30", "Until 18:30"),
        ] {
            assert_eq!(ending.to_string(), written);
            assert_eq!(parse(written).unwrap(), ending, "{written:?} reads back");
            assert_eq!(ending.title(), title);
        }
    }

    #[test]
    fn the_last_5_mutes_are_remembered_newest_first_each_once() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mutes.json");
        assert!(recent(&file).is_empty(), "none before any");
        for text in ["30m", "1h", "45m", "18:30", "2h", "1h", "90m", "7:00"] {
            remember(&file, parse(text).unwrap());
        }
        let written: Vec<String> = recent(&file).iter().map(Ending::to_string).collect();
        assert_eq!(written, ["07:00", "1h30m", "1h", "2h", "18:30"]);
    }

    #[test]
    fn remembered_mutes_that_cannot_be_read_are_none() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mutes.json");
        std::fs::write(&file, "not json").unwrap();
        assert!(recent(&file).is_empty());
        std::fs::write(&file, r#"["30m", "soon", "7:00"]"#).unwrap();
        let written: Vec<String> = recent(&file).iter().map(Ending::to_string).collect();
        assert_eq!(written, ["30m", "07:00"], "what can't be read is skipped");
        remember(&file, parse("1h").unwrap());
        let written: Vec<String> = recent(&file).iter().map(Ending::to_string).collect();
        assert_eq!(written, ["1h", "30m", "07:00"]);
    }
}
