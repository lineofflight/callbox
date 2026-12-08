//! Why a dictation or a turn of live mode typed nothing, for the window
//! shown while you dictate to say for a few seconds: only when nothing
//! came of it at all, so it never looks as if callbox missed you when it
//! did not. A reason, never the words. It reaches the menu bar through
//! `callbox now --json`, which words it.

use serde::{Deserialize, Serialize};

/// Why nothing was typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The window it began in did not come back to the front, or the one
    /// in front could not be told.
    Window,
    /// A password field had the keyboard.
    Password,
    /// Typing failed.
    Typing,
    /// The recogniser failed.
    Recogniser,
    /// Every sample the microphone sent was exactly zero, as a muted one,
    /// the wrong one, or one whose grant was taken back sends.
    Silence,
}

/// One notice. `n` counts them, so one like the last is told too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub n: u64,
    pub why: Why,
    /// The words were kept in history, which the menu lists.
    #[serde(default)]
    pub kept: bool,
}
