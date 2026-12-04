//! callbox, the one binary over say and listen. The binary in `main.rs` is
//! the command line; what it is built from lives here, so it can be
//! tested: the parts, the daemon and its socket, `callbox transcribe`, where
//! the log goes, what `callbox status` says, how each part is started and
//! stopped, the settings screen, the settings read and written without
//! it, and the Herdr mod.
//!
//! `service/windows.rs` keeps the rule `say` states for code that runs
//! on one OS: its decisions compile under `cfg(any(windows, test))`, so
//! every OS tests them, and only the calls into Task Scheduler are
//! `cfg(windows)`.

pub mod checklist;
pub mod clone;
pub mod daemon;
pub mod hear;
pub mod herdr;
pub mod logging;
pub mod part;
pub mod service;
pub mod settings;
pub mod status;
pub mod tui;

/// `println!` for what a command prints, except that a reader that stops
/// early, as `head` or `grep -q` does, ends callbox quietly, as it would any
/// Unix tool, where `println!` panics.
#[macro_export]
macro_rules! out {
    ($($arg:tt)*) => {
        $crate::print(::std::format_args!("{}\n", ::std::format_args!($($arg)*)))
    };
}

/// `print!`, ending callbox quietly once its reader is gone. Rust ignores
/// SIGPIPE, which would end it, and the default would end the daemon too
/// as a client hangs up, and a command as `curl` does, mid-write.
pub fn print(args: std::fmt::Arguments) {
    use std::io::Write;
    if let Err(e) = std::io::stdout().write_fmt(args) {
        if e.kind() == std::io::ErrorKind::BrokenPipe {
            std::process::exit(0);
        }
        panic!("failed printing to stdout: {e}");
    }
}
