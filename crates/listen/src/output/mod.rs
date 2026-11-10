//! Typing the words into whatever has focus, as if from the keyboard. The
//! app in front is noted at each step, so a dictation stops rather than
//! type into another app you switched to.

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

pub trait Output: Send {
    /// The app in front, by an id that is stable while it runs; `None`
    /// where the system will not say.
    fn front(&self) -> Option<i64>;

    /// A password field has the keyboard: type nothing.
    fn secure(&self) -> bool;

    fn type_text(&mut self, text: &str) -> Result<()>;

    /// Its keystrokes carry no modifiers, whatever is held, so it may type
    /// while the dictation key is down. Elsewhere a held modifier could
    /// turn the words into shortcuts.
    fn ignores_held_keys(&self) -> bool {
        false
    }

    /// It can take back what it typed (`erase`) and step the cursor along
    /// it (`left`, `right`), to fix a dictation.
    fn erases(&self) -> bool {
        false
    }

    /// Take back `chars` characters before the cursor, as that many
    /// presses of Delete would, marked as its own as typed text is.
    fn erase(&mut self, _chars: usize) -> Result<()> {
        anyhow::bail!("this output cannot take back what it typed")
    }

    /// Step the cursor back `chars` characters, as the left arrow would.
    fn left(&mut self, _chars: usize) -> Result<()> {
        anyhow::bail!("this output cannot step along what it typed")
    }

    /// Step the cursor on `chars` characters, as the right arrow would.
    fn right(&mut self, _chars: usize) -> Result<()> {
        anyhow::bail!("this output cannot step along what it typed")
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
