//! The daemon's socket: `voice key press`, `release`, `toggle`, `cancel`
//! and `voice status` talk to the running daemon through it. On Linux,
//! where the compositor binds the key, this is how the key reaches listen.
//! On Windows the "socket" file holds the localhost port the daemon listens
//! on.

use crate::keys::KeyEvent;
use crate::session::Status;
use anyhow::{Context, Result};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

/// How long a client may take to say its piece, and to take the reply.
const TIMEOUT: Duration = Duration::from_secs(2);
/// How long a client has in all to say its piece: a client that drips a
/// byte at a time is cut off here, not held for as long as it likes.
/// Shorter in tests, which wait it out.
const REQUEST_DEADLINE: Duration = if cfg!(test) {
    Duration::from_millis(300)
} else {
    Duration::from_secs(2)
};
/// The longest one read of the request waits, so the deadline is noticed
/// soon after it passes.
const READ_SLICE: Duration = Duration::from_millis(250);
/// The most a client is read for: a secret and a command are far less.
const MAX_REQUEST: u64 = 512;

/// Whether `got` is the `secret`, in time that does not say how much of it
/// matched.
fn authorized(secret: &str, got: &str) -> bool {
    let (a, b) = (secret.as_bytes(), got.as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
    }
    diff == 0
}

/// Reads from `inner` until `deadline`, then fails.
struct Deadline<R> {
    inner: R,
    deadline: Instant,
}

impl<R: Read> Read for Deadline<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if Instant::now() >= self.deadline {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        let n = match self.inner.read(buf) {
            // A read timeout is a slice of the deadline: go on until it.
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return self.read(buf);
            }
            other => other?,
        };
        Ok(n)
    }
}

/// Read one request from `stream` and answer it. With a `secret`, the
/// first line must be it and the command the second.
fn handle<S: Read + Write>(
    stream: &mut S,
    secret: Option<&str>,
    events: &Sender<(KeyEvent, Instant)>,
    status: &Arc<Mutex<Status>>,
) -> Result<()> {
    let reader = Deadline {
        inner: Read::by_ref(stream),
        deadline: Instant::now() + REQUEST_DEADLINE,
    };
    let mut lines = BufReader::new(reader.take(MAX_REQUEST));
    let mut first = String::new();
    lines.read_line(&mut first)?;
    let mut command = first;
    if let Some(secret) = secret {
        let ok = authorized(secret, command.trim());
        command = String::new();
        if ok {
            lines.read_line(&mut command)?;
        } else {
            drop(lines);
            writeln!(stream, "error: not allowed")?;
            return Ok(());
        }
    }
    drop(lines);
    let reply = reply(command.trim(), events, status);
    writeln!(stream, "{reply}")?;
    Ok(())
}

/// The reply to one line a client sent.
fn reply(line: &str, events: &Sender<(KeyEvent, Instant)>, status: &Arc<Mutex<Status>>) -> String {
    match Command::parse(line) {
        Some(Command::Status) => describe(&status.lock().unwrap()),
        Some(command) => {
            let now = Instant::now();
            let sent = match command {
                Command::Press => events.send((KeyEvent::Down, now)),
                Command::Release => events.send((KeyEvent::Up, now)),
                Command::Toggle => events
                    .send((KeyEvent::Down, now))
                    .and_then(|_| events.send((KeyEvent::Up, now))),
                Command::Cancel => events.send((KeyEvent::Escape, now)),
                Command::Status => unreachable!(),
            };
            sent.map(|_| "ok".to_string())
                .unwrap_or_else(|_| "error: the daemon is stopping".to_string())
        }
        None => format!("error: unknown command {line:?}"),
    }
}

#[cfg(unix)]
pub use unix::{send, serve};

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};

    /// Answer clients on `path` until the process ends. Fails if another
    /// daemon already answers there.
    pub fn serve(
        path: &Path,
        events: Sender<(KeyEvent, Instant)>,
        status: Arc<Mutex<Status>>,
    ) -> Result<()> {
        if UnixStream::connect(path).is_ok() {
            anyhow::bail!(
                "listen is already running (its socket {} answers)",
                path.display()
            );
        }
        let _ = std::fs::remove_file(path);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
            // A directory anyone may write to is fine only with the sticky
            // bit (/tmp), where others cannot replace the socket.
            let mode = std::fs::metadata(dir)?.permissions().mode();
            if mode & 0o002 != 0 && mode & 0o1000 == 0 {
                anyhow::bail!("{} is writable by everyone", dir.display());
            }
        }
        let listener = UnixListener::bind(path)
            .with_context(|| format!("cannot listen on {}", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        std::thread::Builder::new()
            .name("listen-socket".into())
            .spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let _ = stream.set_read_timeout(Some(READ_SLICE));
                    let _ = stream.set_write_timeout(Some(TIMEOUT));
                    if let Err(e) = handle(&mut stream, None, &events, &status) {
                        tracing::debug!("socket client: {e:#}");
                    }
                }
            })?;
        Ok(())
    }

    /// Send `command` to the daemon on `path` and return its reply.
    pub fn send(path: &Path, command: Command) -> Result<String> {
        let mut stream = UnixStream::connect(path).with_context(|| {
            format!(
                "listen is not running; `voice start listen` starts it (nothing answers on {})",
                path.display()
            )
        })?;
        writeln!(stream, "{}", command.word())?;
        let mut reply = String::new();
        BufReader::new(&stream).read_to_string_lossy(&mut reply)?;
        Ok(reply.trim_end().to_string())
    }

    trait ReadAll {
        fn read_to_string_lossy(&mut self, out: &mut String) -> std::io::Result<()>;
    }

    impl<R: std::io::Read> ReadAll for BufReader<R> {
        fn read_to_string_lossy(&mut self, out: &mut String) -> std::io::Result<()> {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(self, &mut bytes)?;
            out.push_str(&String::from_utf8_lossy(&bytes));
            Ok(())
        }
    }
}

/// Windows has no Unix sockets worth using: the daemon listens on a free
/// localhost port and writes it to the file `path`.
#[cfg(windows)]
mod tcp {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener, TcpStream};

    /// The port and secret the daemon wrote: two lines.
    fn contact(path: &Path) -> Option<(u16, String)> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut lines = text.lines();
        Some((lines.next()?.parse().ok()?, lines.next()?.to_string()))
    }

    fn random_secret() -> Result<String> {
        use windows_sys::Win32::Security::Cryptography::{
            BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
        };
        let mut bytes = [0u8; 32];
        // SAFETY: a buffer of the length given.
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        anyhow::ensure!(status >= 0, "no random numbers from Windows");
        Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// Only this user's other processes know the port and secret: the file
    /// is in the user's own cache directory, which other users cannot read.
    pub fn serve(
        path: &Path,
        events: Sender<(KeyEvent, Instant)>,
        status: Arc<Mutex<Status>>,
    ) -> Result<()> {
        if contact(path).is_some_and(|(p, _)| TcpStream::connect((Ipv4Addr::LOCALHOST, p)).is_ok())
        {
            anyhow::bail!(
                "listen is already running (port file {} answers)",
                path.display()
            );
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let secret = random_secret()?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        std::fs::write(
            path,
            format!("{}\n{secret}\n", listener.local_addr()?.port()),
        )
        .with_context(|| format!("cannot write {}", path.display()))?;
        std::thread::Builder::new()
            .name("listen-socket".into())
            .spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let _ = stream.set_read_timeout(Some(READ_SLICE));
                    let _ = stream.set_write_timeout(Some(TIMEOUT));
                    if let Err(e) = handle(&mut stream, Some(&secret), &events, &status) {
                        tracing::debug!("socket client: {e:#}");
                    }
                }
            })?;
        Ok(())
    }

    pub fn send(path: &Path, command: Command) -> Result<String> {
        let not_running = || {
            format!(
                "listen is not running; `voice start listen` starts it (nothing answers via {})",
                path.display()
            )
        };
        let (port, secret) = contact(path).with_context(not_running)?;
        let mut stream =
            TcpStream::connect((Ipv4Addr::LOCALHOST, port)).with_context(not_running)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        writeln!(stream, "{secret}\n{}", command.word())?;
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).trim_end().to_string())
    }
}

#[cfg(windows)]
pub use tcp::{send, serve};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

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
        assert_eq!(rx.recv().unwrap().0, KeyEvent::Down);
        assert_eq!(send(&path, Command::Toggle).unwrap(), "ok");
        assert_eq!(rx.recv().unwrap().0, KeyEvent::Down);
        assert_eq!(rx.recv().unwrap().0, KeyEvent::Up);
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

    #[test]
    fn the_secret_is_compared_whole() {
        assert!(authorized("abc123", "abc123"));
        assert!(!authorized("abc123", "abc124"));
        assert!(!authorized("abc123", "abc12"));
        assert!(!authorized("abc123", ""));
    }

    struct Duplex {
        input: std::io::Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl Read for Duplex {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buf)
        }
    }

    impl Write for Duplex {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.output.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn ask(secret: Option<&str>, request: &str) -> (String, usize) {
        let (tx, rx) = channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let mut stream = Duplex {
            input: std::io::Cursor::new(request.as_bytes().to_vec()),
            output: Vec::new(),
        };
        handle(&mut stream, secret, &tx, &status).unwrap();
        (
            String::from_utf8(stream.output).unwrap().trim().to_string(),
            rx.try_iter().count(),
        )
    }

    #[test]
    fn a_client_without_the_secret_is_refused() {
        assert_eq!(
            ask(Some("s3cret"), "press\n"),
            ("error: not allowed".into(), 0)
        );
        assert_eq!(
            ask(Some("s3cret"), "wrong\npress\n"),
            ("error: not allowed".into(), 0)
        );
        assert_eq!(ask(Some("s3cret"), "s3cret\npress\n"), ("ok".into(), 1));
    }

    #[test]
    fn a_long_request_is_cut_off() {
        let long = format!("{}\n", "x".repeat(10_000));
        assert!(ask(None, &long).0.starts_with("error: unknown command"));
    }

    #[cfg(unix)]
    #[test]
    fn a_dripping_client_is_cut_off_and_the_next_is_answered() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("d.sock");
        let status = Arc::new(Mutex::new(Status::default()));
        serve(&path, channel().0, status).unwrap();
        let mut drip = std::os::unix::net::UnixStream::connect(&path).unwrap();
        let dripper = std::thread::spawn(move || {
            for _ in 0..40 {
                if drip.write_all(b"x").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let started = Instant::now();
        assert!(send(&path, Command::Status).unwrap().contains("running"));
        assert!(started.elapsed() < Duration::from_secs(5));
        dripper.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_socket_is_private_and_a_silent_client_does_not_block_the_next() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("d.sock");
        let status = Arc::new(Mutex::new(Status::default()));
        serve(&path, channel().0, status).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
        let _silent = std::os::unix::net::UnixStream::connect(&path).unwrap();
        let started = Instant::now();
        assert!(send(&path, Command::Status).unwrap().contains("running"));
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
