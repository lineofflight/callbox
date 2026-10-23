//! say as a part that turns on and off inside a process: on, it serves
//! agents on its port at once and loads the models behind the server;
//! off, it stops serving and lets go of all of it, Kokoro included, so
//! an off say holds nothing.

use crate::agents::{self, AgentHosts, Refresher};
use crate::audio::playback::Player;
use crate::config::Config;
use crate::engine::{Output, Pending, Tts};
use crate::mcp::{self, Probe, Startup};
use crate::project::Projects;
use crate::speech::Speech;
use crate::store::{self, Recorder};
use crate::tts::kokoro::Kokoro;
use crate::{db, models};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::info;

/// How long `off` waits for the server to finish what it is serving.
const STOP: Duration = Duration::from_secs(12);

/// How say is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Serving while the models download or load: what it is doing, in
    /// words.
    Starting(String),
    On,
    /// The models could not be loaded, so nothing is served: why.
    Failed(String),
    /// Nothing is served any more, and not for want of the models: a
    /// `/shutdown`, or the server ending.
    Stopped,
}

/// say, serving agents on its port until `off`.
pub struct Say {
    startup: Startup,
    /// Why the models could not be loaded, once they could not.
    failed: Arc<OnceLock<String>>,
    shutdown: CancellationToken,
    server: JoinHandle<anyhow::Result<()>>,
    loader: Option<JoinHandle<()>>,
    /// The engine the loader hands Kokoro to; `None` when one was given.
    pending: Option<Arc<Pending>>,
    /// Held: dropped, it stops refreshing the agents.
    _refresher: Refresher,
    speech: Arc<Speech>,
}

impl Say {
    /// Binds `config.port` and serves agents at once, while the models
    /// download, which takes minutes the first time, and load, which
    /// takes seconds: an agent that connects meanwhile keeps say for its
    /// session, and what it says plays once they have loaded. Fails when
    /// say or another service holds the port.
    pub async fn on(config: Config) -> anyhow::Result<Say> {
        let listener = claim(config.port).await?;
        let startup = Startup::default();
        let pending = Arc::new(Pending::default());
        let player: Arc<dyn Output> = Arc::new(Player::new()?);
        let agents = AgentHosts::open(models::cache_dir()?.join("agents.json"));
        let projects = Projects::live(&config);
        let speech = Speech::recording(
            pending.clone(),
            player,
            config.speak_max_chars,
            config.voice,
            store::spawn(db::path()),
        );
        let mut say = Say::serving(&config, listener, speech, agents, projects, startup.clone());
        info!(
            "say serving at {}/mcp while the models load",
            config.base_url()
        );
        let (failed, shutdown) = (say.failed.clone(), say.shutdown.clone());
        say.pending = Some(pending.clone());
        say.loader = Some(tokio::spawn(load(
            config, pending, startup, failed, shutdown,
        )));
        Ok(say)
    }

    /// As `on`, speaking with `tts` into `output` and recording through
    /// `recorder`, with nothing to load: on at once. Its agents are kept
    /// in memory alone and its settings are `config`'s, so it reads and
    /// writes none of the user's files. For tests.
    pub async fn on_with(
        config: Config,
        tts: Arc<dyn Tts>,
        output: Arc<dyn Output>,
        recorder: Arc<dyn Recorder>,
    ) -> anyhow::Result<Say> {
        let listener = claim(config.port).await?;
        let speech = Speech::recording(tts, output, config.speak_max_chars, config.voice, recorder);
        let projects = Projects::new(&config, None, agents::os::cwd);
        let started = Startup::started();
        let say = Say::serving(
            &config,
            listener,
            speech,
            AgentHosts::default(),
            projects,
            started,
        );
        info!("say ready at {}/mcp", config.base_url());
        Ok(say)
    }

    /// Serves `listener` with `speech`, refreshing `agents` meanwhile.
    fn serving(
        config: &Config,
        listener: TcpListener,
        speech: Speech,
        agents: AgentHosts,
        projects: Projects,
        startup: Startup,
    ) -> Say {
        let shutdown = CancellationToken::new();
        let speech = Arc::new(speech);
        let refresher = agents.spawn_refresher();
        let router = mcp::router(
            speech.clone(),
            agents,
            Arc::new(projects),
            config,
            startup.clone(),
            shutdown.clone(),
        );
        let server = tokio::spawn(mcp::serve(listener, router, shutdown.clone()));
        Say {
            startup,
            failed: Arc::default(),
            shutdown,
            server,
            loader: None,
            pending: None,
            _refresher: refresher,
            speech,
        }
    }

    /// Starting, on, or down: failed, or stopped.
    pub fn state(&self) -> State {
        if let Some(why) = self.failed.get() {
            return State::Failed(why.clone());
        }
        if self.shutdown.is_cancelled() || self.server.is_finished() {
            return State::Stopped;
        }
        match self.startup.doing() {
            Some(doing) => State::Starting(doing),
            None => State::On,
        }
    }

    /// What agents' speech is queued on, for a dictation in the same
    /// process to hush. Held past `off`, it keeps Kokoro.
    pub fn speech(&self) -> Arc<Speech> {
        self.speech.clone()
    }

    /// Stops what is being said and drops what is queued.
    pub fn hush(&self) {
        self.speech.hush();
    }

    /// Stops serving, giving the server 12 s to finish, stops loading the
    /// models if it still is, cuts off what is being said, and lets go of
    /// everything: Kokoro, the player and the recorder go as the speech
    /// threads end.
    pub async fn off(mut self) {
        self.shutdown.cancel();
        match tokio::time::timeout(STOP, &mut self.server).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => tracing::warn!("say's server: {e:#}"),
            Ok(Err(e)) => tracing::warn!("say's server: {e}"),
            Err(_) => {
                tracing::warn!("say did not stop within 12 s");
                self.server.abort();
                let _ = (&mut self.server).await;
            }
        }
        if let Some(loader) = self.loader.take() {
            loader.abort();
            let _ = loader.await;
        }
        // Cut off first, so the worker skips what is queued; dropping then
        // fails what still waits for Kokoro (see `Drop`).
        self.speech.hush();
        drop(self);
        info!("say off");
    }
}

/// A `Say` dropped without `off` stops serving and loading all the
/// same, so it cannot keep the port, or the speech worker waiting.
impl Drop for Say {
    fn drop(&mut self) {
        self.shutdown.cancel();
        if let Some(pending) = &self.pending {
            pending.abandon();
        }
    }
}

/// A listener on `port`, unless say or another service has it already.
async fn claim(port: u16) -> anyhow::Result<TcpListener> {
    match mcp::probe(port).await {
        Probe::Running(v) => anyhow::bail!("say is already running (pid {})", v["pid"]),
        Probe::Foreign => anyhow::bail!("port {port} is held by another service; stop it first"),
        Probe::Free => mcp::bind(port).await,
    }
}

/// Loads the models behind the server, noting how far it has got in
/// `startup`, and hands Kokoro to `pending`: say is on. A failure is kept
/// in `failed` and takes the server down: there is nothing to speak with.
async fn load(
    config: Config,
    pending: Arc<Pending>,
    startup: Startup,
    failed: Arc<OnceLock<String>>,
    shutdown: CancellationToken,
) {
    let loaded = tokio::select! {
        loaded = kokoro(&config, &startup) => loaded,
        () = shutdown.cancelled() => {
            info!("stopped while starting");
            return;
        }
    };
    match loaded {
        Ok(kokoro) => {
            pending.set(Arc::new(kokoro));
            startup.ready();
            info!("say ready at {}/mcp", config.base_url());
        }
        Err(e) => {
            tracing::error!("say could not load its models: {e:#}");
            let _ = failed.set(format!("{e:#}"));
            shutdown.cancel();
        }
    }
}

/// Downloads the models `config` needs that are missing, as `startup`
/// notes, then loads Kokoro.
async fn kokoro(config: &Config, startup: &Startup) -> anyhow::Result<Kokoro> {
    models::ensure_all(config.voice, &mut |model, done, total| {
        startup.downloading(model, done, total)
    })
    .await?;
    startup.loading();

    let started = Instant::now();
    let voice = config.voice;
    let runtime = tokio::runtime::Handle::current();
    let vocabulary = config.vocabulary.clone();
    let kokoro = tokio::task::spawn_blocking(move || {
        // Other voices, such as a project's, are fetched by the speech
        // worker the first time they speak.
        let kokoro = Kokoro::load(&models::path("kokoro")?, move |voice| {
            runtime.block_on(models::ensure_voice(voice))
        })?
        .saying(vocabulary);
        kokoro.prepare(voice)?;
        anyhow::Ok(kokoro)
    })
    .await??;
    info!(
        "models loaded in {:?}; voice {} at speed {}",
        started.elapsed(),
        voice.id,
        config.speed
    );
    Ok(kokoro)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::engine::{NullOutput, Output, ToneTts};
    use crate::language::Language;
    use crate::mcp::{self, Probe};
    use crate::store;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Instant;

    /// A port nothing listens on.
    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    /// say on `port`, speaking tones into `output`.
    async fn on(port: u16, output: Arc<dyn Output>) -> anyhow::Result<Say> {
        let config = Config {
            port,
            ..Config::default()
        };
        Say::on_with(config, Arc::new(ToneTts), output, Arc::new(store::Silent)).await
    }

    #[tokio::test]
    async fn say_on_serves_its_port_and_off_frees_it() {
        let port = free_port();
        let say = on(port, Arc::new(NullOutput::new())).await.unwrap();
        assert_eq!(say.state(), State::On);
        assert!(matches!(mcp::probe(port).await, Probe::Running(_)));
        say.off().await;
        assert_eq!(mcp::probe(port).await, Probe::Free);
    }

    #[tokio::test]
    async fn a_shutdown_request_leaves_say_stopped() {
        let port = free_port();
        let say = on(port, Arc::new(NullOutput::new())).await.unwrap();
        mcp::client(None)
            .post(format!("http://127.0.0.1:{port}/shutdown"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while say.state() != State::Stopped && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(say.state(), State::Stopped);
        say.off().await;
        assert_eq!(mcp::probe(port).await, Probe::Free);
    }

    #[tokio::test]
    async fn say_refuses_a_port_another_service_holds() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let psst = axum::Router::new().route(
            "/health",
            axum::routing::get(|| async { axum::Json(serde_json::json!({ "name": "psst" })) }),
        );
        tokio::spawn(async move { axum::serve(listener, psst).await });
        let Err(e) = on(port, Arc::new(NullOutput::new())).await else {
            panic!("say took a port another service holds");
        };
        assert!(e.to_string().contains("is held by another service"), "{e}");
    }

    /// Plays each piece until it is interrupted, or for 10 s.
    #[derive(Default)]
    struct Endless(AtomicU64);

    impl Output for Endless {
        fn play_since(&self, since: u64, _samples: &[f32], _rate: u32) -> anyhow::Result<bool> {
            let deadline = Instant::now() + Duration::from_secs(10);
            while self.generation() == since && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(self.generation() != since)
        }

        fn interrupt(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        fn generation(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    #[tokio::test]
    async fn hush_cuts_what_is_queued() {
        let say = on(free_port(), Arc::new(Endless::default())).await.unwrap();
        let speech = say.speech();
        speech
            .speak("one two three", Language::English, Settings::default())
            .unwrap();
        assert!(speech.speaking());
        say.hush();
        let deadline = Instant::now() + Duration::from_secs(1);
        while speech.speaking() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!speech.speaking(), "still speaking 1 s after the hush");
        drop(speech);
        say.off().await;
    }

    #[tokio::test]
    async fn off_lets_go_of_what_it_was_saying() {
        let output = Arc::new(Endless::default());
        let say = on(free_port(), output.clone()).await.unwrap();
        say.speech()
            .speak("one two three", Language::English, Settings::default())
            .unwrap();
        say.off().await;
        let deadline = Instant::now() + Duration::from_secs(1);
        while Arc::strong_count(&output) > 1 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(Arc::strong_count(&output), 1, "still held 1 s after off");
    }
}
