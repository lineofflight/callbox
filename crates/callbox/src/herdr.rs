//! The Herdr mod, built into the binary so it matches this callbox:
//! `callbox herdr install` writes its files to Herdr's home and checks
//! them with `herdr-app`, and `callbox herdr uninstall` removes them.

use crate::out;
use anyhow::{Context, bail};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs};

macro_rules! mod_file {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("../../../integrations/herdr/callbox/", $name)),
        )
    };
}

/// The mod's files, as `integrations/herdr/callbox/` has them.
pub const FILES: [(&str, &str); 2] = [mod_file!("main.js"), mod_file!("mod.json")];

/// Herdr's home: `$HERDR_APP_HOME`, else `~/.config/herdr-app`.
fn home() -> PathBuf {
    env::var_os("HERDR_APP_HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| common::paths::home().join(".config").join("herdr-app"))
}

/// Where the mod goes: `mods/callbox` in Herdr's home.
fn mod_dir() -> PathBuf {
    home().join("mods").join("callbox")
}

/// The `herdr-app` to check the mod with, if any.
enum Checker {
    /// `$HERDR_APP_BIN`, named outright, or Herdr's own on PATH.
    Run(PathBuf),
    /// One on PATH that isn't Herdr's own, which is never run.
    Foreign(PathBuf),
    Missing,
}

/// `$HERDR_APP_BIN`, else the `herdr-app` on PATH if it is Herdr's own.
fn checker() -> Checker {
    if let Some(bin) = env::var_os("HERDR_APP_BIN").filter(|bin| !bin.is_empty()) {
        return Checker::Run(bin.into());
    }
    match on_path("herdr-app") {
        Some(bin) if herdrs(&bin) => Checker::Run(bin),
        Some(bin) => Checker::Foreign(bin),
        None => Checker::Missing,
    }
}

/// The program `name` on PATH.
fn on_path(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join(name))
        .find(|file| file.is_file())
}

/// Whether `bin` is Herdr's own: on a Mac, signed by Herdr, as
/// `listen::focus::signed` checks it, since what callbox runs gets its
/// grants.
#[cfg(target_os = "macos")]
fn herdrs(bin: &Path) -> bool {
    fs::canonicalize(bin).is_ok_and(|bin| listen::focus::signed::herdr(&bin))
}

#[cfg(not(target_os = "macos"))]
fn herdrs(_: &Path) -> bool {
    true
}

/// A symlink in the mod's place is most likely a checkout linked in for
/// development: writing through it, or removing it, would touch the
/// checkout's own files.
fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

/// Writes the mod, or updates it, checks it, and says how to open it.
pub fn install() -> anyhow::Result<()> {
    let dir = mod_dir();
    put(&dir)?;
    match checker() {
        Checker::Run(bin) => check(&bin, &dir)?,
        Checker::Foreign(bin) => out!(
            "{} is not Herdr's own, so the mod was not checked.",
            bin.display()
        ),
        Checker::Missing => out!("herdr-app not found, so the mod was not checked."),
    }
    out!("Installed the callbox mod to {}.", dir.display());
    out!(r#"Open it once on each layout you use: herdr-app do mod.open '{{"name":"callbox"}}'"#);
    out!(
        "Or open callbox from the command palette (Cmd+Shift+P on macOS, Ctrl+Shift+P on Linux). It comes back with that layout from then on."
    );
    Ok(())
}

/// Writes the mod's files to `dir`, refusing a link there.
fn put(dir: &Path) -> anyhow::Result<()> {
    if is_symlink(dir) {
        bail!(
            "{} is a symlink, so it is left alone. Remove it to install a copy.",
            dir.display()
        );
    }
    fs::create_dir_all(dir).with_context(|| format!("can't create {}", dir.display()))?;
    for (name, text) in FILES {
        write(dir, name, text)
            .with_context(|| format!("can't write {}", dir.join(name).display()))?;
    }
    Ok(())
}

/// Writes `name` in `dir` by way of a file beside it renamed into place,
/// so Herdr never reads half of one, and a link there is replaced rather
/// than written through.
fn write(dir: &Path, name: &str, text: &str) -> std::io::Result<()> {
    let staged = dir.join(format!(".{name}.callbox"));
    fs::write(&staged, text)
        .and_then(|()| fs::rename(&staged, dir.join(name)))
        .inspect_err(|_| {
            let _ = fs::remove_file(&staged);
        })
}

/// Checks the mod in `dir` with `herdr-app check`, run as `bin`.
fn check(bin: &Path, dir: &Path) -> anyhow::Result<()> {
    let out = Command::new(bin)
        .arg("check")
        .arg(dir)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("can't run {}", bin.display()))?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    bail!("herdr-app check failed for {}: {said}", dir.display())
}

/// Removes the mod, unless a link is in its place.
pub fn uninstall() -> anyhow::Result<()> {
    let dir = mod_dir();
    let meta = match fs::symlink_metadata(&dir) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            out!("The callbox mod is not installed at {}.", dir.display());
            return Ok(());
        }
        Err(e) => return Err(e).with_context(|| format!("can't read {}", dir.display())),
    };
    if meta.file_type().is_symlink() {
        bail!(
            "{} is a symlink, so it is left alone. Remove the link yourself.",
            dir.display()
        );
    }
    if meta.is_dir() {
        fs::remove_dir_all(&dir)
    } else {
        fs::remove_file(&dir)
    }
    .with_context(|| format!("can't remove {}", dir.display()))?;
    out!("Removed the callbox mod from {}.", dir.display());
    Ok(())
}
