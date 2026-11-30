//! Linux: Wayland lets no app see global keys, so the key is bound in the
//! compositor to `callbox key press` and `callbox key release`, which reach
//! the daemon over its socket. Nothing to watch here.

use super::KeyEvent;
use crate::config::Key;
use anyhow::Result;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::time::Instant;

pub struct Nothing;

pub fn listen(
    _key: Key,
    _recording: Arc<AtomicBool>,
    _tx: Sender<(KeyEvent, Instant)>,
) -> Result<Nothing> {
    tracing::info!(
        "bind a key in your compositor to `callbox key press` and, on release, `callbox key release`"
    );
    Ok(Nothing)
}
