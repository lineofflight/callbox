//! The sqlite database every say record lives in:
//! `$XDG_DATA_HOME/callbox/callbox.db` (`~/.local/share/callbox/callbox.db` when
//! unset, macOS included, matching how `config.toml` follows XDG for
//! settings).
//! Its directory is mode 0700, the file 0600. Windows has no modes: both
//! take the access list of the user's profile, which they are under
//! unless `XDG_DATA_HOME` says otherwise. WAL mode lets the Stats tab
//! read it while the daemon writes, or while the daemon is not running at
//! all; a missing file means empty, never an error. `open` migrates the
//! schema to what this build expects, tracked in `PRAGMA user_version` so
//! a later build can add tables without touching what is already there.
//! The schema is the one a PSST that dictated shared the file with, so
//! its dictation tables stay, though nothing here writes to them.
//!
//! Also home to the local-time helpers every table's day boundaries use:
//! a UTC timestamp near midnight belongs to the local day it fell on
//! where the user was.

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The schema version this build expects (`PRAGMA user_version`).
const SCHEMA_VERSION: i64 = 1;

const SCHEMA_V1: &str = "
CREATE TABLE dictations (
    id       INTEGER PRIMARY KEY,
    started  INTEGER NOT NULL,
    ended    INTEGER NOT NULL,
    words    INTEGER NOT NULL,
    language TEXT NOT NULL,
    app      TEXT,
    agent    TEXT,
    text     TEXT NOT NULL
);
CREATE INDEX dictations_ended ON dictations (ended);

CREATE TABLE replies (
    id         INTEGER PRIMARY KEY,
    at         INTEGER NOT NULL,
    agent      TEXT NOT NULL,
    voice      TEXT NOT NULL,
    language   TEXT NOT NULL,
    characters INTEGER NOT NULL,
    played_ms  INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX replies_at ON replies (at);

-- Kept indefinitely: one row per local day and dimension, incremented
-- in the same transaction as the individual row it summarises, never
-- pruned. `agent` and `app` are '' rather than NULL, since a NULL in a
-- unique key never conflicts with another NULL and would defeat the
-- upsert every increment relies on.
CREATE TABLE daily_dictations (
    day        TEXT NOT NULL,
    agent      TEXT NOT NULL DEFAULT '',
    language   TEXT NOT NULL,
    app        TEXT NOT NULL DEFAULT '',
    dictations INTEGER NOT NULL DEFAULT 0,
    words      INTEGER NOT NULL DEFAULT 0,
    talking_ms INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (day, agent, language, app)
);

CREATE TABLE daily_replies (
    day        TEXT NOT NULL,
    agent      TEXT NOT NULL,
    voice      TEXT NOT NULL,
    language   TEXT NOT NULL,
    replies    INTEGER NOT NULL DEFAULT 0,
    characters INTEGER NOT NULL DEFAULT 0,
    played_ms  INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (day, agent, voice, language)
);
";

/// `callbox.db` in callbox's data directory (see `common::paths`).
pub fn path() -> Option<PathBuf> {
    Some(common::paths::db_file())
}

/// Creates the directory at `dir`, mode 0700 on Unix, if it is missing.
#[cfg(unix)]
fn ensure_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn ensure_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

/// Sets mode 0600 on `path` and its `-wal`/`-shm` siblings, when they
/// exist, on Unix; a no-op elsewhere.
#[cfg(unix)]
fn secure(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    for candidate in [
        path.to_path_buf(),
        with_suffix(path, "-wal"),
        with_suffix(path, "-shm"),
    ] {
        if candidate.exists() {
            std::fs::set_permissions(&candidate, std::fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(())
}

#[cfg(any(unix, test))]
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(not(unix))]
fn secure(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Opens (creating if needed) a private, read-write connection at `path`:
/// its directory mode 0700, the file and its `-wal`/`-shm` siblings mode
/// 0600, WAL journalling, `secure_delete` so a deleted row's bytes are
/// overwritten rather than merely unlinked, a busy timeout so a second
/// writer waits rather than fails, and the schema migrated to
/// `SCHEMA_VERSION`.
pub fn open(path: &Path) -> Result<Connection> {
    let dir = path
        .parent()
        .with_context(|| format!("{}: no directory", path.display()))?;
    ensure_dir(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let conn = Connection::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "secure_delete", "ON")?;
    secure(path).with_context(|| format!("cannot secure {}", path.display()))?;
    migrate(&conn)?;
    Ok(conn)
}

/// Forces every page still sitting in the WAL back into `callbox.db` and
/// truncates the WAL file to nothing. `secure_delete` already zeroes a
/// deleted row where it lived when it was deleted; a page written
/// earlier, before the delete, can otherwise still sit in the WAL until
/// the next checkpoint happens to run, so callers that just deleted
/// something a user asked to forget run this straight after.
pub fn checkpoint(conn: &Connection) -> Result<()> {
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
    Ok(())
}

/// Opens `path` read-only, for a reader that works whether or not the
/// daemon is running. `None` when there is nothing to read yet, or the
/// file cannot be opened: a missing database means empty, not an error.
pub fn open_read_only(path: &Path) -> Option<Connection> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()
}

/// Brings a fresh or older database up to `SCHEMA_VERSION`, tracked in
/// `PRAGMA user_version`. A step for a version below `SCHEMA_VERSION` is
/// added here as say's schema grows; each runs once, in order.
fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version < 1 {
        conn.execute_batch(SCHEMA_V1)?;
    }
    if version != SCHEMA_VERSION {
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    }
    Ok(())
}

/// Now, in whole seconds since the Unix epoch.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Local calendar fields for `at` (whole seconds since the Unix epoch):
/// year, month (1-12), day (1-31), hour, minute, second. The platform's
/// own time zone: `localtime_r` on Unix, and on Windows the zone as its
/// clocks stood at `at` (see `zoned`). UTC if Windows cannot say, and
/// where there is neither.
pub fn local(at: u64) -> (i64, u32, u32, u32, u32, u32) {
    #[cfg(unix)]
    {
        // SAFETY: `tm` is zeroed before `localtime_r` fills it from a
        // `time_t` built from `at`; no pointers escape this function.
        unsafe {
            let time = at as libc::time_t;
            let mut tm: libc::tm = std::mem::zeroed();
            libc::localtime_r(&time, &mut tm);
            (
                1900 + i64::from(tm.tm_year),
                1 + tm.tm_mon as u32,
                tm.tm_mday as u32,
                tm.tm_hour as u32,
                tm.tm_min as u32,
                tm.tm_sec as u32,
            )
        }
    }
    #[cfg(windows)]
    {
        let utc = utc(at);
        zoned(None, utc).unwrap_or(utc)
    }
    #[cfg(not(any(unix, windows)))]
    {
        utc(at)
    }
}

/// Calendar fields for `at` in UTC, as `local` gives them: what Windows
/// turns into local time, and the answer where nothing can.
#[cfg(any(not(unix), test))]
fn utc(at: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (at / 86_400) as i64;
    let secs = at % 86_400;
    let (y, m, d) = civil_from_days(days);
    (
        y,
        m,
        d,
        (secs / 3600) as u32,
        (secs % 3600 / 60) as u32,
        (secs % 60) as u32,
    )
}

/// The UTC calendar fields `utc` as the time zone `zone` had them at
/// that time, the user's own zone when `None`: Windows applies the
/// daylight saving in force then, not today's, so a day across a change
/// of clocks is the day it was. `None` if it cannot say, as for a year no
/// `SYSTEMTIME` holds.
#[cfg(windows)]
fn zoned(
    zone: Option<&windows_sys::Win32::System::Time::DYNAMIC_TIME_ZONE_INFORMATION>,
    (y, m, d, h, mi, s): (i64, u32, u32, u32, u32, u32),
) -> Option<(i64, u32, u32, u32, u32, u32)> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::Time::SystemTimeToTzSpecificLocalTimeEx;
    let zone = zone.map_or(std::ptr::null(), std::ptr::from_ref);
    let utc = SYSTEMTIME {
        wYear: u16::try_from(y).ok()?,
        wMonth: m as u16,
        wDay: d as u16,
        wHour: h as u16,
        wMinute: mi as u16,
        wSecond: s as u16,
        ..Default::default()
    };
    let mut local = SYSTEMTIME::default();
    // SAFETY: `zone` is null, which asks for the user's own, or comes
    // from a reference that outlives the call; the other two point to
    // `SYSTEMTIME`s that do, `utc` to be read and `local` written.
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(zone, &utc, &mut local) } == 0 {
        return None;
    }
    Some((
        i64::from(local.wYear),
        u32::from(local.wMonth),
        u32::from(local.wDay),
        u32::from(local.wHour),
        u32::from(local.wMinute),
        u32::from(local.wSecond),
    ))
}

/// `at`'s local calendar day, as `YYYY-MM-DD`: the key every daily
/// rollup and streak is grouped by.
pub fn day(at: u64) -> String {
    let (y, m, d, ..) = local(at);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Proleptic Gregorian (year, month, day) for `days` since 1970-01-01.
/// Howard Hinnant's `civil_from_days` (public domain); used directly
/// where there is no `localtime_r` to ask instead, and as the inverse of
/// `days_from_civil` below.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Days since 1970-01-01 for the proleptic Gregorian `(y, m, d)`. Howard
/// Hinnant's `days_from_civil` (public domain); the inverse of
/// `civil_from_days`, used to tell whether two `YYYY-MM-DD` days are
/// calendar-consecutive across a month or year end.
pub(crate) fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = u64::from(if m > 2 { m - 3 } else { m + 9 });
    let doy = (153 * mp + 2) / 5 + u64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// `day` (`YYYY-MM-DD`) shifted by `delta` calendar days, forward or
/// back, whatever the month or year does. Used to turn "last 7 days" or
/// "last 30 days" into the day a range starts on.
pub fn shift_day(day: &str, delta: i64) -> String {
    let (y, m, d) = civil_from_days(ordinal(day) + delta);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `day` (`YYYY-MM-DD`) as a linear count of days since the epoch, so
/// two days can be compared for how many calendar days apart they are,
/// not just which sorts first.
pub fn ordinal(day: &str) -> i64 {
    let parts: Vec<i64> = day.splitn(3, '-').filter_map(|p| p.parse().ok()).collect();
    let [y, m, d] = parts[..] else {
        return 0;
    };
    days_from_civil(y, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_creates_the_schema_and_records_its_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("callbox/callbox.db");
        let conn = open(&path).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        for table in ["dictations", "replies", "daily_dictations", "daily_replies"] {
            let count: i64 = conn
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, 0, "{table}");
        }
    }

    #[test]
    fn opening_twice_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("callbox.db");
        open(&path).unwrap();
        let conn = open(&path).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
    }

    #[test]
    fn journal_mode_is_wal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("callbox.db");
        let conn = open(&path).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
    }

    #[test]
    fn secure_delete_is_on() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("callbox.db");
        let conn = open(&path).unwrap();
        let on: i64 = conn
            .query_row("PRAGMA secure_delete", [], |r| r.get(0))
            .unwrap();
        assert_eq!(on, 1);
    }

    #[test]
    fn checkpoint_truncates_the_wal_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("callbox.db");
        let conn = open(&path).unwrap();
        conn.execute_batch(
            "INSERT INTO dictations (started, ended, words, language, app, agent, text) \
             VALUES (1, 2, 1, 'en', NULL, NULL, 'hi')",
        )
        .unwrap();
        checkpoint(&conn).unwrap();
        let wal_path = with_suffix(&path, "-wal");
        let len = std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0);
        assert_eq!(len, 0, "checkpointed with nothing left to replay");
    }

    #[cfg(unix)]
    #[test]
    fn the_directory_and_file_are_created_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("callbox/callbox.db");
        open(&path).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn a_missing_database_opens_read_only_as_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(open_read_only(&dir.path().join("nope.db")).is_none());
    }

    #[test]
    fn a_read_only_connection_sees_what_a_writer_committed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("callbox.db");
        let writer = open(&path).unwrap();
        writer
            .execute(
                "INSERT INTO dictations (started, ended, words, language, app, agent, text) \
                 VALUES (1, 2, 1, 'en', NULL, NULL, 'hi')",
                [],
            )
            .unwrap();
        let reader = open_read_only(&path).unwrap();
        let count: i64 = reader
            .query_row("SELECT count(*) FROM dictations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn local_reads_back_the_calendar_fields_written() {
        let at = 1_704_165_845;
        let first = local(at);
        let second = local(at);
        assert_eq!(first, second);
        let (y, m, d, h, mi, s) = first;
        assert!((1..=9999).contains(&y));
        assert!((1..=12).contains(&m));
        assert!((1..=31).contains(&d));
        assert!(h < 24);
        assert!(mi < 60);
        assert!(s < 60);
    }

    /// What Windows turns into local time.
    #[test]
    fn utc_reads_the_calendar_fields_of_known_instants() {
        assert_eq!(utc(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(utc(1_704_069_045), (2024, 1, 1, 0, 30, 45));
        assert_eq!(
            utc(1_709_251_199),
            (2024, 2, 29, 23, 59, 59),
            "a leap day's last second"
        );
        assert_eq!(utc(1_709_251_200), (2024, 3, 1, 0, 0, 0));
    }

    /// The test cannot know the zone, only that Windows answered, and
    /// with a time some quarter hours from UTC, no further than any zone
    /// is.
    #[cfg(windows)]
    #[test]
    fn windows_gives_local_time_in_a_zone_some_quarter_hours_from_utc() {
        let seconds = |(y, m, d, h, mi, s): (i64, u32, u32, u32, u32, u32)| {
            days_from_civil(y, m, d) * 86_400 + i64::from(h * 3600 + mi * 60 + s)
        };
        // A winter and a summer, either side of a change of clocks.
        for at in [1_704_069_045, 1_720_000_000, now()] {
            assert_eq!(zoned(None, utc(at)), Some(local(at)), "{at}");
            let offset = seconds(local(at)) - seconds(utc(at));
            assert!(offset.abs() <= 14 * 3600 && offset % 900 == 0, "{offset}");
        }
    }

    /// In Eastern time, which every Windows knows: 5 hours behind UTC in
    /// winter and 4 in summer, whichever of the two today is.
    #[cfg(windows)]
    #[test]
    fn windows_applies_the_daylight_saving_in_force_at_the_time() {
        use windows_sys::Win32::System::Time::{
            DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation,
        };
        let name: Vec<u16> = "Eastern Standard Time".encode_utf16().collect();
        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        let mut index = 0;
        loop {
            // SAFETY: `zone` is valid for the write of one such structure.
            let status = unsafe { EnumDynamicTimeZoneInformation(index, &mut zone) };
            assert_eq!(status, 0, "no Eastern time among {index} zones");
            let key = &zone.TimeZoneKeyName;
            if key.starts_with(&name) && key[name.len()] == 0 {
                break;
            }
            index += 1;
        }
        assert_eq!(
            zoned(Some(&zone), utc(1_704_069_045)),
            Some((2023, 12, 31, 19, 30, 45)),
            "winter: still the day before"
        );
        assert_eq!(
            zoned(Some(&zone), utc(1_720_000_000)),
            Some((2024, 7, 3, 5, 46, 40)),
            "summer"
        );
    }

    #[test]
    fn civil_from_days_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29), "a leap day");
        assert_eq!(civil_from_days(19_708), (2023, 12, 17));
    }

    #[test]
    fn days_from_civil_is_civil_from_days_inverse() {
        for days in [-1, 0, 1, 19_723, 19_797, 40_000] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days, "{y:04}-{m:02}-{d:02}");
        }
    }

    #[test]
    fn a_day_later_crosses_month_year_and_leap_day() {
        assert_eq!(shift_day("2024-01-31", 1), "2024-02-01");
        assert_eq!(shift_day("2023-12-31", 1), "2024-01-01");
        assert_eq!(shift_day("2024-02-28", 1), "2024-02-29", "a leap year");
        assert_eq!(shift_day("2023-02-28", 1), "2023-03-01", "not a leap year");
    }

    #[test]
    fn shift_day_moves_forward_or_back_across_a_year_end() {
        assert_eq!(shift_day("2024-01-10", 0), "2024-01-10");
        assert_eq!(shift_day("2024-01-10", -6), "2024-01-04");
        assert_eq!(shift_day("2024-01-01", -1), "2023-12-31");
    }

    #[test]
    fn ordinal_orders_and_spaces_days_by_calendar_distance() {
        assert_eq!(ordinal("2024-01-31") + 1, ordinal("2024-02-01"));
        assert_eq!(ordinal("2023-12-31") + 1, ordinal("2024-01-01"));
        assert!(ordinal("2024-03-01") - ordinal("2024-01-01") > 28);
    }
}
