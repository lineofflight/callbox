//! Linux: on Wayland a virtual keyboard of callbox's own, in `wayland.rs`;
//! on X11, enigo. Neither says which app is in front, so the focus guard
//! has nothing to compare here.

use anyhow::{Result, anyhow};
use enigo::{Enigo, Keyboard as _, Settings};

/// The session's keyboard: Wayland's where there is a display, else X11's.
pub fn system() -> Result<Box<dyn super::Output>> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return Ok(Box::new(super::wayland::Keyboard::new()?));
    }
    Ok(Box::new(X11::new()?))
}

pub struct X11 {
    enigo: Enigo,
}

impl X11 {
    pub fn new() -> Result<X11> {
        let enigo = Enigo::new(&Settings::default()).map_err(|e| anyhow!("cannot type: {e}"))?;
        Ok(X11 { enigo })
    }
}

// Enigo's connection is used from the session thread only.
unsafe impl Send for X11 {}

impl super::Output for X11 {
    fn front(&self) -> Option<i64> {
        None
    }

    fn secure(&self) -> bool {
        false
    }

    fn type_text(&mut self, text: &str) -> Result<()> {
        self.enigo
            .text(text)
            .map_err(|e| anyhow!("typing failed: {e}"))
    }
}
