//! say, the part of callbox that speaks for coding agents: an MCP server,
//! named `callbox`, whose `say` tool queues what an agent says for Pocket
//! TTS to speak on this machine, in the agent's own voice. It was PSST, cut
//! down to speech; the `callbox` binary runs it as `callbox run speech` and
//! drives it over HTTP.
//!
//! Code for one OS keeps to one rule, so that every OS tests it: tables
//! and decisions compile under `cfg(any(windows, test))`, and only the
//! shell that calls the OS is `cfg(windows)`. `agents/os/win.rs` is
//! declared so, as `proc_net` in `agents/os.rs` is for Linux.
pub mod agents;
pub mod audio;
pub mod clone;
pub mod config;
pub mod db;
pub mod engine;
pub mod language;
pub mod mcp;
pub mod models;
pub mod mute;
pub mod part;
pub mod project;
pub mod settings;
pub mod speech;
pub mod store;
pub mod tts;
pub mod vocabulary;
pub mod voices;
#[cfg(windows)]
pub mod windows;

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

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Counts the lines it is given.
    struct Count(Arc<AtomicUsize>);

    impl tracing::Subscriber for Count {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, _: &tracing::Event<'_>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// A line another thread logs first, as a test beside this one may, is
    /// still captured.
    #[test]
    fn a_line_first_logged_by_another_thread_is_captured() {
        super::keep_every_line();
        let seen = Arc::new(AtomicUsize::new(0));
        tracing::subscriber::with_default(Count(seen.clone()), || {
            let hit = || tracing::info!("hit");
            std::thread::spawn(hit).join().unwrap();
            hit();
        });
        assert_eq!(seen.load(Ordering::SeqCst), 1);
    }
}
