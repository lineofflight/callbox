//! say as a part that turns on and off inside a process: on, it serves
//! agents on its port at once and loads the models behind the server;
//! off, it stops serving and lets go of all of it, Pocket included, so
//! an off say holds nothing.

use crate::agents::{self, AgentHosts, Refresher};
use crate::audio::playback::Player;
use crate::config::Config;
use crate::engine::{Output, Pending, Tts};
use crate::language::Language;
use crate::mcp::{self, Probe, Startup};
use crate::models::ModelFile;
use crate::project::Projects;
use crate::speech::Speech;
use crate::store::{self, Recorder};
use crate::tts::pocket::Pocket;
use crate::{db, models};
use common::Changed;
use common::Feeds;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::task::{AbortHandle, JoinHandle};
use tokio_util::sync::CancellationToken;
use tracing::info;

/// How long `off` waits for the server to finish what it is serving.
const STOP: Duration = Duration::from_secs(12);
/// How often the engine is asked to let go of what it has not spoken with
/// in a while.
const EVICT_EVERY: Duration = Duration::from_secs(60);

/// How say is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Serving while the models download or load: what it is doing, in
    /// words.
    Starting(String),
    On,
    /// Nothing is served: the models could not be loaded, or the server
    /// ended unasked, as by a panic. Why.
    Failed(String),
    /// Nothing is served any more, as asked: a `/shutdown`.
    Stopped,
}

/// say, serving agents on its port until `off`.
pub struct Say {
    startup: Startup,
    /// Why say cannot serve, once it cannot: the models, or the server.
    failed: Arc<OnceLock<String>>,
    shutdown: CancellationToken,
    /// Waits on the server, keeping in `failed` why it ended unasked.
    server: JoinHandle<()>,
    /// The server's own task, aborted when it will not stop.
    serving: AbortHandle,
    loader: Option<JoinHandle<()>>,
    /// The engine the loader hands Pocket to; `None` when one was given.
    pending: Option<Arc<Pending>>,
    /// Held: dropped, it stops refreshing the agents.
    _refresher: Refresher,
    speech: Arc<Speech>,
}

impl Say {
    /// Binds `config.port` and serves agents at once, while the models
    /// download, which takes minutes the first time, and load, which
    /// takes seconds: an agent that connects meanwhile keeps say for its
    /// session, and what it says plays once they have loaded. A voice the
    /// user clones meanwhile is found the first time it is asked for, and
    /// a mute the user set before callbox last stopped holds until it ends.
    /// `changed` is told whenever what is being said may have changed,
    /// and what plays is heard in `feeds`' level, which `/level` sends,
    /// as `/words` sends its words. Fails when say or another service
    /// holds the port.
    pub async fn on(config: Config, changed: Changed, feeds: Feeds) -> anyhow::Result<Say> {
        let listener = claim(config.port).await?;
        crate::voices::rescan_with(|| {
            crate::voices::scan(&common::paths::voices_dir());
        });
        let startup = Startup::default();
        let pending = Arc::new(Pending::default());
        let player: Arc<dyn Output> = Arc::new(Player::new(feeds.level.clone())?);
        let agents = AgentHosts::open(models::cache_dir()?.join("agents.json"));
        let projects = Projects::live(&config);
        let speech = Speech::recording(
            pending.clone(),
            player,
            config.speak_max_chars,
            config.voice,
            store::spawn(db::path()),
        )
        .keeping_mute(crate::mute::file())
        .telling(changed);
        let mut say = Say::serving(
            &config,
            listener,
            speech,
            pending.clone(),
            agents,
            projects,
            startup.clone(),
            feeds,
        );
        info!(
            "speech serving at {}/mcp while the models load",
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
        let speech = Speech::recording(
            tts.clone(),
            output,
            config.speak_max_chars,
            config.voice,
            recorder,
        );
        let projects = Projects::new(&config, None, agents::os::cwd);
        let started = Startup::started();
        let say = Say::serving(
            &config,
            listener,
            speech,
            tts,
            AgentHosts::default(),
            projects,
            started,
            Feeds::default(),
        );
        info!("speech ready at {}/mcp", config.base_url());
        Ok(say)
    }

    /// Serves `listener` with `speech`, refreshing `agents` meanwhile, and
    /// what `feeds` hears; `tts`, what `speech` speaks with, lets go of
    /// what it has not spoken with in a while.
    #[allow(clippy::too_many_arguments)]
    fn serving(
        config: &Config,
        listener: TcpListener,
        speech: Speech,
        tts: Arc<dyn Tts>,
        agents: AgentHosts,
        projects: Projects,
        startup: Startup,
        feeds: Feeds,
    ) -> Say {
        let shutdown = CancellationToken::new();
        let speech = Arc::new(speech);
        let projects = Arc::new(projects);
        speech.quiet_hours(projects.user().quiet_hours);
        tokio::spawn(keep_quiet_hours(
            speech.clone(),
            projects.clone(),
            shutdown.clone(),
        ));
        tokio::spawn(evict_idle(tts, shutdown.clone()));
        let refresher = agents.spawn_refresher();
        let router = mcp::router(
            speech.clone(),
            agents,
            projects,
            config,
            startup.clone(),
            feeds,
            shutdown.clone(),
        );
        let failed = Arc::<OnceLock<String>>::default();
        let serving = tokio::spawn(mcp::serve(listener, router, shutdown.clone()));
        let abort = serving.abort_handle();
        let server = tokio::spawn(watch(serving, shutdown.clone(), failed.clone()));
        Say {
            startup,
            failed,
            shutdown,
            server,
            serving: abort,
            loader: None,
            pending: None,
            _refresher: refresher,
            speech,
        }
    }

    /// Starting, on, or down: failed, or stopped as asked.
    pub fn state(&self) -> State {
        if let Some(why) = self.failed.get() {
            return State::Failed(why.clone());
        }
        if self.shutdown.is_cancelled() {
            return State::Stopped;
        }
        if self.server.is_finished() {
            return State::Failed("speech's server ended".into());
        }
        match self.startup.doing() {
            Some(doing) => State::Starting(doing),
            None => State::On,
        }
    }

    /// What agents' speech is queued on, for a dictation in the same
    /// process to hush. Held past `off`, it keeps Pocket.
    pub fn speech(&self) -> Arc<Speech> {
        self.speech.clone()
    }

    /// Stops what is being said and drops what is queued.
    pub fn hush(&self) {
        self.speech.hush();
    }

    /// Stops serving, giving the server 12 s to finish, stops loading the
    /// models if it still is, cuts off what is being said, and lets go of
    /// everything: Pocket, the player and the recorder go as the speech
    /// threads end.
    pub async fn off(mut self) {
        self.shutdown.cancel();
        if tokio::time::timeout(STOP, &mut self.server).await.is_err() {
            tracing::warn!("speech did not stop within 12 s");
            self.serving.abort();
            let _ = (&mut self.server).await;
        }
        if let Some(loader) = self.loader.take() {
            loader.abort();
            let _ = loader.await;
        }
        // Cut off first, so the worker skips what is queued; dropping then
        // fails what still waits for Pocket (see `Drop`).
        self.speech.hush();
        drop(self);
        info!("speech off");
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

/// Gives `speech` the quiet hours the user's settings set, once a second
/// until `shutdown`: so they begin on time, cutting off what is being
/// said, and a change to them in the file is heard without a restart.
/// By the wall clock, which a sleep's timer is not on a Mac.
async fn keep_quiet_hours(
    speech: Arc<Speech>,
    projects: Arc<Projects>,
    shutdown: CancellationToken,
) {
    let mut second = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            _ = second.tick() => speech.quiet_hours(projects.user().quiet_hours),
        }
    }
}

/// Asks `tts` to let go of what it has not spoken with in a while, at
/// once and then every `EVICT_EVERY` until `shutdown`: Pocket's packs
/// other than English's.
async fn evict_idle(tts: Arc<dyn Tts>, shutdown: CancellationToken) {
    let mut every = tokio::time::interval(EVICT_EVERY);
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            _ = every.tick() => tts.evict_idle(),
        }
    }
}

/// Waits on the `server`'s task. One that ends unasked, by a panic, an
/// error or none, is kept in `failed`, so callbox reads say as failed and
/// runs on, rather than as a `/shutdown`, which would end callbox.
async fn watch(
    server: JoinHandle<anyhow::Result<()>>,
    shutdown: CancellationToken,
    failed: Arc<OnceLock<String>>,
) {
    let error = match server.await {
        Ok(Ok(())) => None,
        Ok(Err(e)) => Some(format!("{e:#}")),
        // Aborted by `off`, which says so.
        Err(e) if e.is_cancelled() && shutdown.is_cancelled() => None,
        Err(e) => Some(e.to_string()),
    };
    if !shutdown.is_cancelled() {
        let why = match error {
            Some(e) => format!("speech's server ended: {e}"),
            None => "speech's server ended".to_string(),
        };
        let _ = failed.set(why);
    } else if let Some(e) = error {
        tracing::warn!("speech's server: {e}");
    }
}

/// A listener on `port`, unless say or another service has it already.
async fn claim(port: u16) -> anyhow::Result<TcpListener> {
    match mcp::probe(port).await {
        Probe::Running(v) => anyhow::bail!("speech is already running (pid {})", v["pid"]),
        Probe::Foreign => anyhow::bail!("port {port} is held by another service; stop it first"),
        Probe::Free => mcp::bind(port).await,
    }
}

/// Loads the models behind the server, noting how far it has got in
/// `startup`, and hands Pocket to `pending`: say is on. A failure is kept
/// in `failed` and takes the server down: there is nothing to speak with.
async fn load(
    config: Config,
    pending: Arc<Pending>,
    startup: Startup,
    failed: Arc<OnceLock<String>>,
    shutdown: CancellationToken,
) {
    let loaded = tokio::select! {
        loaded = pocket(&config, &startup) => loaded,
        () = shutdown.cancelled() => {
            info!("stopped while starting");
            return;
        }
    };
    match loaded {
        Ok(pocket) => {
            pending.set(Arc::new(pocket));
            startup.ready();
            info!("speech ready at {}/mcp", config.base_url());
        }
        Err(e) => {
            tracing::error!("speech could not load its models: {e:#}");
            let _ = failed.set(format!("{e:#}"));
            shutdown.cancel();
        }
    }
}

/// Downloads what say starts with that is missing, as `startup` notes:
/// Pocket's English pack and `config`'s voice. Then loads Pocket.
async fn pocket(config: &Config, startup: &Startup) -> anyhow::Result<Pocket> {
    let files = models::required(Language::English, config.voice.id)?;
    models::ensure(&files, &mut |model, done, total| {
        startup.downloading(model, done, total)
    })
    .await?;
    startup.loading();

    let started = Instant::now();
    let voice = config.voice;
    let runtime = tokio::runtime::Handle::current();
    let vocabulary = config.vocabulary.clone();
    let pocket = tokio::task::spawn_blocking(move || {
        // Another language's pack, and another voice, such as a project's,
        // are fetched the first time they are spoken.
        let fetch =
            move |files: &[ModelFile]| runtime.block_on(models::ensure(files, &mut |_, _, _| {}));
        let pocket = Pocket::load(&models::cache_dir()?, fetch)?
            .with_user_voices(common::paths::voices_dir())
            .saying(vocabulary);
        pocket.prepare(voice)?;
        anyhow::Ok(pocket)
    })
    .await??;
    info!(
        "models loaded in {:?} through {}; voice {}",
        started.elapsed(),
        pocket.engine(),
        voice.id
    );
    Ok(pocket)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::engine::{NullOutput, Output, RecordingTts, ToneTts};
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
    async fn say_is_muted_in_the_quiet_hours_its_settings_set() {
        let port = free_port();
        let config = Config {
            port,
            quiet_hours: Some(crate::mute::hours_around(std::time::SystemTime::now())),
            ..Config::default()
        };
        let (tts, output) = (Arc::new(ToneTts), Arc::new(NullOutput::new()));
        let say = Say::on_with(config, tts, output, Arc::new(store::Silent))
            .await
            .unwrap();
        assert!(say.speech().muted() && say.speech().quiet());
        let Probe::Running(health) = mcp::probe(port).await else {
            panic!("say does not answer");
        };
        assert_eq!(health["muted"], true);
        assert_eq!(health["quiet_hours"], true);
        assert!(health["unmute_at"].is_u64(), "{health}");
        say.speech().unmute();
        let Probe::Running(health) = mcp::probe(port).await else {
            panic!("say does not answer");
        };
        assert_eq!(health["muted"], false);
        assert_eq!(health["quiet_hours"], serde_json::Value::Null);
        say.off().await;

        let say = on(free_port(), Arc::new(NullOutput::new())).await.unwrap();
        assert!(!say.speech().muted(), "none unless set");
        say.off().await;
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
    async fn a_server_that_ends_unasked_leaves_say_failed() {
        let port = free_port();
        let say = on(port, Arc::new(NullOutput::new())).await.unwrap();
        // As a panic in the server's task would end it.
        say.serving.abort();
        let deadline = Instant::now() + Duration::from_secs(2);
        while say.state() == State::On && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let State::Failed(why) = say.state() else {
            panic!("say is {:?}, not failed", say.state());
        };
        assert!(why.contains("server"), "{why}");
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
    async fn say_lets_go_of_idle_packs_while_it_is_on() {
        let tts = Arc::new(RecordingTts::default());
        let config = Config {
            port: free_port(),
            ..Config::default()
        };
        let output = Arc::new(NullOutput::new());
        let say = Say::on_with(config, tts.clone(), output, Arc::new(store::Silent))
            .await
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while tts.evictions() == 0 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(tts.evictions(), 1, "at once, then once a minute");
        say.off().await;
        let deadline = Instant::now() + Duration::from_secs(1);
        while Arc::strong_count(&tts) > 1 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(Arc::strong_count(&tts), 1, "still held 1 s after off");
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
