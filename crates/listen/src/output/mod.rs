//! Typing the words into whatever has focus, as if from the keyboard. The
//! app in front is noted as a dictation starts, so it is not typed into
//! another app you switched to.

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
mod macos;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(windows)]
mod windows;

/// Marks the keystrokes listen types, so its own key watcher can tell
/// them from the user's.
pub const TYPED_MARK: i64 = 0x4449_4354; // "DICT"

/// Where live mode is pinned as it begins: a window, as `Output::front`
/// names it, and, where that is Herdr's, the terminal with focus in it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Target {
    pub window: Option<i64>,
    pub terminal: Option<String>,
}

pub trait Output: Send {
    /// The app in front, by an id that is stable while it runs; `None`
    /// where the system will not say.
    fn front(&self) -> Option<i64>;

    /// What live mode is pinned to as it begins: the window in front,
    /// passing over callbox's own, as its menu bar's menu that turned it
    /// on, and in Herdr the terminal with focus (see `crate::focus`).
    fn target(&self) -> Target {
        Target {
            window: self.front(),
            terminal: None,
        }
    }

    /// The folder the app in front works in, as a terminal's directory or
    /// that of an editor's open file, for the vocabulary of the project
    /// it is under (see `crate::focus`); `None` where the system will not
    /// say, or not in time: asking never holds a dictation up for longer
    /// than `focus::BUDGET`.
    fn folder(&self) -> Option<PathBuf> {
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
