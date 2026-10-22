//! Where voice keeps its files. voice reads no variable of its own for a
//! path: a test moves every file by pointing `HOME` (on Windows also
//! `USERPROFILE` and `LOCALAPPDATA`) at a temporary directory and
//! removing the `XDG_*` variables, which win over it where they apply.

use crate::Os;
use std::ffi::OsString;
use std::path::PathBuf;

const NAME: &str = "voice";

/// Every directory voice uses, and listen's socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// `$XDG_CONFIG_HOME/voice`, else `~/.config/voice`, on every system,
    /// so a dotfiles repository can carry it.
    pub config: PathBuf,
    /// `$XDG_DATA_HOME/voice`, else `~/.local/share/voice`, on every
    /// system: history and stats, out of Caches, which a Mac may clear.
    pub data: PathBuf,
    /// The system's cache directory: `~/Library/Caches/voice` on a Mac,
    /// `$XDG_CACHE_HOME/voice` on Linux, `%LOCALAPPDATA%\voice\cache` on
    /// Windows.
    pub cache: PathBuf,
    /// `~/Library/Logs/voice` on a Mac, `logs` beside the cache elsewhere.
    pub logs: PathBuf,
    /// listen's socket: in `$XDG_RUNTIME_DIR` on Linux where there is
    /// one, else in the cache directory.
    pub socket: PathBuf,
}

impl Paths {
    /// The paths on `os`, with `var` as its environment.
    pub fn resolve(os: Os, var: impl Fn(&str) -> Option<OsString>) -> Paths {
        let home = home_in(&var);
        // The XDG specification ignores a relative path, as an empty one is.
        let xdg = |name: &str| var(name).map(PathBuf::from).filter(|dir| dir.is_absolute());

        let config = xdg("XDG_CONFIG_HOME")
            .unwrap_or_else(|| home.join(".config"))
            .join(NAME);
        let data = xdg("XDG_DATA_HOME")
            .unwrap_or_else(|| home.join(".local").join("share"))
            .join(NAME);
        let (cache, logs) = match os {
            Os::Mac => {
                let library = home.join("Library");
                (
                    library.join("Caches").join(NAME),
                    library.join("Logs").join(NAME),
                )
            }
            Os::Linux => {
                let cache = xdg("XDG_CACHE_HOME")
                    .unwrap_or_else(|| home.join(".cache"))
                    .join(NAME);
                let logs = cache.join("logs");
                (cache, logs)
            }
            Os::Windows => {
                let local = var("LOCALAPPDATA")
                    .filter(|dir| !dir.is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| home.join("AppData").join("Local"))
                    .join(NAME);
                (local.join("cache"), local.join("logs"))
            }
        };
        let socket = match os {
            Os::Linux => xdg("XDG_RUNTIME_DIR").map(|dir| dir.join("voice-listen.sock")),
            Os::Mac | Os::Windows => None,
        }
        .unwrap_or_else(|| cache.join("listen.sock"));

        Paths {
            config,
            data,
            cache,
            logs,
            socket,
        }
    }

    /// The paths on this system, in this process's environment.
    pub fn here() -> Paths {
        Paths::resolve(Os::HERE, |name| std::env::var_os(name))
    }
}

/// The home directory in `var`'s environment: `HOME`, else `USERPROFILE`,
/// else the current directory.
fn home_in(var: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    var("HOME")
        .or_else(|| var("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The home directory every path here is under, and `~` stands for.
pub fn home() -> PathBuf {
    home_in(|name| std::env::var_os(name))
}

pub fn config_dir() -> PathBuf {
    Paths::here().config
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.toml")
}

/// The vocabulary say and listen share, beside `config.toml`.
pub fn vocabulary_file() -> PathBuf {
    config_dir().join("vocabulary.txt")
}

pub fn data_dir() -> PathBuf {
    Paths::here().data
}

pub fn db_file() -> PathBuf {
    data_dir().join("voice.db")
}

pub fn history_file() -> PathBuf {
    data_dir().join("history.txt")
}

pub fn cache_dir() -> PathBuf {
    Paths::here().cache
}

pub fn log_dir() -> PathBuf {
    Paths::here().logs
}

pub fn socket() -> PathBuf {
    Paths::here().socket
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::Path;

    /// An environment holding only `vars`.
    fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let vars: HashMap<String, OsString> = vars
            .iter()
            .map(|&(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        move |name| vars.get(name).cloned()
    }

    #[test]
    fn a_mac_keeps_its_files_where_the_two_tools_did() {
        let p = Paths::resolve(Os::Mac, env(&[("HOME", "/Users/me")]));
        assert_eq!(p.config, PathBuf::from("/Users/me/.config/voice"));
        assert_eq!(p.data, PathBuf::from("/Users/me/.local/share/voice"));
        assert_eq!(p.cache, PathBuf::from("/Users/me/Library/Caches/voice"));
        assert_eq!(p.logs, PathBuf::from("/Users/me/Library/Logs/voice"));
        assert_eq!(
            p.socket,
            PathBuf::from("/Users/me/Library/Caches/voice/listen.sock")
        );
    }

    #[test]
    fn xdg_and_voice_variables_move_them() {
        let p = Paths::resolve(
            Os::Linux,
            env(&[
                ("HOME", "/home/me"),
                ("XDG_CONFIG_HOME", "/x/config"),
                ("XDG_DATA_HOME", "/x/data"),
                ("XDG_CACHE_HOME", "/x/cache"),
                ("XDG_RUNTIME_DIR", "/run/user/1"),
            ]),
        );
        assert_eq!(p.config, PathBuf::from("/x/config/voice"));
        assert_eq!(p.data, PathBuf::from("/x/data/voice"));
        assert_eq!(p.cache, PathBuf::from("/x/cache/voice"));
        assert_eq!(p.logs, PathBuf::from("/x/cache/voice/logs"));
        assert_eq!(p.socket, PathBuf::from("/run/user/1/voice-listen.sock"));
    }

    #[test]
    fn a_mac_reads_xdg_for_config_and_data_only() {
        let p = Paths::resolve(
            Os::Mac,
            env(&[
                ("HOME", "/Users/me"),
                ("XDG_CONFIG_HOME", "/x/config"),
                ("XDG_CACHE_HOME", "/x/cache"),
            ]),
        );
        assert_eq!(p.config, PathBuf::from("/x/config/voice"));
        assert_eq!(p.cache, PathBuf::from("/Users/me/Library/Caches/voice"));
    }

    #[test]
    fn an_empty_or_relative_xdg_variable_is_ignored() {
        let p = Paths::resolve(
            Os::Linux,
            env(&[
                ("HOME", "/home/me"),
                ("XDG_CONFIG_HOME", "rel"),
                ("XDG_DATA_HOME", ""),
            ]),
        );
        assert_eq!(p.config, PathBuf::from("/home/me/.config/voice"));
        assert_eq!(p.data, PathBuf::from("/home/me/.local/share/voice"));
    }

    #[test]
    fn windows_keeps_its_cache_and_logs_under_local_app_data() {
        let p = Paths::resolve(
            Os::Windows,
            env(&[
                ("USERPROFILE", r"C:\Users\me"),
                ("LOCALAPPDATA", r"C:\Users\me\AppData\Local"),
            ]),
        );
        assert_eq!(
            p.cache,
            Path::new(r"C:\Users\me\AppData\Local")
                .join("voice")
                .join("cache")
        );
        assert_eq!(
            p.logs,
            Path::new(r"C:\Users\me\AppData\Local")
                .join("voice")
                .join("logs")
        );
        assert_eq!(
            p.config,
            Path::new(r"C:\Users\me").join(".config").join("voice")
        );
    }
}
