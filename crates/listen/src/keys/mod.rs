//! Watching the one key. Each platform reports the key going down and up,
//! another key pressed while it is down or while dictation runs, and Esc,
//! which it swallows while dictation runs so it does not also reach the
//! agent (where Esc interrupts it).

use crate::config::Key;
use anyhow::Result;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::Sender;
use std::time::Instant;

#[cfg(any(windows, test))]
mod decide_windows;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

/// Whether callbox watches the key itself, as on a Mac and on Windows. On
/// Linux the compositor binds it to `callbox key`, so the key set is not
/// read there, and the screen, `callbox config` and the status say so.
pub const OWN: bool = !cfg!(target_os = "linux");

/// The key as the status names it: the one set, or, where the key is
/// not callbox's `own`, the compositor's bind.
pub fn named(key: Key, own: bool) -> String {
    if own {
        key.name().to_string()
    } else {
        "your compositor's bind".to_string()
    }
}

/// What `callbox dictation on` says once dictation is on: which key to hold, or
/// where the key is not callbox's `own`, that the compositor binds it.
pub fn ready(key: Key, own: bool) -> String {
    if own {
        format!("dictation ready: hold {} to dictate", key.label())
    } else {
        "dictation ready: hold the key your compositor binds to callbox key".to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    Down,
    Up,
    /// Another key went down while the key was down or dictation ran.
    Other,
    Escape,
}

/// Watches the key until dropped.
pub struct Listener {
    #[allow(dead_code)]
    inner: Box<dyn Send>,
}

/// Start watching `key`. `recording` says whether a dictation is running,
/// for Esc and other keys; every event goes to `tx` with the moment it
/// happened. On a Mac, every key and click of the user's but the key is
/// counted on `touched`, as a dictation joins the last only while there
/// are none (`crate::fix`); elsewhere nothing is, as none is joined.
pub fn listen(
    key: Key,
    recording: Arc<AtomicBool>,
    touched: Arc<AtomicU64>,
    tx: Sender<(KeyEvent, Instant)>,
) -> Result<Listener> {
    #[cfg(not(target_os = "macos"))]
    let _ = touched;
    #[cfg(target_os = "macos")]
    return macos::listen(key, recording, touched, tx).map(|inner| Listener {
        inner: Box::new(inner),
    });
    #[cfg(target_os = "linux")]
    return linux::listen(key, recording, tx).map(|inner| Listener {
        inner: Box::new(inner),
    });
    #[cfg(windows)]
    return windows::listen(key, recording, tx).map(|inner| Listener {
        inner: Box::new(inner),
    });
    #[allow(unreachable_code)]
    {
        let _ = (key, recording, tx);
        anyhow::bail!("no key listener on this system")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_named_as_set_or_as_the_compositor_s() {
        assert_eq!(named(Key::RightShift, true), "right-shift");
        assert_eq!(named(Key::RightShift, false), "your compositor's bind");
    }

    #[test]
    fn dictation_on_says_which_key_to_hold_or_that_the_compositor_binds_it() {
        assert_eq!(
            ready(Key::RightShift, true),
            "dictation ready: hold Right Shift to dictate"
        );
        assert_eq!(
            ready(Key::RightShift, false),
            "dictation ready: hold the key your compositor binds to callbox key"
        );
    }
}
