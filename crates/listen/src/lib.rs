//! Speech to text for coding agents: hold or tap one key, speak, and the words
//! are typed into whatever has focus. Parakeet hears you, on the Neural
//! Engine on a Mac and through ONNX Runtime elsewhere, and nothing you say
//! leaves the machine.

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
