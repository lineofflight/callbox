//! listen as a part that turns on and off inside a process: on, it
//! loads the recogniser, watches the key and runs dictations on a thread
//! of its own; off, it cancels any dictation as Esc does and lets go of
//! the recogniser, the key and the microphone.

use crate::audio::{Capturer, File, Mic, speakers};
use crate::config::{Config, Key};
use crate::engine::{self, Recognizer, SAMPLE_RATE};
use crate::fix;
use crate::history;
use crate::keys::{self, KeyEvent, Listener};
use crate::learn::{self, Learner};
use crate::output::{self, Capture, Output};
use crate::secure::{Secure, Watch};
use crate::session::{Event, Files, Hush, Refusal, Session, Status, Voice};
use anyhow::{Context, Result, anyhow, bail};
use common::Feeds;
use common::spoken::Spoken;
use common::words::Words;
use common::{Changed, Os};
use std::any::Any;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How long `hear` waits for the session to answer.
const ANSWER: Duration = Duration::from_secs(2);
/// How long `off` waits for the session to end.
const STOP: Duration = Duration::from_secs(5);
/// The last id `hear` gave, in any listen: a stale `client_done` from a
/// listen turned off cannot then stop the next one's dictation.
static HEARD: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Default)]
pub struct Options {
    /// Hear this WAV file instead of the microphone.
    pub input: Option<PathBuf>,
    /// Append what would be typed to this file instead of typing it.
    pub output: Option<PathBuf>,
    /// Do not watch the key; only the socket starts dictations.
    pub no_keys: bool,
}

/// Smart Turn, where it runs and its model is in `models`, warmed up:
/// a tapped dictation whose voice sounds finished ends sooner (`turn`).
#[cfg(target_os = "macos")]
fn voice(models: &Path) -> Option<Voice> {
    let started = Instant::now();
    let mut model = match crate::smart_turn::SmartTurn::load(models)
        .and_then(|mut model| model.finished(&[0.0; SAMPLE_RATE as usize]).map(|_| model))
    {
        Ok(model) => model,
        Err(e) => {
            tracing::info!("Smart Turn not loaded, so words alone end a tapped dictation: {e:#}");
            return None;
        }
    };
    tracing::info!(
        "Smart Turn ready in {:.1} s",
        started.elapsed().as_secs_f32()
    );
    Some(Box::new(move |audio| {
        let asked = Instant::now();
        match model.finished(audio) {
            Ok(finished) => {
                tracing::debug!("Smart Turn heard in {} ms", asked.elapsed().as_millis());
                Some(finished)
            }
            Err(e) => {
                tracing::warn!("Smart Turn failed: {e:#}");
                None
            }
        }
    }))
}

#[cfg(not(target_os = "macos"))]
fn voice(_: &Path) -> Option<Voice> {
    None
}

/// listen, running dictations until `off`.
pub struct Listen {
    events: Sender<Event>,
    status: Arc<Mutex<Status>>,
    /// Held: dropped, it stops watching the key.
    tap: Option<Listener>,
    /// Watches secure input while the key is watched; dropped, it stops.
    watch: Option<Watch>,
    /// What it sees.
    secure: Secure,
    session: JoinHandle<()>,
    /// Why the session ended, once it has.
    ended: Arc<OnceLock<String>>,
}

impl Listen {
    /// Loads and warms up the recogniser, which takes seconds, so the
    /// caller runs it off its async threads, with the offline encoder
    /// where this system hears dictations again (`fix::offered`); then
    /// opens the microphone or `options.input`, the keyboard or
    /// `options.output`, and is on, learning projects' vocabulary with
    /// the system's model (`learn::system`). With `config.history` off, the
    /// dictations kept are forgotten. `changed` is told as each dictation
    /// starts and stops, what the microphone hears is heard in `feeds`'
    /// level, each dictation's words are noted in its words, and each is
    /// heard with the terms agents said, its spoken. Live mode
    /// asks `speaking` whether say speaks.
    #[allow(clippy::too_many_arguments)]
    pub fn on(
        config: Config,
        options: &Options,
        models: &Path,
        files: Files,
        hush: impl Fn() -> Box<dyn Hush> + Send + 'static,
        speaking: impl Fn() -> bool + Send + 'static,
        changed: Changed,
        feeds: Feeds,
    ) -> Result<Listen> {
        let started = Instant::now();
        let mut engine = engine::load(config.language, models, fix::offered(Os::HERE))?;
        // The first pass through a model compiles it; do that now, not on
        // the first word, nor, for the offline encoder, as the first
        // dictation ends.
        engine::transcribe(engine.as_mut(), &vec![0.0; SAMPLE_RATE as usize], 1600)
            .context("warming up the recogniser")?;
        engine
            .reread()
            .context("warming up the recogniser's offline encoder")?;
        tracing::info!(
            "{} ready in {:.1} s",
            engine.name(),
            started.elapsed().as_secs_f32()
        );

        let capturer: Box<dyn Capturer> = match &options.input {
            Some(path) => Box::new(File::open(path.clone())?),
            None => Box::new(Mic { level: feeds.level }),
        };
        let output: Box<dyn Output> = match &options.output {
            Some(path) => Box::new(Capture::new(path.clone())),
            None => output::system()?,
        };
        if !config.history
            && let Err(e) = history::clear(&files.history)
        {
            tracing::warn!("could not forget the dictations kept: {e:#}");
        }
        let watch_key = !options.no_keys;
        // The microphone's own, where it is the microphone heard.
        let vad = match options.input {
            Some(_) => || None,
            None => crate::audio::vad::detect,
        };
        Listen::start(
            config,
            engine,
            capturer,
            output,
            files,
            watch_key,
            (hush, speaking),
            changed,
            (feeds.words, feeds.spoken),
            learn::system(),
            (voice(models), vad),
        )
    }

    /// As `on`, with what it would load and open given, the key watched
    /// only with `watch_key`, and projects' vocabulary learned by
    /// `learner`, if one is given.
    #[allow(clippy::too_many_arguments)]
    pub fn on_with(
        config: Config,
        engine: Box<dyn Recognizer>,
        capturer: Box<dyn Capturer>,
        output: Box<dyn Output>,
        files: Files,
        watch_key: bool,
        hush: impl Fn() -> Box<dyn Hush> + Send + 'static,
        changed: Changed,
        words: Words,
        learner: Option<Learner>,
    ) -> Result<Listen> {
        let never = || false;
        Listen::start(
            config,
            engine,
            capturer,
            output,
            files,
            watch_key,
            (hush, never),
            changed,
            (words, Spoken::default()),
            learner,
            (None, || None),
        )
    }

    /// As `on_with`, a tapped dictation's voice judged by `voice`, say
    /// both held and asked whether it speaks, and live mode hearing you
    /// over it with `vad`.
    #[allow(clippy::too_many_arguments)]
    fn start(
        config: Config,
        engine: Box<dyn Recognizer>,
        capturer: Box<dyn Capturer>,
        output: Box<dyn Output>,
        files: Files,
        watch_key: bool,
        (hush, speaking): (
            impl Fn() -> Box<dyn Hush> + Send + 'static,
            impl Fn() -> bool + Send + 'static,
        ),
        changed: Changed,
        (words, spoken): (Words, Spoken),
        learner: Option<Learner>,
        (voice, vad): (Option<Voice>, fn() -> Option<crate::audio::vad::Voice>),
    ) -> Result<Listen> {
        let status = Arc::new(Mutex::new(Status {
            engine: engine.name().to_string(),
            key: keys::named(config.key, keys::OWN),
            ..Status::default()
        }));
        let recording = Arc::new(AtomicBool::new(false));
        let touched = Arc::new(AtomicU64::new(0));
        let (events, received) = channel();
        let tap = if watch_key {
            let touched = touched.clone();
            watch(
                config.key,
                recording.clone(),
                touched,
                events.clone(),
                &status,
            )?
        } else {
            None
        };
        // Secure input matters only to the key: a client's words reach it
        // with no key pressed.
        let watch = if tap.is_some() {
            Some(Watch::start()?)
        } else {
            None
        };
        let secure = watch.as_ref().map(Watch::secure).unwrap_or_default();
        let mut session = Session::new(
            config,
            files,
            engine,
            capturer,
            output,
            recording.clone(),
            status.clone(),
        )
        .securing(secure.clone())
        .hushing(hush)
        .minding(speaking)
        .telling(changed.clone())
        .showing(words)
        .hearing(spoken)
        .detecting(vad);
        if let Some(learner) = learner {
            session = session.learning(learner);
        }
        if let Some(voice) = voice {
            session = session.judging(voice);
        }
        // Joined to the last only where every key and click that may move
        // the cursor is seen.
        if tap.is_some() {
            session = session.watching(touched);
        }
        let ended = Arc::new(OnceLock::new());
        let end = ended.clone();
        let shared = status.clone();
        let session = thread::Builder::new()
            .name("listen-session".into())
            .spawn(move || {
                let ran = panic::catch_unwind(AssertUnwindSafe(|| session.run(received)));
                let why = match ran {
                    Ok(()) => "dictation stopped".to_string(),
                    Err(panic) => {
                        // Esc is the apps' again.
                        let was = recording.swap(false, Ordering::SeqCst);
                        let mut status = shared.lock().unwrap_or_else(PoisonError::into_inner);
                        status.recording = false;
                        status.live = false;
                        drop(status);
                        if was {
                            changed.tell();
                        }
                        format!("dictation panicked: {}", message(&*panic))
                    }
                };
                let _ = end.set(why);
            })?;
        tracing::info!("dictation on");
        Ok(Listen {
            events,
            status,
            tap,
            watch,
            secure,
            session,
            ended,
        })
    }

    /// The key went down or up, or another key or Esc was pressed.
    pub fn key(&self, event: KeyEvent) -> Result<()> {
        self.send(Event::Key(event, Instant::now()))
    }

    /// Starts a dictation whose words go to `client` instead of the
    /// keyboard, as a tap would; its id, for `client_done`. Fails while
    /// another dictation runs, or when the recording will not start.
    pub fn hear(&self, client: Box<dyn Output>) -> Result<u64> {
        let id = HEARD.fetch_add(1, Ordering::SeqCst) + 1;
        let (started, answer) = channel();
        self.send(Event::Hear {
            client,
            id,
            started,
        })?;
        match answer.recv_timeout(ANSWER) {
            Ok(Ok(())) => Ok(id),
            Ok(Err(Refusal::Busy)) => bail!("a dictation is already running"),
            Ok(Err(Refusal::Unrecorded(why))) => bail!("dictation {why}"),
            Err(RecvTimeoutError::Timeout) => bail!("dictation did not answer within 2 s"),
            Err(RecvTimeoutError::Disconnected) => bail!("dictation is stopping"),
        }
    }

    /// Live mode on, off, or, with `None`, flipped (`crate::live`): whether
    /// it now is on. Fails while the key or a client dictates, or when the
    /// microphone will not open.
    pub fn live(&self, on: Option<bool>) -> Result<bool> {
        let (done, answer) = channel();
        self.send(Event::Live { on, done })?;
        match answer.recv_timeout(ANSWER) {
            Ok(Ok(on)) => Ok(on),
            Ok(Err(Refusal::Busy)) => bail!("a dictation is running"),
            Ok(Err(Refusal::Unrecorded(why))) => bail!("live mode {why}"),
            Err(RecvTimeoutError::Timeout) => bail!("dictation did not answer within 2 s"),
            Err(RecvTimeoutError::Disconnected) => bail!("dictation is stopping"),
        }
    }

    /// The client of dictation `id` is done: it stops, as the quiet stops
    /// a tapped one.
    pub fn client_done(&self, id: u64) {
        let _ = self.send(Event::ClientDone(id));
    }

    /// What `callbox status` shows, even once a panic in the session has
    /// poisoned the lock, and secure input while it lasts.
    pub fn status(&self) -> Status {
        let mut status = self
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        status.secure_input = self.secure.lasting();
        status
    }

    /// Why listen ended on its own, once it has.
    pub fn ended(&self) -> Option<String> {
        self.ended.get().cloned()
    }

    /// Cancels any dictation, as Esc does, stops watching the key, and
    /// waits up to 5 s for the session to end, letting go of the
    /// recogniser and the microphone with it; then for the speakers to
    /// come back up, as callbox may end once this returns.
    pub fn off(self) {
        let _ = self.events.send(Event::Off);
        drop(self.tap);
        drop(self.watch);
        let deadline = Instant::now() + STOP;
        while !self.session.is_finished() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        if self.session.is_finished() {
            let _ = self.session.join();
        } else {
            tracing::warn!("dictation did not stop within 5 s");
        }
        speakers::settle();
        tracing::info!("dictation off");
    }

    fn send(&self, event: Event) -> Result<()> {
        self.events
            .send(event)
            .map_err(|_| anyhow!("dictation is stopping"))
    }
}

/// Watches `key`, forwarding what it does to the session until the tap is
/// dropped. A key that cannot be watched is logged and kept as the last
/// error, and listen runs on without it.
fn watch(
    key: Key,
    recording: Arc<AtomicBool>,
    touched: Arc<AtomicU64>,
    events: Sender<Event>,
    status: &Mutex<Status>,
) -> Result<Option<Listener>> {
    let (tx, pressed) = channel();
    // Ends with the key's own thread, which ends with the tap.
    thread::Builder::new()
        .name("listen-key-events".into())
        .spawn(move || {
            for (event, at) in pressed {
                if events.send(Event::Key(event, at)).is_err() {
                    return;
                }
            }
        })?;
    match keys::listen(key, recording, touched, tx) {
        Ok(tap) => {
            tracing::info!("dictation ready: {}", keys::named(key, keys::OWN));
            Ok(Some(tap))
        }
        Err(e) => {
            let error = format!("the key is not watched: {e:#}");
            tracing::warn!("{error}");
            status.lock().unwrap().last_error = Some(error);
            Ok(None)
        }
    }
}

/// What a panic said.
fn message(panic: &(dyn Any + Send)) -> &str {
    if let Some(message) = panic.downcast_ref::<&str>() {
        message
    } else if let Some(message) = panic.downcast_ref::<String>() {
        message
    } else {
        "no message"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::{Deaf, Script, Silence, Typed, within_10s};
    use crate::trigger::HOLD;

    /// listen on `engine`, typing into `typed`, its files in `dir`, with
    /// no key, sound or history.
    fn on(engine: Box<dyn Recognizer>, typed: &Typed, dir: &Path) -> Listen {
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        let files = Files {
            vocabulary: dir.join("vocabulary.txt"),
            config: dir.join("config.toml"),
            history: dir.join("history.txt"),
        };
        let output = Box::new(typed.clone());
        Listen::on_with(
            config,
            engine,
            Box::new(Silence),
            output,
            files,
            false,
            || Box::new(()),
            Changed::default(),
            common::words::Words::default(),
            None,
        )
        .unwrap()
    }

    /// Panics as it hears.
    struct Boom;
    impl Recognizer for Boom {
        fn name(&self) -> &'static str {
            "boom"
        }
        fn reset(&mut self) {}
        fn push(&mut self, _samples: &[f32]) -> Result<String> {
            panic!("boom")
        }
        fn finish(&mut self) -> Result<String> {
            Ok(String::new())
        }
    }

    #[test]
    fn listen_on_runs_dictations_and_off_ends_them() {
        let dir = tempfile::tempdir().unwrap();
        let typed = Typed::default();
        let listen = on(Box::new(Script(vec!["Hello "])), &typed, dir.path());
        assert_eq!(listen.status().engine, "script");
        listen.key(KeyEvent::Down).unwrap();
        std::thread::sleep(HOLD);
        listen.key(KeyEvent::Up).unwrap();
        assert!(within_10s(|| *typed.text.lock().unwrap() == "Hello "));
        assert_eq!(listen.status().dictations, 1);
        let started = Instant::now();
        listen.off();
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    /// A dictation starting and stopping is told, for `callbox now`, and
    /// nothing else is.
    #[test]
    fn a_dictation_starting_and_stopping_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        let files = Files {
            vocabulary: dir.path().join("vocabulary.txt"),
            config: dir.path().join("config.toml"),
            history: dir.path().join("history.txt"),
        };
        let told = Arc::new(AtomicU64::new(0));
        let count = told.clone();
        let changed = common::Changed::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        let listen = Listen::on_with(
            config,
            Box::new(Script(vec!["Hello "])),
            Box::new(Silence),
            Box::new(Typed::default()),
            files,
            false,
            || Box::new(()),
            changed,
            common::words::Words::default(),
            None,
        )
        .unwrap();
        let told = || told.load(Ordering::SeqCst);
        listen.key(KeyEvent::Down).unwrap();
        assert!(within_10s(|| listen.status().recording && told() == 1));
        std::thread::sleep(HOLD);
        listen.key(KeyEvent::Up).unwrap();
        assert!(within_10s(|| !listen.status().recording && told() == 2));
        assert!(within_10s(|| listen.status().dictations == 1));
        listen.off();
        assert_eq!(told(), 2);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn off_waits_for_the_volume_to_come_back_up() {
        use speakers::RAISING;
        let dir = tempfile::tempdir().unwrap();
        let listen = on(Box::new(Script(vec![])), &Typed::default(), dir.path());
        let up = Arc::new(AtomicBool::new(false));
        let raised = up.clone();
        *RAISING.lock().unwrap() = Some(thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            raised.store(true, Ordering::SeqCst);
        }));
        listen.off();
        assert!(up.load(Ordering::SeqCst), "callbox may end as off returns");
    }

    #[test]
    fn a_panic_in_the_session_ends_listen_and_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let listen = on(Box::new(Boom), &Typed::default(), dir.path());
        assert_eq!(listen.ended(), None);
        listen.key(KeyEvent::Down).unwrap();
        assert!(within_10s(|| listen.ended().is_some()));
        assert_eq!(listen.ended().as_deref(), Some("dictation panicked: boom"));
        assert!(!listen.status().recording, "Esc would still be listen's");
        let e = listen.key(KeyEvent::Up).unwrap_err();
        assert_eq!(e.to_string(), "dictation is stopping");
        listen.off();
    }

    #[test]
    fn hear_is_refused_while_busy() {
        let dir = tempfile::tempdir().unwrap();
        let listen = on(Box::new(Script(vec![])), &Typed::default(), dir.path());
        listen.key(KeyEvent::Down).unwrap();
        let e = listen.hear(Box::new(Typed::default())).unwrap_err();
        assert!(
            e.to_string().contains("a dictation is already running"),
            "{e}"
        );
        listen.key(KeyEvent::Up).unwrap();
        listen.off();
    }

    #[test]
    fn hear_says_why_the_microphone_would_not_open() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        let files = Files {
            vocabulary: dir.path().join("vocabulary.txt"),
            config: dir.path().join("config.toml"),
            history: dir.path().join("history.txt"),
        };
        let keyboard = Box::new(Typed::default());
        let engine = Box::new(Script(vec![]));
        let listen = Listen::on_with(
            config,
            engine,
            Box::new(Deaf),
            keyboard,
            files,
            false,
            || Box::new(()),
            Changed::default(),
            common::words::Words::default(),
            None,
        )
        .unwrap();
        let e = listen.hear(Box::new(Typed::default())).unwrap_err();
        assert_eq!(e.to_string(), "dictation cannot record: no microphone");
        listen.off();
    }

    #[test]
    fn each_listen_numbers_its_dictations_apart() {
        let dir = tempfile::tempdir().unwrap();
        let mut ids = Vec::new();
        for _ in 0..2 {
            let listen = on(Box::new(Script(vec![])), &Typed::default(), dir.path());
            ids.push(listen.hear(Box::new(Typed::default())).unwrap());
            listen.off();
        }
        assert_ne!(
            ids[0], ids[1],
            "a stale client's stop would end the next one"
        );
    }

    #[test]
    fn a_client_dictation_ends_when_its_client_is_done() {
        let dir = tempfile::tempdir().unwrap();
        let keyboard = Typed::default();
        let listen = on(Box::new(Script(vec!["Hello "])), &keyboard, dir.path());
        let client = Typed::default();
        let id = listen.hear(Box::new(client.clone())).unwrap();
        listen.client_done(id);
        assert!(within_10s(|| Arc::strong_count(&client.text) == 1));
        assert_eq!(*client.text.lock().unwrap(), "Hello ");
        assert_eq!(*keyboard.text.lock().unwrap(), "");
        assert_eq!(listen.status().dictations, 1);
        listen.off();
    }
}
