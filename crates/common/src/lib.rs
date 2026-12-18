//! What say and listen share, and the `callbox` binary with them: where the
//! files live, say's port, the daemon's socket, how loud what is heard
//! is and the words a dictation hears, for a panel, resampling, checking
//! a download, the vocabulary file's format, which directory a project's
//! entry in the config file names and, on a Mac, the little of
//! Core ML both speak to, or elsewhere the ONNX Runtime environment.

#[cfg(target_os = "macos")]
pub mod coreml;
pub mod ipc;
pub mod level;
#[cfg(not(target_os = "macos"))]
pub mod onnx;
pub mod paths;
pub mod project;
pub mod resample;
pub mod spoken;
pub mod verify;
pub mod vocabulary;
pub mod words;

/// The systems callbox runs on, as a value, so a test can ask for any of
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

/// say's port, CALL on a phone keypad.
pub const DEFAULT_PORT: u16 = 2255;

/// say's port: `CALLBOX_PORT` moves say, and everything that talks to it,
/// off 2255, so tests and a development build never reach the user's own.
pub fn port() -> u16 {
    port_from(std::env::var("CALLBOX_PORT").ok().as_deref())
}

/// The port `value` names, trimmed; `DEFAULT_PORT` when it is missing,
/// empty, zero or not a port.
pub fn port_from(value: Option<&str>) -> u16 {
    value
        .and_then(|value| value.trim().parse().ok())
        .filter(|&port| port != 0)
        .unwrap_or(DEFAULT_PORT)
}

/// What say and listen share in the one daemon: what say's WebSockets
/// send a panel of the user's own, how loud what callbox hears or plays
/// is, on `/level`, and a dictation's words, on `/words`, each noted only
/// while a client listens; and the terms agents said lately, which say
/// notes and dictations are heard with. Cheap to clone; every clone
/// shares them.
#[derive(Clone, Default)]
pub struct Feeds {
    pub level: level::Level,
    pub words: words::Words,
    pub spoken: spoken::Spoken,
}

/// Tells the daemon that what callbox is doing may have changed: speech's
/// line or its gate, a dictation starting or ending, so `callbox now` hears
/// of it at once. It reads the parts again and counts a change only where
/// they differ, so telling too often costs nothing. Nobody is told by
/// default, as in tests and a part run alone.
#[derive(Clone, Default)]
pub struct Changed(Option<std::sync::Arc<dyn Fn() + Send + Sync>>);

impl Changed {
    /// Calls `tell` at each change; it must return at once.
    pub fn new(tell: impl Fn() + Send + Sync + 'static) -> Changed {
        Changed(Some(std::sync::Arc::new(tell)))
    }

    pub fn tell(&self) {
        if let Some(tell) = &self.0 {
            tell();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn callbox_port_moves_the_port() {
        assert_eq!(port_from(Some("7790")), 7790);
        assert_eq!(port_from(Some(" 7790 ")), 7790);
        assert_eq!(port_from(None), 2255);
        for bad in ["", "0", "x", "abc", "70000"] {
            assert_eq!(port_from(Some(bad)), 2255, "{bad:?}");
        }
    }

    #[test]
    fn a_change_is_told_to_whoever_listens_and_to_nobody_by_default() {
        Changed::default().tell();
        let told = Arc::new(AtomicUsize::new(0));
        let count = told.clone();
        let changed = Changed::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        changed.clone().tell();
        changed.tell();
        assert_eq!(told.load(Ordering::SeqCst), 2);
    }
}
