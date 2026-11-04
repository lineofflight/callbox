//! Linux: enigo types through the compositor's virtual keyboard on Wayland
//! (sway, Hyprland) or through X11. Wayland does not say which app is in
//! front, so the focus guard has nothing to compare there. On Hyprland
//! each burst is typed in a submap of its own, so a key still held can't
//! make shortcuts of the letters.

use super::hyprland::Hyprland;
use anyhow::{Result, anyhow};
use enigo::{Enigo, Keyboard as _, Settings};

pub struct Keyboard {
    enigo: Enigo,
    hyprland: Option<Hyprland>,
}

impl Keyboard {
    pub fn new() -> Result<Keyboard> {
        let enigo = Enigo::new(&Settings::default()).map_err(|e| anyhow!("cannot type: {e}"))?;
        // A crash while typing would have left Hyprland in the submap.
        let hyprland = Hyprland::here();
        if let Some(hyprland) = &hyprland {
            hyprland.leave();
        }
        Ok(Keyboard { enigo, hyprland })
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
        let _submap = self.hyprland.as_ref().map(Hyprland::enter);
        self.enigo
            .text(text)
            .map_err(|e| anyhow!("typing failed: {e}"))
    }
}
