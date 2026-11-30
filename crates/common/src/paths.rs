//! Where callbox keeps its files. callbox reads no variable of its own for a
//! path: a test moves every file by pointing `HOME` (on Windows also
//! `USERPROFILE` and `LOCALAPPDATA`) at a temporary directory and
//! removing the `XDG_*` variables, which win over it where they apply.

use crate::Os;
use std::ffi::OsString;
use std::path::PathBuf;

const NAME: &str = "callbox";

/// Every directory callbox uses, and the daemon's socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// `$XDG_CONFIG_HOME/callbox`, else `~/.config/callbox`, on every system,
    /// so a dotfiles repository can carry it.
    pub config: PathBuf,
    /// `$XDG_DATA_HOME/callbox`, else `~/.local/share/callbox`, on every
    /// system: history and stats, out of Caches, which a Mac may clear.
    pub data: PathBuf,
    /// `voices` in the data directory: a directory for each of the user's
    /// own voices, which say lists beside its own.
    pub voices: PathBuf,
    /// The system's cache directory: `~/Library/Caches/callbox` on a Mac,
    /// `$XDG_CACHE_HOME/callbox` on Linux, `%LOCALAPPDATA%\callbox\cache` on
    /// Windows.
    pub cache: PathBuf,
    /// `~/Library/Logs/callbox` on a Mac, `logs` beside the cache elsewhere.
    pub logs: PathBuf,
    /// The daemon's socket: in `$XDG_RUNTIME_DIR` on Linux where there is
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
            Os::Linux => xdg("XDG_RUNTIME_DIR").map(|dir| dir.join("callbox.sock")),
            Os::Mac | Os::Windows => None,
        }
        .unwrap_or_else(|| cache.join("callbox.sock"));

        Paths {
            config,
            voices: data.join("voices"),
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

/// The user's own voices, a directory each.
pub fn voices_dir() -> PathBuf {
    Paths::here().voices
}

pub fn db_file() -> PathBuf {
    data_dir().join("callbox.db")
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

    /// `dir`, absolute on this OS: as given on Unix, and on Windows, where
    /// a path with no drive is not absolute, on `C:`. Expectations are
    /// built with `join`, so each test runs wherever the tests do.
    fn abs(dir: &str) -> String {
        if cfg!(windows) {
            format!("C:{}", dir.replace('/', "\\"))
        } else {
            dir.to_string()
        }
    }

    #[test]
    fn a_mac_keeps_its_files_where_the_two_tools_did() {
        let p = Paths::resolve(Os::Mac, env(&[("HOME", "/Users/me")]));
        let home = Path::new("/Users/me");
        assert_eq!(p.config, home.join(".config").join("callbox"));
        assert_eq!(p.data, home.join(".local").join("share").join("callbox"));
        assert_eq!(p.voices, p.data.join("voices"));
        assert_eq!(p.cache, home.join("Library").join("Caches").join("callbox"));
        assert_eq!(p.logs, home.join("Library").join("Logs").join("callbox"));
        assert_eq!(p.socket, p.cache.join("callbox.sock"));
    }

    #[test]
    fn xdg_variables_move_them() {
        let p = Paths::resolve(
            Os::Linux,
            env(&[
                ("HOME", "/home/me"),
                ("XDG_CONFIG_HOME", &abs("/x/config")),
                ("XDG_DATA_HOME", &abs("/x/data")),
                ("XDG_CACHE_HOME", &abs("/x/cache")),
                ("XDG_RUNTIME_DIR", &abs("/run/user/1")),
            ]),
        );
        assert_eq!(p.config, Path::new(&abs("/x/config")).join("callbox"));
        assert_eq!(p.data, Path::new(&abs("/x/data")).join("callbox"));
        assert_eq!(
            p.voices,
            Path::new(&abs("/x/data")).join("callbox").join("voices")
        );
        assert_eq!(p.cache, Path::new(&abs("/x/cache")).join("callbox"));
        assert_eq!(p.logs, p.cache.join("logs"));
        assert_eq!(
            p.socket,
            Path::new(&abs("/run/user/1")).join("callbox.sock")
        );
    }

    #[test]
    fn a_mac_reads_xdg_for_config_and_data_only() {
        let p = Paths::resolve(
            Os::Mac,
            env(&[
                ("HOME", "/Users/me"),
                ("XDG_CONFIG_HOME", &abs("/x/config")),
                ("XDG_CACHE_HOME", &abs("/x/cache")),
            ]),
        );
        assert_eq!(p.config, Path::new(&abs("/x/config")).join("callbox"));
        assert_eq!(
            p.cache,
            Path::new("/Users/me")
                .join("Library")
                .join("Caches")
                .join("callbox")
        );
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
        let home = Path::new("/home/me");
        assert_eq!(p.config, home.join(".config").join("callbox"));
        assert_eq!(p.data, home.join(".local").join("share").join("callbox"));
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
                .join("callbox")
                .join("cache")
        );
        assert_eq!(
            p.logs,
            Path::new(r"C:\Users\me\AppData\Local")
                .join("callbox")
                .join("logs")
        );
        assert_eq!(
            p.config,
            Path::new(r"C:\Users\me").join(".config").join("callbox")
        );
    }
}
