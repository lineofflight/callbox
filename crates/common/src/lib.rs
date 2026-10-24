//! What say and listen share, and the `voice` binary with them: where the
//! files live, say's port, the daemon's socket, resampling, checking a
//! download, the vocabulary file's format and, on a Mac, the little of
//! Core ML both speak to, or elsewhere the ONNX Runtime environment.

#[cfg(target_os = "macos")]
pub mod coreml;
pub mod ipc;
#[cfg(not(target_os = "macos"))]
pub mod onnx;
pub mod paths;
pub mod resample;
pub mod verify;
pub mod vocabulary;

/// The systems voice runs on, as a value, so a test can ask for any of
/// them on any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Mac,
    Linux,
    Windows,
}

impl Os {
    /// The system this was built for. Any Unix but a Mac counts as Linux.
    pub const HERE: Os = if cfg!(target_os = "macos") {
        Os::Mac
    } else if cfg!(windows) {
        Os::Windows
    } else {
        Os::Linux
    };
}

/// say's port, VOIC on a phone keypad.
pub const DEFAULT_PORT: u16 = 8642;

/// say's port: `VOICE_PORT` moves say, and everything that talks to it,
/// off 8642, so tests and a development build never reach the user's own.
pub fn port() -> u16 {
    port_from(std::env::var("VOICE_PORT").ok().as_deref())
}

/// The port `value` names, trimmed; `DEFAULT_PORT` when it is missing,
/// empty, zero or not a port.
pub fn port_from(value: Option<&str>) -> u16 {
    value
        .and_then(|value| value.trim().parse().ok())
        .filter(|&port| port != 0)
        .unwrap_or(DEFAULT_PORT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_port_moves_the_port() {
        assert_eq!(port_from(Some("7790")), 7790);
        assert_eq!(port_from(Some(" 7790 ")), 7790);
        assert_eq!(port_from(None), 8642);
        for bad in ["", "0", "x", "abc", "70000"] {
            assert_eq!(port_from(Some(bad)), 8642, "{bad:?}");
        }
    }
}
