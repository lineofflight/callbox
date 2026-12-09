//! Where callbox logs and what gets through. The daemon the service
//! manager runs writes daily rotating files, `callbox.log` in
//! `common::paths::log_dir()`, seven kept, both parts in one, each line
//! naming its crate; everything else writes to stderr. On Windows either
//! goes through a queue, since a console holds whoever writes to it for
//! as long as text is selected in it.

use anyhow::Context;
use std::path::Path;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::writer::BoxMakeWriter;

/// The crates whose logging is callbox's own.
const OWN: [&str; 4] = ["say", "listen", "callbox", "common"];

/// Where tracing writes, and what flushes it when dropped, if anything
/// must.
pub type Log = (BoxMakeWriter, Option<WorkerGuard>);

/// What the log lets through, with `RUST_LOG` as `asked`: each of callbox's
/// own crates at info, unless that names a level for the crate, or one
/// for everything, which is then the user's word on it; what it says of
/// one crate leaves the others alone, as PSST's did of any other crate.
/// Adding info after reading it, as PSST once did, left
/// `RUST_LOG=say=debug` and `RUST_LOG=debug` saying nothing more of it.
pub fn filter(asked: Option<&str>) -> EnvFilter {
    let asked = asked.unwrap_or_default();
    let directives: Vec<&str> = asked.split(',').map(str::trim).collect();
    let level = |word: &str| word.parse::<tracing::Level>().is_ok() || word == "off";
    let bare = directives.iter().any(|d| level(&d.to_lowercase()));
    let named = |own: &str| {
        directives.iter().any(|d| {
            let target = d.split(['=', '[']).next().unwrap_or(d);
            target == own || target.starts_with(&format!("{own}::"))
        })
    };
    let add = |filter: EnvFilter, directive: &str| match directive.parse() {
        Ok(directive) => filter.add_directive(directive),
        Err(_) => filter,
    };
    let mut filter = EnvFilter::builder().parse_lossy(asked);
    if !bare {
        for own in OWN.into_iter().filter(|own| !named(own)) {
            filter = add(filter, &format!("{own}=info"));
        }
    }
    filter
}

/// A daily rotating appender in `common::paths::log_dir()`, named
/// `callbox.log.<date>` (UTC), the last 7 days kept. Used only by the
/// daemon launchd or Task Scheduler runs, and on Windows by its
/// supervisor; `callbox run` in a terminal keeps logging there directly.
pub fn writer() -> anyhow::Result<RollingFileAppender> {
    writer_in(&common::paths::log_dir())
}

/// As `writer`, in `dir`, made first: the appender prunes old files in
/// it before making it, and complains on stderr of one missing.
fn writer_in(dir: &Path) -> anyhow::Result<RollingFileAppender> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("making the log directory {}", dir.display()))?;
    RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("callbox.log")
        .max_log_files(7)
        .build(dir)
        .with_context(|| format!("opening the log directory {}", dir.display()))
}

/// Only the daemon the OS starts writes to the rotating log files: a
/// `callbox run` started by hand always has a terminal on stdout, launchd's
/// job never does. `forced` is `--log-files`, for a daemon that cannot be
/// told apart that way: Task Scheduler's, whose console is hidden.
pub fn to_files(is_daemon: bool, forced: bool, stdout_is_terminal: bool) -> bool {
    is_daemon && (forced || !stdout_is_terminal)
}

/// `writer` behind a queue, with a thread of its own to do the writing,
/// so that nothing which logs ever waits on it.
pub fn queued(writer: impl std::io::Write + Send + 'static) -> Log {
    let (writer, flush) = tracing_appender::non_blocking(writer);
    (BoxMakeWriter::new(writer), Some(flush))
}

/// Where tracing writes: the daily rotating files with `files`, for the
/// daemon the service manager runs, else stderr, as `callbox run` in a
/// terminal always has; on Windows either behind a queue.
pub fn open(files: bool) -> anyhow::Result<Log> {
    if files {
        return Ok(files_log(writer()?));
    }
    Ok(if cfg!(windows) {
        queued(std::io::stderr())
    } else {
        (BoxMakeWriter::new(std::io::stderr), None)
    })
}

/// The daily files as the daemon writes to them: on Windows behind a
/// queue; elsewhere unbuffered, each line in the file as it is logged,
/// so that `restart`'s exec, which flushes nothing, loses none.
fn files_log(files: RollingFileAppender) -> Log {
    if cfg!(windows) {
        queued(files)
    } else {
        (BoxMakeWriter::new(files), None)
    }
}

/// `ended`, how the daemon or its supervisor ended, with an error logged
/// first if the log is `to_files` because told to be: what `main` prints
/// of an error then goes to a console no one sees.
pub fn noted(ended: anyhow::Result<()>, to_files: bool) -> anyhow::Result<()> {
    if let (true, Err(e)) = (to_files, &ended) {
        tracing::error!("{e:#}");
    }
    ended
}

/// Call before capturing what a test logs. While the capturing
/// subscriber is the only one, `tracing` asks whichever thread first
/// reaches a line whether anyone wants it, and keeps the answer: a test
/// beside this one, with no subscriber, would silence the line for both.
/// A second subscriber, kept for good, has it ask every one instead.
#[cfg(test)]
pub(crate) fn keep_every_line() {
    static SECOND: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
    SECOND.get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `tracing` writer into a shared buffer, so a test can inspect
    /// what a log call actually wrote.
    #[derive(Clone, Default)]
    struct Captured(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Captured {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Captured {
        type Writer = Self;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    /// What gets through `filter(asked)` of say's and then listen's own
    /// debug and info lines.
    fn logged(asked: Option<&str>) -> [(bool, bool); 2] {
        super::keep_every_line();
        let captured = Captured::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(captured.clone())
            .with_ansi(false)
            .with_env_filter(filter(asked))
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            tracing::debug!(target: "say::foo", "say's own debug");
            tracing::info!(target: "say::foo", "say's own info");
            tracing::debug!(target: "listen::foo", "listen's own debug");
            tracing::info!(target: "listen::foo", "listen's own info");
        });
        let output = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        ["say", "listen"].map(|part| {
            let has = |level: &str| output.contains(&format!("{part}'s own {level}"));
            (has("debug"), has("info"))
        })
    }

    /// Each part logs at info until `RUST_LOG` says otherwise for it, by
    /// a level of its own or one for everything; what it says of another
    /// crate, callbox's other part included, leaves the part's alone.
    #[test]
    fn rust_log_sets_the_parts_own_level_and_info_is_only_the_default() {
        const INFO: (bool, bool) = (false, true);
        const DEBUG: (bool, bool) = (true, true);
        const NOTHING: (bool, bool) = (false, false);
        assert_eq!(logged(None), [INFO, INFO]);
        assert_eq!(logged(Some("")), [INFO, INFO]);
        assert_eq!(logged(Some("say=debug")), [DEBUG, INFO]);
        assert_eq!(logged(Some("listen=debug")), [INFO, DEBUG]);
        assert_eq!(logged(Some("callbox=debug")), [INFO, INFO]);
        assert_eq!(logged(Some("say::foo=debug")), [DEBUG, INFO]);
        assert_eq!(logged(Some("say=warn")), [NOTHING, INFO], "its own word");
        assert_eq!(logged(Some("say=debug,listen=info")), [DEBUG, INFO]);
        assert_eq!(logged(Some("debug")), [DEBUG, DEBUG]);
        assert_eq!(logged(Some("hyper=debug")), [INFO, INFO]);
        assert_eq!(logged(Some("warn")), [NOTHING, NOTHING]);
    }

    /// Nothing that logs waits on the writer, and nothing logged is
    /// lost: it is all written by the time the guard is gone.
    #[test]
    fn a_queued_log_is_written_once_its_guard_is_dropped() {
        use tracing_subscriber::fmt::MakeWriter;
        let captured = Captured::default();
        let (log, flush) = queued(captured.clone());
        std::io::Write::write_all(&mut log.make_writer(), b"a line\n").unwrap();
        assert!(flush.is_some(), "what flushes it");
        drop(flush);
        assert_eq!(*captured.0.lock().unwrap(), b"a line\n");
    }

    #[test]
    fn only_run_without_a_terminal_logs_to_files() {
        assert!(to_files(true, false, false));
        assert!(!to_files(true, false, true), "a terminal keeps stderr");
        assert!(!to_files(false, false, false), "not `callbox run`");
        assert!(!to_files(false, false, true));
    }

    #[test]
    fn run_told_to_logs_to_files_even_with_a_terminal() {
        assert!(to_files(true, true, true));
        assert!(to_files(true, true, false));
        assert!(!to_files(false, true, true), "not `callbox run`");
        assert!(!to_files(false, true, false));
    }

    /// The one daemon, both parts in it, logs to one daily file.
    #[test]
    fn the_daemon_logs_to_one_daily_file() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("Library/Logs/callbox");
        let mut log = writer_in(&dir).unwrap();
        std::io::Write::write_all(&mut log, b"a line\n").unwrap();
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(names[0].starts_with("callbox.log."), "{names:?}");
    }

    /// `restart` execs with nothing flushed: off Windows, a line the
    /// daemon logs is in its file before the call that logged it returns.
    #[cfg(unix)]
    #[test]
    fn a_line_the_daemon_logs_is_in_its_file_at_once() {
        let dir = tempfile::tempdir().unwrap();
        super::keep_every_line();
        let (log, flush) = files_log(writer_in(dir.path()).unwrap());
        assert!(flush.is_none(), "a queue an exec would lose");
        let subscriber = tracing_subscriber::fmt()
            .with_writer(log)
            .with_ansi(false)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!("starting again to watch the key");
            let file = std::fs::read_dir(dir.path()).unwrap().next().unwrap();
            let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
            assert!(text.contains("starting again to watch the key"), "{text}");
        });
    }

    /// What `noted(ended, to_files)` logs.
    fn noted_in_the_log(ended: anyhow::Result<()>, to_files: bool) -> String {
        super::keep_every_line();
        let captured = Captured::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(captured.clone())
            .with_ansi(false)
            .finish();
        let passed_on = tracing::subscriber::with_default(subscriber, || {
            let failed = ended.is_err();
            noted(ended, to_files).is_err() == failed
        });
        assert!(passed_on, "the end itself is main's to return, as it was");
        String::from_utf8(captured.0.lock().unwrap().clone()).unwrap()
    }

    #[test]
    fn a_daemon_logging_to_files_says_there_what_ended_it() {
        let held = || Err(anyhow::anyhow!("the port is held by another service"));
        let log = noted_in_the_log(held(), true);
        assert!(log.contains("ERROR"), "{log}");
        assert!(log.contains("the port is held by another service"), "{log}");
        // In a terminal, or under launchd, main's own word of it is seen.
        assert_eq!(noted_in_the_log(held(), false), "");
        assert_eq!(noted_in_the_log(Ok(()), true), "", "stopped, not failed");
    }
}
