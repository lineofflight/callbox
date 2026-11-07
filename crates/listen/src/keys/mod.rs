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
/// counted on `touched`, as a dictation is fixed only while there are
/// none (`crate::fix`); elsewhere nothing is, as none is fixed.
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
