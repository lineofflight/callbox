//! voice, the one command over say and listen. The binary in `main.rs` is
//! the command line; what it is built from lives here, so it can be
//! tested: the parts, where the log goes, what `voice status` says, how
//! each part is started and stopped, and the settings screen.

pub mod logging;
pub mod part;
pub mod service;
pub mod status;
pub mod tui;
