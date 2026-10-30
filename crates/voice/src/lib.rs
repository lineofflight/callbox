//! voice, the one binary over say and listen. The binary in `main.rs` is
//! the command line; what it is built from lives here, so it can be
//! tested: the parts, the daemon and its socket, `voice transcribe`, where
//! the log goes, what `voice status` says, how each part is started and
//! stopped, the settings screen, and the settings read and written
//! without it.
//!
//! `service/windows.rs` keeps the rule `say` states for code that runs
//! on one OS: its decisions compile under `cfg(any(windows, test))`, so
//! every OS tests them, and only the calls into Task Scheduler are
//! `cfg(windows)`.

pub mod checklist;
pub mod clone;
pub mod daemon;
pub mod hear;
pub mod logging;
pub mod part;
pub mod service;
pub mod settings;
pub mod status;
pub mod tui;
