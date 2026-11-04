#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
//! Hyprland matches its binds against the modifiers held on every
//! keyboard at once, so with Super still down after Super+D, the letters
//! voice types through its virtual keyboard are Super+letter to it, and
//! its binds fire: Super+W closes the window. While voice types, it puts
//! Hyprland in its `voice` submap, where no bind of the user's is matched,
//! and leaves it after, whatever happened; and as listen starts, should a
//! crash have left it there. The user declares the submap, with a way out
//! bound in it, as the README says. Apart from Linux so that it is tested
//! anywhere.

use std::cell::Cell;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The submap voice types in.
pub const SUBMAP: &str = "voice";

/// How long Hyprland gets to answer; it takes microseconds.
const PATIENCE: Duration = Duration::from_secs(2);

/// Hyprland's socket for the instance `signature`, as hyprctl finds it.
pub fn socket(runtime_dir: &Path, signature: &str) -> PathBuf {
    runtime_dir
        .join("hypr")
        .join(signature)
        .join(".socket.sock")
}

/// The two ways `dispatch` is written: hyprlang's, and under a Lua config
/// the Lua it stands for, where the hyprlang is an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Hyprlang,
    Lua,
}

impl Form {
    const EACH: [Form; 2] = [Form::Hyprlang, Form::Lua];

    fn request(self, submap: &str) -> String {
        match self {
            Form::Hyprlang => format!("dispatch submap {submap}"),
            Form::Lua => format!("dispatch hl.dsp.submap(\"{submap}\")"),
        }
    }
}

/// The Hyprland voice runs under.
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

    /// Leaves the submap: after a burst, and as listen starts, in case a
    /// crash left Hyprland in it.
    pub fn leave(&self) {
        if let Err(why) = self.dispatch("reset") {
            tracing::debug!("Hyprland did not leave the submap: {why}");
        }
    }

    /// Enters the submap for as long as what this returns lives. Where
    /// Hyprland won't, says so once, and typing goes on as it would have.
    pub fn enter(&self) -> Submap<'_> {
        match self.dispatch(SUBMAP) {
            Ok(()) => Submap {
                hyprland: Some(self),
            },
            Err(why) => {
                if !self.warned.replace(true) {
                    tracing::warn!(
                        "Hyprland did not enter the `{SUBMAP}` submap ({why}), so a key still held while voice types can fire a shortcut; declare the submap as the README says"
                    );
                }
                Submap { hyprland: None }
            }
        }
    }

    /// Asks for `submap`, in the form Hyprland answers; until one has,
    /// in each. Why not, when it won't.
    fn dispatch(&self, submap: &str) -> Result<(), String> {
        let forms = match self.form.get() {
            Some(form) => vec![form],
            None => Form::EACH.to_vec(),
        };
        let mut why = String::new();
        for form in forms {
            match request(&self.socket, &form.request(submap)) {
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

/// Hyprland in the submap, until dropped.
pub struct Submap<'a> {
    hyprland: Option<&'a Hyprland>,
}

impl Drop for Submap<'_> {
    fn drop(&mut self) {
        if let Some(hyprland) = self.hyprland {
            hyprland.leave();
        }
    }
}

/// `dispatch` answers ok, or says what was wrong.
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

    const ENTER: &str = "dispatch submap voice";
    const RESET: &str = "dispatch submap reset";
    const LUA_ENTER: &str = "dispatch hl.dsp.submap(\"voice\")";
    const LUA_RESET: &str = "dispatch hl.dsp.submap(\"reset\")";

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
    fn typing_enters_the_submap_and_leaves_it_after() {
        let (_dir, socket, requests) = fake(|_| "ok");
        let hyprland = Hyprland::at(socket);
        {
            let _typing = hyprland.enter();
            assert_eq!(*requests.lock().unwrap(), vec![ENTER]);
        }
        assert_eq!(*requests.lock().unwrap(), vec![ENTER, RESET]);
    }

    #[test]
    fn the_submap_is_left_even_when_typing_panics() {
        let (_dir, socket, requests) = fake(|_| "ok");
        let hyprland = Hyprland::at(socket);
        let typing = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _typing = hyprland.enter();
            panic!("the keyboard broke");
        }));
        assert!(typing.is_err());
        assert_eq!(*requests.lock().unwrap(), vec![ENTER, RESET]);
    }

    #[test]
    fn under_a_lua_config_dispatch_is_lua() {
        let (_dir, socket, requests) = fake(|request| {
            if request.contains("hl.dsp.submap") {
                "ok"
            } else {
                "error: [string \"return hl.dispatch(submap voice);\"]:1: ')' expected near 'voice'\n\n → Note: dispatch in lua is a shorthand for hl.dispatch(...), your syntax might need to be updated."
            }
        });
        let hyprland = Hyprland::at(socket);
        hyprland.leave();
        assert_eq!(
            *requests.lock().unwrap(),
            vec![RESET, LUA_RESET],
            "each form, until one answers"
        );
        drop(hyprland.enter());
        assert_eq!(
            *requests.lock().unwrap(),
            vec![RESET, LUA_RESET, LUA_ENTER, LUA_RESET],
            "then the form that did"
        );
    }

    #[test]
    fn a_missing_submap_does_not_stop_typing() {
        let (_dir, socket, requests) = fake(|request| {
            if request == RESET {
                "ok"
            } else {
                "Cannot set submap voice, submap doesn't exist (wasn't registered!)"
            }
        });
        let hyprland = Hyprland::at(socket);
        hyprland.leave();
        drop(hyprland.enter());
        drop(hyprland.enter());
        assert_eq!(
            *requests.lock().unwrap(),
            vec![RESET, ENTER, ENTER],
            "nothing entered, nothing to leave"
        );
    }

    #[test]
    fn no_hyprland_answering_does_not_stop_typing() {
        let dir = tempfile::tempdir().unwrap();
        let hyprland = Hyprland::at(dir.path().join("gone"));
        drop(hyprland.enter());
        hyprland.leave();
    }
}
