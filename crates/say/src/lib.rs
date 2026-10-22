//! say, the part of voice that speaks for agents. The `voice` binary
//! wires these together.
//!
//! Code for one OS keeps to one rule, so that every OS tests it: tables
//! and decisions compile under `cfg(any(windows, test))`, and only the
//! shell that calls the OS is `cfg(windows)`. `agents/os/win.rs` is
//! declared so, as `proc_net` in `agents/os.rs` is for Linux.
pub mod agents;
pub mod audio;
pub mod config;
pub mod db;
pub mod engine;
pub mod language;
pub mod mcp;
pub mod models;
pub mod mute;
pub mod project;
pub mod settings;
pub mod speech;
pub mod store;
pub mod tts;
pub mod vocabulary;
pub mod voices;
#[cfg(windows)]
pub mod windows;
