//! Linux: enigo types through the compositor's virtual keyboard on Wayland
//! (sway, Hyprland) or through X11. Wayland does not say which app is in
//! front, so the focus guard has nothing to compare there.

use anyhow::{Result, anyhow};
use enigo::{Enigo, Keyboard as _, Settings};

pub struct Keyboard {
    enigo: Enigo,
}

impl Keyboard {
    pub fn new() -> Result<Keyboard> {
        let enigo = Enigo::new(&Settings::default()).map_err(|e| anyhow!("cannot type: {e}"))?;
        Ok(Keyboard { enigo })
    }
}

// Enigo's connection is used from the session thread only.
unsafe impl Send for Keyboard {}

impl super::Output for Keyboard {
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
