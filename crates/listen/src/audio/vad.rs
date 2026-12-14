//! The microphone's voice detection, macOS 14 and later: Core Audio says
//! whether a voice is heard, with what the default output plays
//! cancelled, so live mode hears you talking over say on speakers, which
//! the level alone can't tell from say. It hears only while the
//! microphone runs, as it does in live mode.

/// Whether a voice is heard now.
pub type Voice = Box<dyn Fn() -> bool + Send>;

/// Voice detection on the default input, where it has it, until what is
/// returned is dropped.
#[cfg(target_os = "macos")]
pub fn detect() -> Option<Voice> {
    let vad = mac::Vad::start()?;
    Some(Box::new(move || vad.voice()))
}

/// Elsewhere, none.
#[cfg(not(target_os = "macos"))]
pub fn detect() -> Option<Voice> {
    None
}

#[cfg(target_os = "macos")]
mod mac {
    use crate::audio::speakers::code;
    use crate::audio::speakers::mac::{Address, SYSTEM, get, set};

    const DEFAULT_INPUT: Address = Address {
        selector: code(b"dIn "),
        scope: code(b"glob"),
        element: 0,
    };
    /// kAudioDevicePropertyVoiceActivityDetectionEnable.
    const ENABLE: Address = Address {
        selector: code(b"vAd+"),
        scope: code(b"inpt"),
        element: 0,
    };
    /// kAudioDevicePropertyVoiceActivityDetectionState.
    const STATE: Address = Address {
        selector: code(b"vAdS"),
        scope: code(b"inpt"),
        element: 0,
    };

    /// Detection on, on one device.
    pub(super) struct Vad {
        device: u32,
    }

    impl Vad {
        /// On, on the default input, where it has it: before macOS 14, and
        /// on some devices, it does not.
        pub(super) fn start() -> Option<Vad> {
            let device = get::<u32>(SYSTEM, &DEFAULT_INPUT).filter(|&d| d != 0)?;
            set(device, &ENABLE, &1u32).then_some(Vad { device })
        }

        pub(super) fn voice(&self) -> bool {
            get::<u32>(self.device, &STATE).is_some_and(|state| state != 0)
        }
    }

    impl Drop for Vad {
        fn drop(&mut self) {
            set(self.device, &ENABLE, &0u32);
        }
    }
}
