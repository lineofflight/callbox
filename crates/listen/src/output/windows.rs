//! Windows: enigo types with SendInput; the app in front is the process
//! that owns the foreground window.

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

// Enigo is used from the session thread only.
unsafe impl Send for Keyboard {}

impl super::Output for Keyboard {
    fn front(&self) -> Option<i64> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };
        let mut pid = 0u32;
        unsafe {
            let window = GetForegroundWindow();
            if window.is_null() {
                return None;
            }
            GetWindowThreadProcessId(window, &mut pid);
        }
        (pid != 0).then_some(pid as i64)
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
