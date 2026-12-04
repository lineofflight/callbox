//! `callbox herdr install` and `callbox herdr uninstall`, run with a home
//! and a Herdr home of their own and a fake `herdr-app` that logs its
//! calls, so nothing of the user's Herdr is read or written.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

/// The mod in this checkout.
const SOURCE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../integrations/herdr/callbox"
);

/// The variables that would move callbox's files out from under its home,
/// as `tests/cli.rs` has them.
const XDG: [&str; 4] = [
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
];

struct Env {
    dir: TempDir,
}

impl Env {
    fn new() -> Env {
        let env = Env {
            dir: tempfile::tempdir().unwrap(),
        };
        fs::create_dir_all(env.home()).unwrap();
        fs::create_dir_all(env.empty_path()).unwrap();
        fs::create_dir_all(env.path("bin")).unwrap();
        env.script(
            "bin/herdr-app",
            &format!("echo \"$*\" >>'{}'", env.log().display()),
        );
        env.script(
            "failing-herdr-app",
            &format!(
                "echo \"$*\" >>'{}'\necho 'error: bad mod' >&2\nexit 1",
                env.log().display()
            ),
        );
        env
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn home(&self) -> PathBuf {
        self.path("home")
    }

    /// A PATH with no `herdr-app` on it.
    fn empty_path(&self) -> PathBuf {
        self.path("empty")
    }

    /// The fake `herdr-app`, which logs its arguments and succeeds.
    fn herdr_app(&self) -> PathBuf {
        self.path("bin/herdr-app")
    }

    fn log(&self) -> PathBuf {
        self.path("herdr-app.log")
    }

    /// The lines the fake `herdr-app` was called with.
    fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.log())
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    fn script(&self, name: &str, body: &str) {
        let path = self.path(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Herdr's home, as `HERDR_APP_HOME` names it.
    fn herdr_home(&self) -> PathBuf {
        self.path("herdr")
    }

    fn mod_dir(&self) -> PathBuf {
        self.herdr_home().join("mods/callbox")
    }

    /// `callbox herdr <args>`, checking with the fake `herdr-app`.
    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_callbox"));
        cmd.arg("herdr")
            .args(args)
            .current_dir(self.dir.path())
            .env("HOME", self.home())
            .env("HERDR_APP_HOME", self.herdr_home())
            .env("HERDR_APP_BIN", self.herdr_app())
            .env("PATH", self.empty_path())
            .env("CALLBOX_PORT", free_port().to_string());
        for var in XDG {
            cmd.env_remove(var);
        }
        cmd
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "callbox herdr {args:?} failed: {}",
            stderr(&out)
        );
        String::from_utf8(out.stdout).unwrap()
    }
}

/// A port nothing listens on: bound and released at once.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// The mod's files in this checkout: all but what an editor setup leaves
/// beside them, which git ignores.
fn runtime_files() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(SOURCE)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|name| {
            !name.starts_with('.') && !name.ends_with(".d.ts") && name != "jsconfig.json"
        })
        .collect();
    names.sort();
    names
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn assert_installed(dir: &Path) {
    assert_eq!(names(dir), runtime_files());
    for name in runtime_files() {
        assert_eq!(
            fs::read(dir.join(&name)).unwrap(),
            fs::read(Path::new(SOURCE).join(&name)).unwrap(),
            "{name} differs from the checkout's"
        );
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn the_built_in_files_are_the_mod_s_files() {
    let mut built_in: Vec<String> = callbox::herdr::FILES
        .iter()
        .map(|(name, _)| name.to_string())
        .collect();
    built_in.sort();
    assert_eq!(built_in, runtime_files());
    assert_eq!(runtime_files(), ["main.js", "mod.json"]);
}

#[test]
fn install_writes_the_mod_and_checks_it() {
    let env = Env::new();
    let out = env.ok(&["install"]);
    assert_installed(&env.mod_dir());
    assert_eq!(
        names(&env.herdr_home()),
        ["mods"],
        "wrote more than the mod"
    );
    assert_eq!(names(&env.herdr_home().join("mods")), ["callbox"]);
    assert_eq!(env.calls(), [format!("check {}", env.mod_dir().display())]);
    assert!(out.contains(&env.mod_dir().display().to_string()), "{out}");
    assert!(
        out.contains(r#"herdr-app do mod.open '{"name":"callbox"}'"#),
        "{out}"
    );
    assert!(out.contains("each layout"), "{out}");
    assert!(!env.home().join(".config").exists(), "wrote under HOME");
}

#[test]
fn install_goes_under_home_without_herdr_app_home() {
    let env = Env::new();
    let out = env
        .command(&["install"])
        .env_remove("HERDR_APP_HOME")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let dir = env.home().join(".config/herdr-app/mods/callbox");
    assert_installed(&dir);
    assert!(!env.herdr_home().exists());
    assert_eq!(env.calls(), [format!("check {}", dir.display())]);
}

#[test]
fn install_updates_a_copy_in_place() {
    let env = Env::new();
    env.ok(&["install"]);
    fs::write(env.mod_dir().join("main.js"), "stale").unwrap();
    fs::remove_file(env.mod_dir().join("mod.json")).unwrap();
    fs::write(env.mod_dir().join("jsconfig.json"), "{}").unwrap();
    env.ok(&["install"]);
    for name in runtime_files() {
        assert_eq!(
            fs::read(env.mod_dir().join(&name)).unwrap(),
            fs::read(Path::new(SOURCE).join(&name)).unwrap(),
            "{name} was not updated"
        );
    }
    assert_eq!(
        fs::read_to_string(env.mod_dir().join("jsconfig.json")).unwrap(),
        "{}",
        "what else is there is left alone"
    );
    assert_eq!(env.calls().len(), 2);
}

#[test]
fn install_replaces_a_linked_file_without_writing_through_it() {
    let env = Env::new();
    env.ok(&["install"]);
    let elsewhere = env.path("main.js");
    fs::write(&elsewhere, "the checkout's").unwrap();
    let main = env.mod_dir().join("main.js");
    fs::remove_file(&main).unwrap();
    symlink(&elsewhere, &main).unwrap();
    env.ok(&["install"]);
    assert_eq!(fs::read_to_string(&elsewhere).unwrap(), "the checkout's");
    assert!(
        !fs::symlink_metadata(&main)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_installed(&env.mod_dir());
}

#[test]
fn install_skips_the_check_without_herdr_app() {
    let env = Env::new();
    let out = env
        .command(&["install"])
        .env_remove("HERDR_APP_BIN")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("not checked"), "{stdout}");
    assert_installed(&env.mod_dir());
}

/// The `herdr-app` on PATH is run only if it is Herdr's own: on a Mac,
/// signed by Herdr, which a script is not.
#[test]
fn install_checks_with_herdr_s_own_herdr_app_on_path() {
    let env = Env::new();
    let out = env
        .command(&["install"])
        .env_remove("HERDR_APP_BIN")
        .env("PATH", env.path("bin"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert_installed(&env.mod_dir());
    let stdout = String::from_utf8_lossy(&out.stdout);
    if cfg!(target_os = "macos") {
        assert!(env.calls().is_empty(), "{:?}", env.calls());
        assert!(stdout.contains("not checked"), "{stdout}");
        assert!(
            stdout.contains(&env.herdr_app().display().to_string()),
            "{stdout}"
        );
    } else {
        assert_eq!(env.calls(), [format!("check {}", env.mod_dir().display())]);
    }
}

#[test]
fn install_fails_when_the_check_fails() {
    let env = Env::new();
    let out = env
        .command(&["install"])
        .env("HERDR_APP_BIN", env.path("failing-herdr-app"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("check failed"), "{}", stderr(&out));
    assert!(stderr(&out).contains("bad mod"), "{}", stderr(&out));
    assert!(!String::from_utf8_lossy(&out.stdout).contains("Installed"));
}

#[test]
fn install_fails_when_herdr_app_bin_is_missing() {
    let env = Env::new();
    let out = env
        .command(&["install"])
        .env("HERDR_APP_BIN", env.path("nowhere"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("nowhere"), "{}", stderr(&out));
}

/// A checkout linked in for development, with a file of its own.
fn link_checkout(env: &Env) -> PathBuf {
    let checkout = env.path("checkout");
    fs::create_dir_all(&checkout).unwrap();
    fs::write(checkout.join("main.js"), "the checkout's").unwrap();
    fs::create_dir_all(env.mod_dir().parent().unwrap()).unwrap();
    symlink(&checkout, env.mod_dir()).unwrap();
    checkout
}

fn assert_link_left_alone(env: &Env, checkout: &Path) {
    assert!(
        fs::symlink_metadata(env.mod_dir())
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_link(env.mod_dir()).unwrap(), checkout);
    assert_eq!(names(checkout), ["main.js"]);
    assert_eq!(
        fs::read_to_string(checkout.join("main.js")).unwrap(),
        "the checkout's"
    );
}

#[test]
fn install_refuses_a_linked_mod_folder() {
    let env = Env::new();
    let checkout = link_checkout(&env);
    let out = env.run(&["install"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("symlink"), "{}", stderr(&out));
    assert!(out.stdout.is_empty());
    assert_link_left_alone(&env, &checkout);
    assert!(env.calls().is_empty());
}

#[test]
fn uninstall_removes_the_mod() {
    let env = Env::new();
    env.ok(&["install"]);
    let out = env.ok(&["uninstall"]);
    assert!(!env.mod_dir().exists());
    assert!(env.herdr_home().join("mods").exists());
    assert!(out.contains(&env.mod_dir().display().to_string()), "{out}");
}

#[test]
fn uninstall_goes_under_home_without_herdr_app_home() {
    let env = Env::new();
    for args in [["install"], ["uninstall"]] {
        let out = env
            .command(&args)
            .env_remove("HERDR_APP_HOME")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", stderr(&out));
    }
    let mods = env.home().join(".config/herdr-app/mods");
    assert!(mods.exists());
    assert!(!mods.join("callbox").exists());
}

#[test]
fn uninstall_without_the_mod_succeeds() {
    let env = Env::new();
    let out = env.ok(&["uninstall"]);
    assert!(out.contains("not installed"), "{out}");
    env.ok(&["install"]);
    env.ok(&["uninstall"]);
    let out = env.ok(&["uninstall"]);
    assert!(out.contains("not installed"), "{out}");
    assert!(!env.mod_dir().exists());
}

#[test]
fn uninstall_refuses_a_linked_mod_folder() {
    let env = Env::new();
    let checkout = link_checkout(&env);
    let out = env.run(&["uninstall"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("symlink"), "{}", stderr(&out));
    assert_link_left_alone(&env, &checkout);
}

#[test]
fn a_bad_herdr_command_prints_usage() {
    let env = Env::new();
    for args in [
        &[][..],
        &["nonsense"],
        &["install", "extra"],
        &["uninstall", "extra"],
    ] {
        let out = env.run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(
            stderr(&out).contains("Usage: callbox herdr"),
            "{args:?}: {}",
            stderr(&out)
        );
    }
    assert!(!env.herdr_home().exists());
    assert!(env.calls().is_empty());
}
