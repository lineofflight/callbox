//! Nothing said is written to the log, whatever level `RUST_LOG` asks for.
//! misaki-rs logs each text it phonemises, and each of its words, at
//! debug, and at error a word its fallback fails on, all through the `log`
//! crate, which `tracing` bridges. The filter here is the one `main`
//! builds: keep the two alike.

use misaki_rs::fallback::FallbackError;
use misaki_rs::{Fallback, G2P, Language};
use say::tts::g2p::Phonemizer;
use std::sync::{Arc, Mutex};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::util::SubscriberInitExt;

/// `main`'s filter, with `RUST_LOG` set to `level`.
fn filter(level: &str) -> EnvFilter {
    EnvFilter::new(level)
        .add_directive("say=info".parse().unwrap())
        .add_directive("misaki_rs=off".parse().unwrap())
}

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Sink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A fallback that fails, as say's own never does.
struct Failing;

impl Fallback for Failing {
    fn phonemize(&self, word: &str) -> Result<String, FallbackError> {
        Err(FallbackError::NoPhonemes { word: word.into() })
    }
}

/// What is logged under `filter` while English is phonemised, and while
/// misaki-rs fails on a word.
fn logged(filter: EnvFilter) -> String {
    let sink = Sink::default();
    let writer = sink.clone();
    // Bridges the `log` crate, as `init` does in `main`.
    let _guard = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish()
        .set_default();
    Phonemizer::new(Language::EnglishUS)
        .phonemize("The password is hunter.")
        .unwrap();
    let failing = G2P::with_fallback(Language::EnglishUS, Some(Box::new(Failing)));
    assert!(failing.g2p("Zustand").is_err());
    String::from_utf8(sink.0.lock().unwrap().clone()).unwrap()
}

#[test]
fn no_log_level_writes_what_is_spoken() {
    for level in ["", "debug", "trace", "misaki_rs=trace"] {
        let log = logged(filter(level));
        for spoken in ["hunter", "Zustand"] {
            assert!(!log.contains(spoken), "RUST_LOG={level}: {log}");
        }
    }
}
