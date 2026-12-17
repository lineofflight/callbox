//! Why a dictation or a turn of live mode typed nothing, or the key
//! started none, for the window shown while you dictate to say for a few
//! seconds: only when nothing came of it at all, so it never looks as if
//! callbox missed you when it did not. A reason, never the words. It
//! reaches the menu bar through `callbox now --json`, which words it.

use serde::{Deserialize, Serialize};

/// Why nothing was typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The window it began in did not come back to the front, or the one
    /// in front could not be told.
    Window,
    /// No window of an app in `live_apps` was there for a turn of live
    /// mode.
    App,
    /// Secure input had the keyboard: a password field, or an app that
    /// holds it for good (`crate::secure`), named in `held`.
    Secure,
    /// Typing failed.
    Typing,
    /// The recogniser failed.
    Recogniser,
    /// Every sample the microphone sent was exactly zero, as a muted one,
    /// the wrong one, or one whose grant was taken back sends.
    Silence,
    /// The key started no dictation, as secure input lasts: the app
    /// holding it is named in `held`.
    Blocked,
}

/// One notice. `n` counts them, so one like the last is told too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub n: u64,
    pub why: Why,
    /// The words were kept in history, which the menu lists.
    #[serde(default)]
    pub kept: bool,
    /// Who holds secure input, as `secure::Held::words` says it, where it
    /// lasts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<String>,
}
