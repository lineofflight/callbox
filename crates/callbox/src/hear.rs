//! `callbox transcribe`: a dictation for a client, whose words come back over
//! the socket as they are heard and are never typed. The client asks with
//! `hear` and prints them; the daemon writes them to the connection and
//! watches it for the client's `stop`, or for the client going away.

use crate::daemon::protocol::outcome;
use common::ipc::{self, Connection};
use listen::output::Output;
use std::io::{BufRead, BufReader, ErrorKind, IsTerminal, Read, Write};
use std::path::Path;
use tokio::sync::mpsc;

/// A client dictation's words, written to its connection as they come.
/// Dropped as the dictation ends, it closes the connection.
pub struct SocketOutput(pub Box<dyn Connection>);

impl Output for SocketOutput {
    /// Always the same: no app comes in front of a socket.
    fn front(&self) -> Option<i64> {
        Some(0)
    }

    fn secure(&self) -> bool {
        false
    }

    fn type_text(&mut self, text: &str) -> anyhow::Result<()> {
        self.0.write_all(text.as_bytes())?;
        self.0.flush()?;
        Ok(())
    }

    fn ignores_held_keys(&self) -> bool {
        true
    }
}

impl Drop for SocketOutput {
    /// Wakes the watch on the client, which lets go of its handle, and so
    /// the connection closes, the last words written.
    fn drop(&mut self) {
        let _ = self.0.close_read();
    }
}

/// Watches the client of dictation `id` from a thread of its own: its
/// `stop`, its going away, or the dictation's end calls `done(id)`, once,
/// and the watch ends. The daemon watches a client waiting for `callbox
/// now` the same way, for its going away.
pub fn watch(connection: Box<dyn Connection>, id: u64, done: impl Fn(u64) + Send + 'static) {
    let watching = std::thread::Builder::new()
        .name("callbox-hear".into())
        .spawn(move || {
            let mut client = BufReader::new(connection);
            let mut line = String::new();
            // Any other line is no stop; an error is the client gone.
            while matches!(client.read_line(&mut line), Ok(n) if n > 0) && line.trim() != "stop" {
                line.clear();
            }
            done(id);
        });
    if let Err(e) = watching {
        tracing::warn!("cannot watch a client: {e}");
    }
}

/// Asks the daemon on `socket` to hear you once, writing the words to
/// `out` as they come and a newline when the dictation ends. A line on
/// `stdin`, Enter, stops it as a tap would; Ctrl+C leaves, and the
/// connection closing with the process stops it the same way.
pub async fn listen_once_with(
    socket: &Path,
    stdin: Option<Box<dyn BufRead + Send>>,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    let connection = ipc::connect(socket, "hear")?;
    let mut writer = connection.try_clone()?;
    let mut reader = BufReader::new(connection);
    let mut answer = String::new();
    reader
        .read_line(&mut answer)
        .map_err(|e| ipc::unanswered(e, ipc::TIMEOUT))?;
    anyhow::ensure!(
        !answer.is_empty(),
        "callbox closed the connection without answering"
    );
    outcome(answer.trim_end())?;
    let mut words = chunks(reader);
    let enter = enter(stdin);
    let interrupted = interrupted();
    tokio::pin!(enter, interrupted);
    let mut stopped = false;
    loop {
        tokio::select! {
            chunk = words.recv() => match chunk {
                Some(chunk) => {
                    out.write_all(&chunk)?;
                    out.flush()?;
                }
                None => break,
            },
            () = &mut enter, if !stopped => {
                stopped = true;
                // Failing, the daemon has closed: the end comes anyway.
                let _ = writer.write_all(b"stop\n");
            }
            () = &mut interrupted => break,
        }
    }
    writeln!(out)?;
    out.flush()?;
    Ok(())
}

/// `listen_once_with` on stdout, Enter stopping the dictation when stdin
/// is a terminal: a script's stdin is left alone, or its end would stop
/// the dictation at once.
pub async fn listen_once(socket: &Path) -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let enter: Option<Box<dyn BufRead + Send>> = if stdin.is_terminal() {
        Some(Box::new(BufReader::new(stdin)))
    } else {
        None
    };
    listen_once_with(socket, enter, &mut std::io::stdout()).await
}

/// What comes on `reader`, chunk by chunk as it comes, read off the async
/// threads, until it closes.
fn chunks(mut reader: impl Read + Send + 'static) -> mpsc::UnboundedReceiver<Vec<u8>> {
    let (sender, chunks) = mpsc::unbounded_channel();
    tokio::task::spawn_blocking(move || {
        let mut buffer = [0u8; 4096];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => return,
                Ok(n) => {
                    if sender.send(buffer[..n].to_vec()).is_err() {
                        return;
                    }
                }
                // Nothing said for a while: a read timed out.
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                    ) =>
                {
                    if sender.is_closed() {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    });
    chunks
}

/// A line on `stdin`, if there is one; never otherwise, nor at its end.
async fn enter(stdin: Option<Box<dyn BufRead + Send>>) {
    if let Some(mut stdin) = stdin {
        let line = tokio::task::spawn_blocking(move || stdin.read_line(&mut String::new())).await;
        if matches!(line, Ok(Ok(n)) if n > 0) {
            return;
        }
    }
    std::future::pending().await
}

/// A Ctrl+C; none ever comes when it cannot be listened for.
async fn interrupted() {
    if tokio::signal::ctrl_c().await.is_err() {
        std::future::pending::<()>().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::time::Duration;

    fn block_on<F: Future>(future: F) -> F::Output {
        tokio::runtime::Runtime::new().unwrap().block_on(future)
    }

    /// A socket in `dir` whose daemon answers `hear` with `play`, each
    /// client on a thread of its own.
    fn daemon(dir: &Path, play: impl Fn(Box<dyn Connection>) + Send + Sync + 'static) -> PathBuf {
        let socket = dir.join("d.sock");
        let play = Arc::new(play);
        ipc::serve(&socket, move |line, connection| {
            if line == "hear" {
                let play = play.clone();
                std::thread::spawn(move || play(connection));
            }
        })
        .unwrap();
        socket
    }

    #[test]
    fn the_client_prints_the_words_as_they_come_and_a_newline_at_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let socket = daemon(dir.path(), |mut client| {
            let _ = writeln!(client, "ok");
            let _ = client.write_all(b"Hello ");
            std::thread::sleep(Duration::from_millis(50));
            let _ = client.write_all(b"world");
        });
        let mut out = Vec::new();
        block_on(listen_once_with(&socket, None, &mut out)).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "Hello world\n");
    }

    #[test]
    fn an_error_from_the_daemon_is_the_error() {
        let dir = tempfile::tempdir().unwrap();
        let socket = daemon(dir.path(), |mut client| {
            let _ = writeln!(
                client,
                "error: dictation is off; `callbox dictation on` turns it on"
            );
        });
        let mut out = Vec::new();
        let e = block_on(listen_once_with(&socket, None, &mut out)).unwrap_err();
        assert_eq!(
            e.to_string(),
            "dictation is off; `callbox dictation on` turns it on"
        );
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn stop_from_the_client_reaches_the_daemon() {
        let dir = tempfile::tempdir().unwrap();
        let socket = daemon(dir.path(), |mut client| {
            let _ = writeln!(client, "ok");
            let mut reading = BufReader::new(client.try_clone().unwrap());
            let (line, read) = mpsc::channel();
            std::thread::spawn(move || {
                let mut heard = String::new();
                let _ = reading.read_line(&mut heard);
                let _ = line.send(heard);
            });
            let heard = read.recv_timeout(Duration::from_secs(2));
            let said: &[u8] = if heard.as_deref() == Ok("stop\n") {
                b"done"
            } else {
                b"no stop"
            };
            let _ = client.write_all(said);
            // Wakes the reader still waiting, if no stop came, so the
            // connection closes.
            let _ = client.close_read();
        });
        let mut out = Vec::new();
        let enter = Box::new(Cursor::new("\n"));
        block_on(listen_once_with(&socket, Some(enter), &mut out)).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "done\n");
    }

    #[test]
    fn a_client_that_goes_away_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("d.sock");
        let (done, dones) = mpsc::channel();
        ipc::serve(&socket, move |_, connection| {
            let done = done.clone();
            watch(connection, 3, move |id| {
                let _ = done.send(id);
            });
        })
        .unwrap();
        drop(ipc::connect(&socket, "hear").unwrap());
        assert_eq!(dones.recv_timeout(Duration::from_secs(1)), Ok(3));
        assert!(
            dones.recv_timeout(Duration::from_millis(300)).is_err(),
            "done twice"
        );
    }

    /// A client listen refuses still hears why: the output the session
    /// drops unused stops reading the connection, not writing it.
    #[test]
    fn a_refused_client_still_hears_why() {
        let dir = tempfile::tempdir().unwrap();
        let socket = daemon(dir.path(), |mut client| {
            if let Ok(clone) = client.try_clone() {
                drop(SocketOutput(clone));
            }
            let _ = writeln!(client, "error: a dictation is already running");
        });
        let mut out = Vec::new();
        let e = block_on(listen_once_with(&socket, None, &mut out)).unwrap_err();
        assert_eq!(e.to_string(), "a dictation is already running");
    }

    /// The session drops the output as the dictation ends: the client has
    /// every word, then the close, and the watch on it ends.
    #[test]
    fn a_dictation_s_end_closes_the_client_s_connection() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("d.sock");
        let (done, dones) = mpsc::channel();
        let (output, outputs) = mpsc::channel();
        ipc::serve(&socket, move |_, connection| {
            if let Ok(clone) = connection.try_clone() {
                let _ = output.send(SocketOutput(clone));
            }
            let done = done.clone();
            watch(connection, 5, move |id| {
                let _ = done.send(id);
            });
        })
        .unwrap();
        let mut client = ipc::connect(&socket, "hear").unwrap();
        let mut output = outputs.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(output.front(), Some(0));
        assert!(!output.secure());
        assert!(output.ignores_held_keys());
        output.type_text("Hello ").unwrap();
        output.type_text("world").unwrap();
        drop(output);
        let mut heard = String::new();
        client.read_to_string(&mut heard).unwrap();
        assert_eq!(heard, "Hello world");
        assert_eq!(dones.recv_timeout(Duration::from_secs(1)), Ok(5));
    }
}
