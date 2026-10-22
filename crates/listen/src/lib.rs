//! listen, the part of voice that types what you say: hold or tap one
//! key, speak, and the words are typed into whatever has focus, such as
//! an agent's prompt. Parakeet hears you, on the Neural Engine on a Mac
//! and through ONNX Runtime elsewhere, and nothing you say leaves the
//! machine. It was dictation; the `voice` binary runs it as `voice run
//! listen` and drives it over its socket.

pub mod audio;
pub mod config;
pub mod daemon;
pub mod engine;
pub mod history;
pub mod hush;
pub mod ipc;
pub mod keys;
pub mod models;
pub mod output;
pub mod session;
pub mod text;
pub mod trigger;
pub mod tui;
pub mod vocabulary;
