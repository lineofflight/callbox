//! The daemon's socket: `voice key press`, `release`, `toggle`, `cancel`
//! and `voice status` talk to the running daemon through it. On Linux,
//! where the compositor binds the key, this is how the key reaches listen.
//! On Windows the "socket" file holds the localhost port the daemon listens
//! on.

use crate::keys::KeyEvent;
use crate::session::{Event, Status};
use anyhow::Result;
use std::io::Write;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// What a client asks of the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Press,
    Release,
    /// A tap: press and release.
    Toggle,
    Cancel,
    Status,
}

impl Command {
    pub fn word(self) -> &'static str {
        match self {
            Command::Press => "press",
            Command::Release => "release",
            Command::Toggle => "toggle",
            Command::Cancel => "cancel",
            Command::Status => "status",
        }
    }

    fn parse(word: &str) -> Option<Command> {
        [
            Command::Press,
            Command::Release,
            Command::Toggle,
            Command::Cancel,
            Command::Status,
        ]
        .into_iter()
        .find(|c| c.word() == word)
    }
}

pub fn describe(status: &Status) -> String {
    let mut lines = vec![
        "listen running".to_string(),
        format!("  recogniser  {}", status.engine),
        format!("  key         {}", status.key),
        format!(
            "  now         {}",
            if status.recording {
                "recording"
            } else {
                "idle"
            }
        ),
        format!("  dictations  {}", status.dictations),
    ];
    if let Some(error) = &status.last_error {
        lines.push(format!("  last error  {error}"));
    }
    lines.join("\n")
}

/// The reply to one line a client sent.
fn reply(line: &str, events: &Sender<Event>, status: &Arc<Mutex<Status>>) -> String {
    match Command::parse(line) {
        Some(Command::Status) => describe(&status.lock().unwrap()),
        Some(command) => {
            let now = Instant::now();
            let key = |event| events.send(Event::Key(event, now));
            let sent = match command {
                Command::Press => key(KeyEvent::Down),
                Command::Release => key(KeyEvent::Up),
                Command::Toggle => key(KeyEvent::Down).and_then(|_| key(KeyEvent::Up)),
                Command::Cancel => key(KeyEvent::Escape),
                Command::Status => unreachable!(),
            };
            sent.map(|_| "ok".to_string())
                .unwrap_or_else(|_| "error: the daemon is stopping".to_string())
        }
        None => format!("error: unknown command {line:?}"),
    }
}

/// Answer clients on `path` until the process ends. Fails if another
/// daemon already answers there.
pub fn serve(path: &Path, events: Sender<Event>, status: Arc<Mutex<Status>>) -> Result<()> {
    common::ipc::serve(path, move |line, mut conn| {
        let _ = writeln!(conn, "{}", reply(&line, &events, &status));
    })
}

/// Send `command` to the daemon on `path` and return its reply.
pub fn send(path: &Path, command: Command) -> Result<String> {
    common::ipc::send(path, command.word())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    /// The key the next event moved.
    fn key(rx: &Receiver<Event>) -> KeyEvent {
        let Ok(Event::Key(event, _)) = rx.recv() else {
            panic!("no key came");
        };
        event
    }

    #[test]
    fn commands_reach_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("d.sock");
        let (tx, rx) = channel();
        let status = Arc::new(Mutex::new(Status {
            engine: "test".into(),
            key: "right-command".into(),
            ..Status::default()
        }));
        serve(&path, tx, status).unwrap();
        assert_eq!(send(&path, Command::Press).unwrap(), "ok");
        assert_eq!(key(&rx), KeyEvent::Down);
        assert_eq!(send(&path, Command::Toggle).unwrap(), "ok");
        assert_eq!(key(&rx), KeyEvent::Down);
        assert_eq!(key(&rx), KeyEvent::Up);
        assert!(
            send(&path, Command::Status)
                .unwrap()
                .contains("recogniser  test")
        );
    }

    #[test]
    fn a_second_daemon_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("d.sock");
        let status = Arc::new(Mutex::new(Status::default()));
        serve(&path, channel().0, status.clone()).unwrap();
        assert!(serve(&path, channel().0, status).is_err());
    }
}
