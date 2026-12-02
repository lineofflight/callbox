//! Live mode's turns, handed to the Herdr terminal it was pinned to as it
//! began, through Herdr's core: `hc connect`, its API over a pipe, so the
//! words never go on a command line, where any process listing would
//! show them. A turn waits while the agent in the terminal works, up to
//! `HOLD`, and is never typed into a dialog the agent is blocked on; the
//! core itself waits out a draft you are typing there, up to a minute
//! after your last key. Live mode hands a turn on so only while the
//! terminal is not in front: there it types it.

use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Takes each turn for a terminal, to hand on.
pub type Turns = Box<dyn FnMut(String) + Send>;

/// The longest a turn waits for its agent to stop working.
pub const HOLD: Duration = Duration::from_secs(10 * 60);
/// How long one wait asks the core for, in seconds, before it checks in.
const CHECK_IN: f64 = 60.0;

/// What became of a turn.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Sent,
    /// The agent still worked after `HOLD`.
    Held,
    /// A dialog has it, which what was said would answer.
    Blocked,
    /// The terminal has ended, or is no more.
    Gone,
    /// The core said no, for this reason, or could not be asked.
    Failed(String),
}

/// Herdr's core, asked a method with its params: the result, or the kind
/// of error.
pub trait Core {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String>;
}

/// Hand `text` to `terminal` through `core` once the agent in it is not
/// working, waiting `hold` at most.
pub fn deliver(core: &mut dyn Core, terminal: &str, text: &str, hold: Duration) -> Outcome {
    let started = Instant::now();
    let mut told = false;
    loop {
        let got = match core.call("terminal.get", json!({ "terminal": terminal })) {
            Ok(got) => got,
            Err(kind) => return failed(kind),
        };
        // A program that never says what it does is never working.
        if state(&got) != Some("working") {
            break;
        }
        if !told {
            told = true;
            tracing::info!("a live turn waits: Herdr's {terminal} is working");
        }
        let left = hold.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Outcome::Held;
        }
        let timeout = left.as_secs_f64().min(CHECK_IN);
        let wait = json!({ "terminal": terminal, "timeout": timeout });
        if let Err(kind) = core.call("terminal.wait", wait) {
            return failed(kind);
        }
    }
    let send = json!({ "terminal": terminal, "text": text });
    match core.call("terminal.send", send) {
        Ok(_) => Outcome::Sent,
        Err(kind) => failed(kind),
    }
}

fn failed(kind: String) -> Outcome {
    match kind.as_str() {
        "blocked" => Outcome::Blocked,
        "not_found" | "finished" => Outcome::Gone,
        _ => Outcome::Failed(kind),
    }
}

/// What a terminal's program says it does, as `terminal.get` answers:
/// `None` where it never said.
fn state(got: &Value) -> Option<&str> {
    got.get("status")?.get("state")?.as_str()
}

/// The answer to call `id` in `line`, one line the core wrote: `None`
/// where the line answers another, or is news.
fn answer(line: &str, id: u64) -> Option<Result<Value, String>> {
    let line: Value = serde_json::from_str(line).ok()?;
    if line.get("id")?.as_u64()? != id {
        return None;
    }
    if let Some(error) = line.get("error") {
        let kind = error
            .pointer("/data/kind")
            .or_else(|| error.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("error");
        return Some(Err(kind.to_string()));
    }
    Some(Ok(line.get("result").cloned().unwrap_or(Value::Null)))
}

/// Herdr's core at the other end of `connect`'s pipes.
pub struct Connection {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout: std::io::BufReader<std::process::ChildStdout>,
    id: u64,
}

impl Connection {
    /// Run `core connect`: its one argument, the words go down its pipe.
    pub fn open(core: &std::path::Path) -> std::io::Result<Connection> {
        use std::process::{Command, Stdio};
        let mut child = Command::new(core)
            .arg("connect")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::other("no pipes to the core"));
        };
        Ok(Connection {
            child,
            stdin,
            stdout: std::io::BufReader::new(stdout),
            id: 0,
        })
    }
}

impl Core for Connection {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        use std::io::{BufRead, Write};
        self.id += 1;
        let request =
            json!({ "jsonrpc": "2.0", "id": self.id, "method": method, "params": params });
        writeln!(self.stdin, "{request}")
            .and_then(|()| self.stdin.flush())
            .map_err(|e| e.to_string())?;
        let mut line = String::new();
        loop {
            line.clear();
            match self.stdout.read_line(&mut line) {
                Ok(0) => return Err("the core hung up".into()),
                Ok(_) => {
                    if let Some(answer) = answer(&line, self.id) {
                        return answer;
                    }
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Hands turns to `terminal`, one after another, on a thread of its own,
/// through the core at `core`. Each is logged as sent or why not, never
/// with its words. Dropped, the turns handed on are still delivered.
pub fn start(core: std::path::PathBuf, terminal: String) -> Turns {
    let (turns, queue) = std::sync::mpsc::channel::<String>();
    let spawned = std::thread::Builder::new()
        .name("listen-herdr".into())
        .spawn(move || {
            for text in queue {
                let started = Instant::now();
                let outcome = match Connection::open(&core) {
                    Ok(mut connection) => deliver(&mut connection, &terminal, &text, HOLD),
                    Err(e) => Outcome::Failed(e.to_string()),
                };
                match outcome {
                    Outcome::Sent => tracing::info!(
                        "a live turn sent to Herdr's {terminal} in {:.1} s",
                        started.elapsed().as_secs_f32()
                    ),
                    Outcome::Held => tracing::info!(
                        "a live turn not sent: Herdr's {terminal} worked on for {} minutes",
                        HOLD.as_secs() / 60
                    ),
                    Outcome::Blocked => {
                        tracing::info!("a live turn not sent: Herdr's {terminal} waits on a dialog")
                    }
                    Outcome::Gone => {
                        tracing::info!("a live turn not sent: Herdr's {terminal} is gone")
                    }
                    Outcome::Failed(why) => {
                        tracing::warn!("a live turn not sent to Herdr's {terminal}: {why}")
                    }
                }
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("no thread to send live turns to Herdr on: {e}");
    }
    Box::new(move |text| {
        let _ = turns.send(text);
    })
}

/// Turns for `terminal`, handed on through Herdr's core where it is
/// installed and its own, by its signature (`focus::signed`); `None`
/// elsewhere, and live mode types its turns instead.
#[cfg(target_os = "macos")]
pub fn open(terminal: &str) -> Option<Turns> {
    let home = common::paths::home();
    let core = crate::focus::herdr::core(&home)
        .into_iter()
        .find(|core| core.exists())?;
    crate::focus::signed::herdr(&core).then(|| start(core, terminal.to_string()))
}

#[cfg(not(target_os = "macos"))]
pub fn open(_terminal: &str) -> Option<Turns> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A core that answers from a script, and keeps what it was asked.
    #[derive(Default)]
    struct Scripted {
        answers: VecDeque<Result<Value, String>>,
        asked: Vec<(String, Value)>,
    }

    impl Scripted {
        fn new(answers: Vec<Result<Value, String>>) -> Scripted {
            Scripted {
                answers: answers.into(),
                asked: Vec::new(),
            }
        }

        fn methods(&self) -> Vec<&str> {
            self.asked.iter().map(|(m, _)| m.as_str()).collect()
        }
    }

    impl Core for Scripted {
        fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
            self.asked.push((method.to_string(), params));
            self.answers.pop_front().expect("asked more than scripted")
        }
    }

    fn doing(state: &str) -> Result<Value, String> {
        Ok(json!({ "status": { "state": state, "app": "claude-code" } }))
    }

    const HOUR: Duration = Duration::from_secs(3600);

    #[test]
    fn a_turn_goes_to_an_agent_that_is_done() {
        let mut core = Scripted::new(vec![doing("done"), Ok(json!({ "turn": 4 }))]);
        assert_eq!(deliver(&mut core, "t7", "Run it.", HOUR), Outcome::Sent);
        assert_eq!(core.methods(), ["terminal.get", "terminal.send"]);
        assert_eq!(
            core.asked[1].1,
            json!({ "terminal": "t7", "text": "Run it." })
        );
    }

    /// A shell never says what it does: it is never waited on.
    #[test]
    fn a_turn_goes_at_once_to_a_program_that_never_says() {
        let mut core = Scripted::new(vec![Ok(json!({ "status": null })), Ok(json!({}))]);
        assert_eq!(deliver(&mut core, "t7", "ls", HOUR), Outcome::Sent);
    }

    #[test]
    fn a_turn_waits_while_the_agent_works() {
        let mut core = Scripted::new(vec![
            doing("working"),
            Ok(json!({ "ended": false, "reason": "timeout" })),
            doing("working"),
            Ok(json!({ "ended": true, "reason": "status" })),
            doing("done"),
            Ok(json!({})),
        ]);
        assert_eq!(deliver(&mut core, "t7", "Next.", HOUR), Outcome::Sent);
        assert_eq!(
            core.methods(),
            [
                "terminal.get",
                "terminal.wait",
                "terminal.get",
                "terminal.wait",
                "terminal.get",
                "terminal.send"
            ]
        );
        let timeout = core.asked[1].1["timeout"].as_f64().unwrap();
        assert!(timeout > 0.0 && timeout <= CHECK_IN, "{timeout}");
    }

    #[test]
    fn a_turn_is_held_no_longer_than_its_hold() {
        let mut core = Scripted::new(vec![doing("working")]);
        assert_eq!(
            deliver(&mut core, "t7", "Next.", Duration::ZERO),
            Outcome::Held
        );
        assert_eq!(core.methods(), ["terminal.get"]);
    }

    #[test]
    fn a_dialog_or_a_terminal_gone_takes_no_turn() {
        let mut core = Scripted::new(vec![doing("blocked"), Err("blocked".into())]);
        assert_eq!(deliver(&mut core, "t7", "Yes.", HOUR), Outcome::Blocked);
        let mut core = Scripted::new(vec![Err("not_found".into())]);
        assert_eq!(deliver(&mut core, "t7", "Yes.", HOUR), Outcome::Gone);
        let mut core = Scripted::new(vec![doing("done"), Err("finished".into())]);
        assert_eq!(deliver(&mut core, "t7", "Yes.", HOUR), Outcome::Gone);
    }

    #[test]
    fn an_answer_is_told_by_its_id() {
        let ok = r#"{"jsonrpc":"2.0","id":2,"result":{"turn":3}}"#;
        assert_eq!(answer(ok, 2), Some(Ok(json!({ "turn": 3 }))));
        assert_eq!(answer(ok, 1), None, "another call's");
        let news = r#"{"jsonrpc":"2.0","method":"terminal.changed","params":{}}"#;
        assert_eq!(answer(news, 2), None);
        let refused = r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"status_mismatch","data":{"kind":"blocked"}}}"#;
        assert_eq!(answer(refused, 2), Some(Err("blocked".into())));
    }

    /// The core is run with one argument, and the words go down its pipe.
    #[cfg(unix)]
    #[test]
    fn the_words_go_down_the_pipe_not_on_the_command_line() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let core = dir.path().join("hc");
        let log = dir.path().join("log");
        std::fs::write(
            &core,
            format!(
                "#!/bin/sh\necho \"args: $*\" > '{log}'\nn=0\nwhile read line; do\n  n=$((n+1))\n  echo \"$line\" >> '{log}'\n  printf '{{\"jsonrpc\":\"2.0\",\"id\":%d,\"result\":{{}}}}\\n' \"$n\"\ndone\n",
                log = log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&core, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut connection = Connection::open(&core).unwrap();
        assert_eq!(
            deliver(&mut connection, "t7", "Change the port.", HOUR),
            Outcome::Sent
        );
        drop(connection);
        let log = std::fs::read_to_string(&log).unwrap();
        let mut lines = log.lines();
        assert_eq!(lines.next(), Some("args: connect"));
        let asked: Vec<Value> = lines.map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(asked[0]["method"], "terminal.get");
        assert_eq!(asked[1]["method"], "terminal.send");
        assert_eq!(asked[1]["params"]["text"], "Change the port.");
    }
}
