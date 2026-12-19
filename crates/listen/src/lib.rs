//! listen, the part of callbox that types what you say: hold or tap one
//! key, speak, and the words are typed into whatever has focus, such as
//! an agent's prompt. Parakeet hears you, on the Neural Engine on a Mac
//! and through ONNX Runtime elsewhere, and nothing you say leaves the
//! machine. It was dictation; the `callbox` binary's daemon turns it on and
//! off.

pub mod audio;
pub mod builtin;
pub mod config;
pub mod engine;
pub mod fix;
pub mod focus;
pub mod grants;
pub mod history;
pub mod keys;
pub mod learn;
pub mod live;
pub mod models;
pub mod notice;
pub mod output;
pub mod part;
pub mod pauses;
pub mod project;
pub mod secure;
pub mod session;
#[cfg(any(target_os = "macos", test))]
pub mod smart_turn;
pub mod tail;
pub mod terminal;
pub mod text;
pub mod trigger;
pub mod tui;
pub mod turn;
pub mod vocabulary;

/// Call before capturing what a test logs. While the capturing subscriber
/// is the only one, `tracing` asks whichever thread first reaches a line
/// whether anyone wants it, and keeps the answer: a test beside this one,
/// with no subscriber, would silence the line for both. A second
/// subscriber, kept for good, has it ask every one instead.
#[cfg(test)]
pub(crate) fn keep_every_line() {
    static SECOND: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
    SECOND.get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));
}
