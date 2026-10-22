//! `voice run listen`: load the recogniser, watch the key, answer the
//! socket, and run dictations until stopped.

use crate::audio::{Capturer, File, Mic};
use crate::config::Config;
use crate::engine::{self, SAMPLE_RATE};
use crate::output::{self, Capture, Output};
use crate::session::{Files, Session, Status};
use crate::{history, hush, ipc, keys};
use anyhow::{Context, Result};
use common::paths;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Default)]
pub struct Options {
    /// Hear this WAV file instead of the microphone.
    pub input: Option<PathBuf>,
    /// Append what would be typed to this file instead of typing it.
    pub output: Option<PathBuf>,
    /// Do not watch the key; only the socket starts dictations.
    pub no_keys: bool,
}

pub fn run(options: Options) -> Result<()> {
    let (config, warnings) = Config::load(&paths::config_file());
    for warning in &warnings {
        tracing::warn!("{warning}");
    }

    let started = Instant::now();
    let mut engine = engine::load(config.latency, &paths::cache_dir())?;
    // The first pass through a model compiles it; do that now, not on the
    // first word.
    engine::transcribe(engine.as_mut(), &vec![0.0; SAMPLE_RATE as usize], 1600)
        .context("warming up the recogniser")?;
    tracing::info!(
        "{} ready in {:.1} s",
        engine.name(),
        started.elapsed().as_secs_f32()
    );

    let capturer: Box<dyn Capturer> = match &options.input {
        Some(path) => Box::new(File::open(path.clone())?),
        None => Box::new(Mic),
    };
    let output: Box<dyn Output> = match &options.output {
        Some(path) => Box::new(Capture::new(path.clone())),
        None => output::system()?,
    };

    let status = Arc::new(Mutex::new(Status {
        engine: engine.name().to_string(),
        key: config.key.name().to_string(),
        ..Status::default()
    }));
    let recording = Arc::new(AtomicBool::new(false));
    let (tx, rx) = channel();

    ipc::serve(&paths::socket(), tx.clone(), status.clone())?;

    let _listener = if options.no_keys {
        None
    } else {
        match keys::listen(config.key, recording.clone(), tx.clone()) {
            Ok(listener) => {
                tracing::info!("listen ready: {}", config.key.name());
                Some(listener)
            }
            Err(e) => {
                let error = format!("the key is not watched: {e:#}");
                tracing::warn!("{error}");
                status.lock().unwrap().last_error = Some(error);
                None
            }
        }
    };
    // The socket thread and the listener hold their own senders.
    drop(tx);

    if !config.history
        && let Err(e) = history::clear(&paths::history_file())
    {
        tracing::warn!("could not forget the dictations kept: {e:#}");
    }
    let port = common::port();
    Session::new(
        config,
        Files {
            vocabulary: paths::vocabulary_file(),
            history: paths::history_file(),
        },
        engine,
        capturer,
        output,
        recording,
        status,
    )
    .hushing(move || hush::say(port))
    .run(rx);
    Ok(())
}
