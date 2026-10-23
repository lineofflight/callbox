//! `voice run`: the one daemon. It serves the socket whatever is on,
//! turns say and listen on and off as asked, remembers which are on in
//! `parts.toml`, starts listen again when its settings change, and keeps
//! a part that ended on its own as failed, with why.

pub mod parts;
pub mod protocol;

use crate::part::Part;
use common::ipc::{self, Connection};
use listen::keys::KeyEvent;
use listen::part::Listen;
use parts::Parts;
use protocol::{DaemonStatus, PartState, PartStatus, Request, Verb, error};
use say::part::{Say, State};
use say::speech::Speech;
use std::io::Write;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::mpsc;
use tracing::{info, warn};

/// How often the daemon looks for a part that ended on its own, and at
/// the config file for listen's settings.
const TICK: Duration = Duration::from_secs(2);
/// What listen starting is doing.
const FETCHING: &str = "fetching the speech model";
const LOADING: &str = "loading the recogniser";

/// The part a developer run turns on alone, with listen's options.
pub enum Forced {
    Say,
    Listen(listen::part::Options),
}

/// How the daemon runs.
pub struct Options {
    /// The one part to turn on, leaving the saved choice as it was.
    pub forced: Option<Forced>,
}

/// What a dictation hushes: the say on in this process, if any.
type Hush = Arc<Mutex<Option<Arc<Speech>>>>;

/// What the loop is handed.
enum Message {
    /// A client's line, and the connection to answer it on.
    Client {
        line: String,
        connection: Box<dyn Connection>,
    },
    /// listen, loaded or not, for the `on` numbered `generation`.
    Loaded {
        generation: u64,
        listen: anyhow::Result<Listen>,
    },
}

enum SayPart {
    Off,
    On(Say),
    Failed(String),
}

enum ListenPart {
    Off,
    /// Loading on a blocking thread, which says what it is doing.
    Starting {
        generation: u64,
        config: listen::config::Config,
        doing: Arc<Mutex<&'static str>>,
    },
    On {
        listen: Listen,
        config: listen::config::Config,
    },
    Failed(String),
}

/// The daemon, until Ctrl+C or, on unix, SIGTERM, which turn both parts
/// off first. With a part forced, that part alone is turned on and the
/// run ends with its error if it fails; otherwise the parts saved on
/// are, say first, and a part that fails is kept as failed.
pub async fn run(options: Options) -> anyhow::Result<()> {
    let (messages, mut received) = mpsc::channel(16);
    let handler = messages.clone();
    ipc::serve(&common::paths::socket(), move |line, connection| {
        let _ = handler.blocking_send(Message::Client { line, connection });
    })?;
    info!("voice running, pid {}", std::process::id());
    let mut daemon = Daemon::new(options.forced, messages);
    let ended = daemon.serve(&mut received).await;
    daemon.say_off().await;
    daemon.listen_off().await;
    ended
}

/// Whether listen starts again with changed settings: only while it is
/// on, and not in the middle of a dictation, which the next tick waits
/// out.
pub(crate) fn reload_due(changed: bool, listen_on: bool, recording: bool) -> bool {
    changed && listen_on && !recording
}

/// listen's hush: whatever say is on in this process stops speaking;
/// with say off, nothing.
fn hush_for(slot: Hush) -> impl Fn() + Send + 'static {
    move || {
        let speech = slot.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(speech) = speech {
            speech.hush();
        }
    }
}

struct Daemon {
    /// The part a developer run turns on alone; nothing is saved then.
    forced: Option<Part>,
    /// Which parts are on, as saved.
    parts: Parts,
    say: SayPart,
    listen: ListenPart,
    hush: Hush,
    /// listen's options: a developer run's, else the defaults.
    options: Arc<listen::part::Options>,
    /// `config.toml` as last read, and listen's settings in it.
    config_text: Option<String>,
    listen_config: listen::config::Config,
    /// Numbers each load of listen, so one no longer wanted is told apart.
    generation: u64,
    messages: mpsc::Sender<Message>,
}

impl Daemon {
    fn new(forced: Option<Forced>, messages: mpsc::Sender<Message>) -> Daemon {
        let (forced, options) = match forced {
            None => (None, listen::part::Options::default()),
            Some(Forced::Say) => (Some(Part::Say), listen::part::Options::default()),
            Some(Forced::Listen(options)) => (Some(Part::Listen), options),
        };
        let mut daemon = Daemon {
            forced,
            parts: Parts::default(),
            say: SayPart::Off,
            listen: ListenPart::Off,
            hush: Hush::default(),
            options: Arc::new(options),
            config_text: None,
            listen_config: listen::config::Config::default(),
            generation: 0,
            messages,
        };
        daemon.read_config();
        daemon
    }

    /// Turns on the parts, then answers until stopped, or until a forced
    /// part fails.
    async fn serve(&mut self, received: &mut mpsc::Receiver<Message>) -> anyhow::Result<()> {
        self.start().await;
        let mut tick = tokio::time::interval(TICK);
        let stopped = stopped();
        tokio::pin!(stopped);
        loop {
            if let Some(why) = self.forced_failure() {
                anyhow::bail!("{why}");
            }
            tokio::select! {
                () = &mut stopped => return Ok(()),
                message = received.recv() => match message {
                    Some(Message::Client { line, connection }) => self.answer(&line, connection).await,
                    Some(Message::Loaded { generation, listen }) => self.loaded(generation, listen).await,
                    None => return Ok(()),
                },
                _ = tick.tick() => self.tick().await,
            }
        }
    }

    /// The forced part, or the parts saved on, say first.
    async fn start(&mut self) {
        let parts = match self.forced {
            Some(part) => {
                let mut parts = Parts::default();
                parts.set(part, true);
                parts
            }
            None => {
                self.parts = Parts::load(&parts::file());
                self.parts
            }
        };
        if parts.say
            && let Err(e) = self.say_on().await
        {
            let why = format!("{e:#}");
            warn!("say failed: {why}");
            self.say = SayPart::Failed(why);
        }
        if parts.listen {
            self.listen_on();
        }
    }

    async fn answer(&mut self, line: &str, mut connection: Box<dyn Connection>) {
        self.check_parts().await;
        let reply = match Request::parse(line) {
            Some(request) => self.reply(request).await,
            None => error(&format!("unknown command \"{line}\"")),
        };
        if let Err(e) = writeln!(connection, "{reply}") {
            tracing::debug!("socket client: {e}");
        }
    }

    async fn reply(&mut self, request: Request) -> String {
        match request {
            Request::Status => serde_json::to_string(&self.status())
                .unwrap_or_else(|e| error(&format!("status: {e}"))),
            Request::On(part) => {
                let turned = match part {
                    Part::Say => self.say_on().await,
                    Part::Listen => {
                        self.listen_on();
                        Ok(())
                    }
                };
                match turned {
                    Ok(()) => {
                        self.choose(part, true);
                        "ok".to_string()
                    }
                    Err(e) => error(&format!("{e:#}")),
                }
            }
            Request::Off(part) => {
                let stopped = match part {
                    Part::Say => self.say_off().await,
                    Part::Listen => self.listen_off().await,
                };
                self.choose(part, false);
                if stopped { "stopped" } else { "not running" }.to_string()
            }
            Request::Key(verb) => self.key(verb),
            Request::Hear => error("not yet"),
        }
    }

    /// Saves `part` as on or off when that changes the choice, but not in
    /// a developer run, which leaves it alone.
    fn choose(&mut self, part: Part, on: bool) {
        if self.forced.is_some() || self.parts.is_on(part) == on {
            return;
        }
        self.parts.set(part, on);
        if let Err(e) = self.parts.save(&parts::file()) {
            warn!("{e:#}");
        }
    }

    /// Turns say on, unless it is: it binds its port now and loads its
    /// models behind the server. Fails, leaving say as it was, when the
    /// port is taken.
    async fn say_on(&mut self) -> anyhow::Result<()> {
        if matches!(self.say, SayPart::On(_)) {
            return Ok(());
        }
        let say = Say::on(say::config::Config::load()).await?;
        *self.hush.lock().unwrap_or_else(PoisonError::into_inner) = Some(say.speech());
        self.say = SayPart::On(say);
        Ok(())
    }

    /// Turns say off; whether it was on, or failed, which off clears.
    async fn say_off(&mut self) -> bool {
        self.hush
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        match std::mem::replace(&mut self.say, SayPart::Off) {
            SayPart::On(say) => {
                say.off().await;
                true
            }
            SayPart::Failed(_) => true,
            SayPart::Off => false,
        }
    }

    /// Starts loading listen on a blocking thread, unless it is on or
    /// starting: its model first if missing, then the recogniser. What
    /// came of it comes back as a message.
    fn listen_on(&mut self) {
        if matches!(
            self.listen,
            ListenPart::Starting { .. } | ListenPart::On { .. }
        ) {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        let config = self.listen_config.clone();
        let models = common::paths::cache_dir();
        let present = listen::models::present(&models);
        let doing = Arc::new(Mutex::new(if present { LOADING } else { FETCHING }));
        let (loading, said) = (config.clone(), doing.clone());
        let (options, hush) = (self.options.clone(), hush_for(self.hush.clone()));
        let messages = self.messages.clone();
        tokio::task::spawn_blocking(move || {
            let loaded = panic::catch_unwind(AssertUnwindSafe(|| {
                load(loading, &options, &models, hush, &said)
            }))
            .unwrap_or_else(|_| Err(anyhow::anyhow!("listen panicked while starting")));
            let _ = messages.blocking_send(Message::Loaded {
                generation,
                listen: loaded,
            });
        });
        self.listen = ListenPart::Starting {
            generation,
            config,
            doing,
        };
    }

    /// listen as it came from the thread loading it: on, or failed; or,
    /// turned off or on again while it loaded, off at once.
    async fn loaded(&mut self, generation: u64, loaded: anyhow::Result<Listen>) {
        let wanted = matches!(
            self.listen,
            ListenPart::Starting { generation: wanted, .. } if wanted == generation
        );
        match loaded {
            Ok(listen) if !wanted => off(listen).await,
            Ok(listen) => {
                if let ListenPart::Starting { config, .. } =
                    std::mem::replace(&mut self.listen, ListenPart::Off)
                {
                    self.listen = ListenPart::On { listen, config };
                }
            }
            Err(e) if wanted => {
                let why = format!("{e:#}");
                warn!("listen failed: {why}");
                self.listen = ListenPart::Failed(why);
            }
            Err(_) => {}
        }
    }

    /// Turns listen off; whether it was on, starting, or failed, which
    /// off clears. One still loading is turned off once it has.
    async fn listen_off(&mut self) -> bool {
        match std::mem::replace(&mut self.listen, ListenPart::Off) {
            ListenPart::On { listen, .. } => {
                off(listen).await;
                true
            }
            ListenPart::Starting { .. } | ListenPart::Failed(_) => true,
            ListenPart::Off => false,
        }
    }

    fn key(&self, verb: Verb) -> String {
        match &self.listen {
            ListenPart::On { listen, .. } => {
                let mut sent = listen.key(verb.key_event());
                if verb == Verb::Toggle {
                    sent = sent.and_then(|()| listen.key(KeyEvent::Up));
                }
                match sent {
                    Ok(()) => "ok".to_string(),
                    Err(e) => error(&format!("{e:#}")),
                }
            }
            ListenPart::Starting { .. } => error("listen is starting"),
            ListenPart::Off | ListenPart::Failed(_) => {
                error("listen is off; `voice start listen` turns it on")
            }
        }
    }

    /// Every 2 s: a part that ended on its own, and listen's settings.
    async fn tick(&mut self) {
        self.check_parts().await;
        self.read_config();
        let (on, changed, recording) = match &self.listen {
            ListenPart::On { listen, config } => (
                true,
                *config != self.listen_config,
                listen.status().recording,
            ),
            _ => (false, false, false),
        };
        if reload_due(changed, on, recording) {
            info!("listen settings changed; starting listen again");
            self.listen_off().await;
            self.listen_on();
        }
    }

    /// A part that ended on its own since it was last looked at is off;
    /// one that failed is kept as failed, with why.
    async fn check_parts(&mut self) {
        let say = match &self.say {
            SayPart::On(say) => Some(say.state()),
            SayPart::Off | SayPart::Failed(_) => None,
        };
        match say {
            Some(State::Failed(why)) => {
                warn!("say failed: {why}");
                self.say_off().await;
                self.say = SayPart::Failed(why);
            }
            Some(State::Stopped) => {
                info!("say stopped");
                self.say_off().await;
            }
            Some(State::Starting(_) | State::On) | None => {}
        }
        let ended = match &self.listen {
            ListenPart::On { listen, .. } => listen.ended(),
            _ => None,
        };
        if let Some(why) = ended {
            warn!("listen failed: {why}");
            self.listen_off().await;
            self.listen = ListenPart::Failed(why);
        }
    }

    /// Reads `config.toml` and, when its text has changed, listen's
    /// settings in it, logging what is wrong with them.
    fn read_config(&mut self) {
        let path = common::paths::config_file();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                tracing::debug!("cannot read {}: {e}", path.display());
                return;
            }
        };
        if self.config_text.as_ref() == Some(&text) {
            return;
        }
        let (config, warnings) = listen::config::Config::parse(&text);
        for warning in warnings {
            warn!("{warning}");
        }
        self.config_text = Some(text);
        self.listen_config = config;
    }

    /// Why the part a developer run is for failed, once it has.
    fn forced_failure(&self) -> Option<&str> {
        match (self.forced?, &self.say, &self.listen) {
            (Part::Say, SayPart::Failed(why), _) | (Part::Listen, _, ListenPart::Failed(why)) => {
                Some(why)
            }
            _ => None,
        }
    }

    fn status(&self) -> DaemonStatus {
        DaemonStatus {
            version: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
            say: self.say_status(),
            listen: self.listen_status(),
        }
    }

    fn say_status(&self) -> PartStatus {
        match &self.say {
            SayPart::Off => PartStatus::default(),
            SayPart::On(say) => match say.state() {
                State::Starting(doing) => part(PartState::Starting, Some(doing)),
                State::On => part(PartState::On, None),
                State::Failed(why) => part(PartState::Failed, Some(why)),
                State::Stopped => PartStatus::default(),
            },
            SayPart::Failed(why) => part(PartState::Failed, Some(why.clone())),
        }
    }

    fn listen_status(&self) -> PartStatus {
        match &self.listen {
            ListenPart::Off => PartStatus::default(),
            ListenPart::Starting { doing, .. } => {
                let doing = *doing.lock().unwrap_or_else(PoisonError::into_inner);
                part(PartState::Starting, Some(doing.to_string()))
            }
            ListenPart::On { listen, .. } => {
                let status = listen.status();
                PartStatus {
                    state: PartState::On,
                    recogniser: Some(status.engine),
                    key: Some(status.key),
                    recording: Some(status.recording),
                    dictations: Some(status.dictations),
                    last_error: status.last_error,
                    ..PartStatus::default()
                }
            }
            ListenPart::Failed(why) => part(PartState::Failed, Some(why.clone())),
        }
    }
}

/// A part's status with nothing more than its state and detail.
fn part(state: PartState, detail: Option<String>) -> PartStatus {
    PartStatus {
        state,
        detail,
        ..PartStatus::default()
    }
}

/// listen, its model fetched first if it is missing, as `doing` says.
/// Blocks for seconds, minutes for a fetch.
fn load(
    config: listen::config::Config,
    options: &listen::part::Options,
    models: &Path,
    hush: impl Fn() + Send + 'static,
    doing: &Mutex<&'static str>,
) -> anyhow::Result<Listen> {
    listen::models::ensure(models)?;
    *doing.lock().unwrap_or_else(PoisonError::into_inner) = LOADING;
    let files = listen::session::Files {
        vocabulary: common::paths::vocabulary_file(),
        history: common::paths::history_file(),
    };
    Listen::on(config, options, models, files, hush)
}

/// Waits, off the async threads, for listen to stop.
async fn off(listen: Listen) {
    if let Err(e) = tokio::task::spawn_blocking(move || listen.off()).await {
        warn!("listen did not stop: {e}");
    }
}

/// Ctrl+C or, on unix, SIGTERM, as launchd stops a job.
async fn stopped() {
    tokio::select! {
        () = ctrl_c() => {}
        () = terminated() => {}
    }
}

/// A Ctrl+C. None ever comes when it cannot be listened for, as for a
/// daemon with no console: `voice stop` turns its parts off.
async fn ctrl_c() {
    if let Err(e) = tokio::signal::ctrl_c().await {
        warn!("Ctrl+C will not stop voice: {e}");
        std::future::pending::<()>().await;
    }
}

#[cfg(unix)]
async fn terminated() {
    use tokio::signal::unix::{SignalKind, signal};
    match signal(SignalKind::terminate()) {
        Ok(mut terminate) => {
            terminate.recv().await;
        }
        Err(e) => {
            warn!("SIGTERM will not stop voice: {e}");
            std::future::pending::<()>().await;
        }
    }
}

/// No SIGTERM here: Task Scheduler ends the process.
#[cfg(not(unix))]
async fn terminated() {
    std::future::pending::<()>().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use say::config::Settings;
    use say::engine::{Output, ToneTts};
    use say::language::Language;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Instant;

    #[test]
    fn a_listen_setting_waits_for_the_dictation_in_progress() {
        assert!(reload_due(true, true, false));
        assert!(!reload_due(true, true, true), "after the dictation");
        assert!(!reload_due(true, false, false), "listen is off");
        assert!(!reload_due(true, false, true));
        for (on, recording) in [(true, false), (true, true), (false, false)] {
            assert!(!reload_due(false, on, recording), "nothing changed");
        }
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

    #[test]
    fn a_dictation_hushes_the_say_in_this_process_and_nothing_when_say_is_off() {
        let slot: Hush = Arc::new(Mutex::new(None));
        let hush = hush_for(slot.clone());
        hush();

        let speech = Arc::new(Speech::new(
            Arc::new(ToneTts),
            Arc::new(Endless::default()),
            600,
            say::voices::default_voice(),
        ));
        *slot.lock().unwrap() = Some(speech.clone());
        speech
            .speak("one two three", Language::English, Settings::default())
            .unwrap();
        assert!(speech.speaking());
        hush();
        let deadline = Instant::now() + Duration::from_secs(1);
        while speech.speaking() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!speech.speaking(), "still speaking 1 s after the hush");
    }
}
