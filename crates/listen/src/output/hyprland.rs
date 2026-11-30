#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
//! Hyprland matches its binds against the modifiers held on every
//! keyboard at once, so with Super still down after Super+D, the letters
//! callbox types through its virtual keyboard would be Super+letter to it,
//! and its binds would fire: Super+W closes the window. Before each burst,
//! callbox has Hyprland match no bind against its keyboard, by the device
//! rule `keybinds = false` on `hl-virtual-keyboard-callbox`, the name
//! Hyprland gives a virtual keyboard of callbox's; before each, since a
//! config reload drops a rule set this way. Apart from Linux so that it is
//! tested anywhere.

use std::cell::Cell;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What Hyprland names a virtual keyboard of callbox's.
pub const DEVICE: &str = "hl-virtual-keyboard-callbox";

/// How long Hyprland gets to answer; it takes microseconds.
const PATIENCE: Duration = Duration::from_secs(2);

/// Hyprland's socket for the instance `signature`, as hyprctl finds it.
pub fn socket(runtime_dir: &Path, signature: &str) -> PathBuf {
    runtime_dir
        .join("hypr")
        .join(signature)
        .join(".socket.sock")
}

/// The two ways the rule is set: hyprlang's keyword, and under a Lua
/// config the Lua it stands for, where the keyword is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Hyprlang,
    Lua,
}

impl Form {
    const EACH: [Form; 2] = [Form::Hyprlang, Form::Lua];

    fn request(self) -> String {
        match self {
            Form::Hyprlang => format!("keyword device[{DEVICE}]:keybinds false"),
            Form::Lua => format!("eval hl.device({{ name = \"{DEVICE}\", keybinds = false }})"),
        }
    }
}

/// The Hyprland callbox runs under.
pub struct Hyprland {
    socket: PathBuf,
    /// The form it answers, once one has.
    form: Cell<Option<Form>>,
    warned: Cell<bool>,
}

impl Hyprland {
    /// The Hyprland this runs under, by its environment; `None` elsewhere.
    pub fn here() -> Option<Hyprland> {
        Hyprland::from_env(
            std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from),
            std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok(),
        )
    }

    fn from_env(runtime_dir: Option<PathBuf>, signature: Option<String>) -> Option<Hyprland> {
        let signature = signature.filter(|s| !s.is_empty())?;
        Some(Hyprland::at(socket(&runtime_dir?, &signature)))
    }

    pub fn at(socket: PathBuf) -> Hyprland {
        Hyprland {
            socket,
            form: Cell::new(None),
            warned: Cell::new(false),
        }
    }

    /// Has Hyprland match no bind against callbox's keyboard. Where it
    /// won't, says so once, and typing goes on as it would have.
    pub fn exempt(&self) {
        if let Err(why) = self.ask()
            && !self.warned.replace(true)
        {
            tracing::warn!(
                "Hyprland did not exempt callbox's keyboard from its binds ({why}), so a key still held while callbox types can fire a shortcut; declare the device rule as docs/linux.md says"
            );
        }
    }

    /// Asks in the form Hyprland answers; until one has, in each. Why not,
    /// when it won't.
    fn ask(&self) -> Result<(), String> {
        let forms = match self.form.get() {
            Some(form) => vec![form],
            None => Form::EACH.to_vec(),
        };
        let mut why = String::new();
        for form in forms {
            match request(&self.socket, &form.request()) {
                Ok(reply) if ok(&reply) => {
                    self.form.set(Some(form));
                    return Ok(());
                }
                Ok(reply) => why = reply.trim().lines().next().unwrap_or("").to_string(),
                Err(e) => return Err(format!("no answer: {e}")),
            }
        }
        Err(why)
    }
}

/// A request answers ok, or says what was wrong.
fn ok(reply: &str) -> bool {
    reply.trim() == "ok"
}

/// One request on Hyprland's socket, answered as it closes the connection.
fn request(socket: &Path, request: &str) -> std::io::Result<String> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.write_all(request.as_bytes())?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::sync::{Arc, Mutex};

    /// A Hyprland that answers each request with `answer`, keeping them.
    fn fake(
        answer: impl Fn(&str) -> &'static str + Send + 'static,
    ) -> (tempfile::TempDir, PathBuf, Arc<Mutex<Vec<String>>>) {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut request = String::new();
                stream.read_to_string(&mut request).unwrap();
                let reply = answer(&request);
                seen.lock().unwrap().push(request);
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        (dir, socket, requests)
    }

    const KEYWORD: &str = "keyword device[hl-virtual-keyboard-callbox]:keybinds false";
    const EVAL: &str =
        "eval hl.device({ name = \"hl-virtual-keyboard-callbox\", keybinds = false })";

    #[test]
    fn the_socket_is_in_the_runtime_dir_under_the_instance() {
        assert_eq!(
            socket(Path::new("/run/user/1000"), "abc_1"),
            PathBuf::from("/run/user/1000/hypr/abc_1/.socket.sock")
        );
    }

    #[test]
    fn hyprland_is_here_by_its_signature() {
        let runtime = Some(PathBuf::from("/run/user/1000"));
        assert!(Hyprland::from_env(runtime.clone(), Some("abc_1".into())).is_some());
        assert!(Hyprland::from_env(runtime.clone(), None).is_none());
        assert!(Hyprland::from_env(runtime, Some(String::new())).is_none());
        assert!(Hyprland::from_env(None, Some("abc_1".into())).is_none());
    }

    #[test]
    fn callbox_s_keyboard_is_exempted_from_binds_each_time() {
        let (_dir, socket, requests) = fake(|_| "ok");
        let hyprland = Hyprland::at(socket);
        hyprland.exempt();
        hyprland.exempt();
        assert_eq!(
            *requests.lock().unwrap(),
            vec![KEYWORD, KEYWORD],
            "again each burst, as a config reload drops the rule"
        );
    }

    #[test]
    fn under_a_lua_config_the_rule_is_set_in_lua() {
        let (_dir, socket, requests) = fake(|request| {
            if request.starts_with("eval ") {
                "ok"
            } else {
                "keyword can't work with non-legacy parsers. Use eval."
            }
        });
        let hyprland = Hyprland::at(socket);
        hyprland.exempt();
        assert_eq!(
            *requests.lock().unwrap(),
            vec![KEYWORD, EVAL],
            "each form, until one answers"
        );
        hyprland.exempt();
        assert_eq!(
            *requests.lock().unwrap(),
            vec![KEYWORD, EVAL, EVAL],
            "then the form that did"
        );
    }

    #[test]
    fn a_hyprland_that_will_not_does_not_stop_typing() {
        let (_dir, socket, requests) = fake(|_| "Invalid input: no space found");
        let hyprland = Hyprland::at(socket);
        hyprland.exempt();
        hyprland.exempt();
        assert_eq!(
            *requests.lock().unwrap(),
            vec![KEYWORD, EVAL, KEYWORD, EVAL],
            "each form, each time, until one answers"
        );
    }

    #[test]
    fn no_hyprland_answering_does_not_stop_typing() {
        let dir = tempfile::tempdir().unwrap();
        let hyprland = Hyprland::at(dir.path().join("gone"));
        hyprland.exempt();
    }
}
