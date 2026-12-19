//! Typing the words into whatever has focus, as if from the keyboard. The
//! app in front is noted as a dictation starts, so it is not typed into
//! another app you switched to.

use crate::terminal::Terminal;
use anyhow::Result;
use std::io::Write;
use std::path::PathBuf;

#[cfg(any(target_os = "linux", all(test, unix)))]
mod hyprland;
#[cfg(any(target_os = "linux", test))]
mod keymap;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(windows)]
mod windows;

/// Marks the keystrokes listen types, so its own key watcher can tell
/// them from the user's.
pub const TYPED_MARK: i64 = 0x4449_4354; // "DICT"

pub trait Output: Send {
    /// The app in front, by an id that is stable while it runs; `None`
    /// where the system will not say.
    fn front(&self) -> Option<i64>;

    /// The window in front, for live mode, passing over callbox's own, as
    /// its menu bar's menu that turned it on.
    fn front_other(&self) -> Option<i64> {
        self.front()
    }

    /// Bring `window`, as `front` names one, and its app to the front:
    /// whether it is still there to be. Where the system will not, never.
    fn raise(&self, _window: i64) -> bool {
        false
    }

    /// The folder the app in front works in, as a terminal's directory or
    /// that of an editor's open file, for the vocabulary of the project
    /// it is under (see `crate::focus`); `None` where the system will not
    /// say, or not in time: asking never holds a dictation up for longer
    /// than `focus::BUDGET`.
    fn folder(&self) -> Option<PathBuf> {
        None
    }

    /// As `folder`, of the app `window` is of, in front or not.
    fn folder_of(&self, _window: i64) -> Option<PathBuf> {
        None
    }

    /// Whether `window` is of an app in `apps`, by name (`named`), and not
    /// callbox's own. Where the system will not say whose a window is,
    /// none is.
    fn of_app(&self, _window: i64, _apps: &[String]) -> bool {
        false
    }

    /// The topmost window on screen that is `of_app`.
    fn front_of(&self, _apps: &[String]) -> Option<i64> {
        None
    }

    /// Whether `window` is closed, or its app has quit: only where the
    /// system says so, never as it does not answer.
    fn gone(&self, _window: i64) -> bool {
        false
    }

    /// The terminal with focus in `window`, where its app takes the words
    /// of a dictation, a turn of live mode if `live`, without the keyboard
    /// (`crate::terminal`): in front or not.
    fn terminal(&self, _window: i64, _live: bool) -> Option<Box<dyn Terminal>> {
        None
    }

    /// A password field has the keyboard: type nothing.
    fn secure(&self) -> bool;

    fn type_text(&mut self, text: &str) -> Result<()>;

    /// Its keystrokes carry no modifiers, whatever is held, so it may type
    /// while the dictation key is down. Elsewhere a held modifier could
    /// turn the words into shortcuts.
    fn ignores_held_keys(&self) -> bool {
        false
    }

    /// It can take back what it typed (`erase`), to join a dictation to
    /// the one before it.
    fn erases(&self) -> bool {
        false
    }

    /// Take back `chars` characters before the cursor, as that many
    /// presses of Delete would, marked as its own as typed text is.
    fn erase(&mut self, _chars: usize) -> Result<()> {
        anyhow::bail!("this output cannot take back what it typed")
    }

    /// Press Return, marked as its own as typed text is: live mode sends
    /// each turn so. Key dictations never press it.
    fn enter(&mut self) -> Result<()> {
        anyhow::bail!("this output cannot press Return")
    }
}

/// The system's own keyboard.
pub fn system() -> Result<Box<dyn Output>> {
    #[cfg(target_os = "macos")]
    return Ok(Box::new(macos::Keyboard::new()?));
    #[cfg(target_os = "linux")]
    return linux::system();
    #[cfg(windows)]
    return Ok(Box::new(windows::Keyboard::new()?));
    #[allow(unreachable_code)]
    {
        anyhow::bail!("no keyboard to type with on this system")
    }
}

/// Whether `program`, an app's executable, is of an app in `apps`: named,
/// in any case, as the bundle it is in, `Visual Studio Code` for
/// `Visual Studio Code.app/Contents/MacOS/Electron`, or as itself.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn named(program: &std::path::Path, apps: &[String]) -> bool {
    let bundle = program
        .ancestors()
        .find(|path| path.extension().is_some_and(|ext| ext == "app"));
    let names = [
        bundle.and_then(|bundle| bundle.file_stem()),
        program.file_name(),
    ];
    names.into_iter().flatten().any(|name| {
        let name = name.to_string_lossy().to_lowercase();
        apps.iter().any(|app| app.to_lowercase() == name)
    })
}

/// Appends what would be typed to a file: for tests, and for trying
/// dictation without letting it type.
pub struct Capture {
    path: PathBuf,
}

impl Capture {
    pub fn new(path: PathBuf) -> Capture {
        Capture { path }
    }
}

impl Output for Capture {
    fn front(&self) -> Option<i64> {
        Some(0)
    }

    fn secure(&self) -> bool {
        false
    }

    fn type_text(&mut self, text: &str) -> Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(text.as_bytes())?;
        Ok(())
    }

    fn ignores_held_keys(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::named;
    use std::path::Path;

    /// An app is named as its bundle or its executable, in any case, whole.
    #[test]
    fn an_app_is_named_as_its_bundle_or_its_executable() {
        let is = |program: &str, app: &str| named(Path::new(program), &[app.to_string()]);
        let code = "/Applications/Visual Studio Code.app/Contents/MacOS/Electron";
        assert!(is(code, "Visual Studio Code"));
        assert!(is(code, "visual studio code"));
        assert!(is(code, "electron"));
        assert!(!is(code, "Visual Studio"));
        assert!(!is(code, "MacOS"));
        assert!(!is(code, "Applications"));
        assert!(is("/Applications/Zed.app/Contents/MacOS/zed", "ZED"));
        assert!(is("/Applications/ÉCRAN.app/Contents/MacOS/x", "écran"));
        assert!(is("/usr/local/bin/alacritty", "Alacritty"));
        // An app inside another is not the other.
        let nested = "/Applications/Xcode.app/Contents/Applications/Simulator.app/Contents/MacOS/x";
        assert!(is(nested, "Simulator"));
        assert!(!is(nested, "Xcode"));
        let herdr = Path::new("/Applications/Herdr.app/Contents/MacOS/Herdr");
        assert!(named(herdr, &["Zed".into(), "Herdr".into()]));
        assert!(!named(herdr, &["Zed".into()]));
        assert!(!named(herdr, &[]));
    }
}
