//! `woofer run`: the one daemon. It serves the socket, runs say for as
//! long as it runs, turns listen on and off as asked and remembers which
//! in `parts.toml`, starts listen again when its settings change, keeps a
//! part that failed as failed, with why, and ends when asked to stop.
//!
//! On a Mac listen turns on only once macOS has granted it what it needs,
//! Accessibility and the Microphone, which the daemon checks without
//! prompting; until then listen waits, saying which is missing, and the
//! daemon asks only when `woofer dictation on` or the menu bar tells it
//! to. A grant given after woofer started has woofer start itself again:
//! macOS answers woofer as it did when woofer started, and a key tap sees
//! keys only in a process started after Accessibility was granted. So
//! while listen waits a fresh process, woofer run as `woofer trusted`,
//! checks both once a second. Under launchd woofer then exits, for a new
//! process; in a terminal it runs itself again in place, once: still
//! unable to see the grant, it waits and says so.
//!
//! A client can have listen hear it once, `woofer transcribe`: the words go
//! back over its connection as they come, never typed, and the daemon
//! logs only that a dictation started and stopped. `woofer clone` has it
//! record the client, whose samples go back the same way, with the
//! Microphone woofer holds; it logs only that it recorded, and how long.
//!
//! `woofer now` asks what woofer is doing: dictating, whose speech is
//! heard, and whether agents are muted. Its parts tell the daemon when
//! that may have changed, speech's line, gate or mute and a dictation
//! starting or stopping, and the daemon reads them again, numbers a
//! change and answers each client waiting for one; a client that goes
//! away meanwhile is let go at once.

pub mod parts;
pub mod protocol;

use crate::hear::{self, SocketOutput};
use crate::part::Part;
use crate::status::pronoun;
use common::Changed;
use common::Feeds;
use common::ipc::{self, Connection};
use listen::audio::{Capturer, Recorded};
use listen::grants::{Granter, Grants, Microphone, Needs};
use listen::keys::KeyEvent;
use listen::part::Listen;
use parts::Parts;
use protocol::{
    DaemonStatus, Grant, Now, PartState, PartStatus, RECORD_RATE, RECORD_SECONDS, Request, Verb,
    WAIT, error, refused,
};
use say::part::{Say, State};
use say::speech::{Deferred, Speech};
use std::io::Write;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, mpsc};
use tokio::time::MissedTickBehavior;
use tracing::{info, warn};

/// How often the daemon looks for a part that ended on its own, and at
/// the config file for listen's settings.
const TICK: Duration = Duration::from_secs(2);
/// How often listen's grants are checked while it waits for one.
const RECHECK: Duration = Duration::from_secs(1);
/// What listen starting is doing.
const FETCHING: &str = "fetching dictation's model";
const LOADING: &str = "loading the recogniser";
const RESTARTING: &str = "starting again to use the grant";
/// How often a recording for `woofer clone` is taken and sent.
const TAKE: Duration = Duration::from_millis(250);
/// The longest agents are kept quiet for a recording, should its thread
/// somehow never end: its `RECORD_SECONDS`, and some.
const QUIET: Duration = Duration::from_secs(RECORD_SECONDS as u64 + 10);
/// The longest agents wait for a dictation, should its end never come:
/// the longest one runs, and a minute to hear and type the rest.
const DICTATION: Duration = listen::session::LONGEST.saturating_add(Duration::from_secs(60));

/// Held while listen's model is fetched: a load started while another
/// still fetches would write the same files at once.
static FETCH: Mutex<()> = Mutex::new(());

/// The part a developer run turns on alone, with listen's options.
pub enum Forced {
    Say,
    Listen(listen::part::Options),
}

/// How the daemon runs.
pub struct Options {
    /// The one part to run, leaving the saved choice as it was.
    pub forced: Option<Forced>,
    /// Checks listen's grants, and asks for one when told to.
    pub granter: Box<dyn Granter>,
    /// Started by a service manager, launchd or Windows' supervisor,
    /// which starts it again after an exit that is not clean: as
    /// `--log-files` says.
    pub managed: bool,
    /// What `woofer clone` records with: the microphone, or the file a
    /// developer run of listen hears. listen opens its own.
    pub capturer: Box<dyn Capturer>,
}

/// Set on woofer run again in place for a grant, which, still unable to
/// see it, waits rather than run again a second time.
const RESTARTED: &str = "WOOFER_RESTARTED_FOR_GRANT";

/// What a dictation hushes: say's speech, in this process, once say is
/// on; none in a run of listen alone.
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
    /// The client of dictation `id` said `stop`, or went away.
    ClientDone(u64),
    /// The client waiting for a change as `id` went away.
    Unwaited(u64),
}

enum SayPart {
    /// No say: a run of listen alone, or woofer ending.
    Off,
    On(Say),
    /// It could not bind its port or load its models, or its server
    /// ended unasked: why.
    Failed(String),
}

enum ListenPart {
    Off,
    /// On, as saved, but for a grant macOS has yet to give: which.
    Waiting(String),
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
    /// It could not load, or its session ended: why, and the settings it
    /// had, so a change to them tries again.
    Failed {
        why: String,
        config: listen::config::Config,
    },
}

/// A client waiting, since `since`, for what woofer is doing to change.
/// Dropped, answered or not, it wakes the watch on the client, which lets
/// go of its handle, and so the connection closes.
struct Waiting {
    id: u64,
    since: Instant,
    client: Box<dyn Connection>,
}

impl Waiting {
    fn answer(mut self, line: &str) {
        if let Err(e) = writeln!(self.client, "{line}") {
            tracing::debug!("socket client: {e}");
        }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let _ = self.client.close_read();
    }
}

/// A recording for `woofer clone`, on a thread of its own; `stop` ends it
/// early, as woofer ends.
struct Recorder {
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

/// The daemon, until a `stop`, a `/shutdown` to say, Ctrl+C or, on unix,
/// SIGTERM, which turn listen off, then say. say runs from the start, and
/// listen too when it is saved on; a part that fails is kept as failed,
/// and the daemon runs on. With a part forced, that part alone runs, and
/// the run lasts as long as it does (`forced_outcome`). A grant given
/// since it started ends it the same way, then starts it again (`restart`),
/// once. Before its parts start it removes what an older woofer
/// cached that nothing reads now (`say::models::prune`).
pub async fn run(options: Options) -> anyhow::Result<()> {
    let (messages, mut received) = mpsc::channel(16);
    let handler = messages.clone();
    ipc::serve(&common::paths::socket(), move |line, connection| {
        let _ = handler.blocking_send(Message::Client { line, connection });
    })?;
    info!("woofer running, pid {}", std::process::id());
    say::models::prune(&common::paths::cache_dir());
    #[cfg(unix)]
    let managed = options.managed;
    let restarted = std::env::var_os(RESTARTED).is_some();
    let mut daemon = Daemon::new(options, messages, restarted);
    let ended = daemon.serve(&mut received).await;
    // A client that asks while woofer ends is let go at once, not kept.
    drop(received);
    daemon.record_off().await;
    daemon.listen_off().await;
    daemon.say_off().await;
    #[cfg(unix)]
    if daemon.restarting {
        restart(restart_for(managed));
    }
    ended
}

/// Whether listen starts again with changed settings: only while it is
/// on, or failed, and not in the middle of a dictation, which the next
/// tick waits out.
pub(crate) fn reload_due(changed: bool, listen_on: bool, recording: bool) -> bool {
    changed && listen_on && !recording
}

/// What turning listen on comes to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ListenPlan {
    /// A grant it needs is missing: which.
    Wait(String),
    /// A grant came after woofer started, which this process cannot use:
    /// which. woofer starts again.
    Restart(String),
    /// A grant came, but woofer, started again for one already, still
    /// cannot see it: which. listen waits, as starting again would repeat.
    Unseen(String),
    Start,
}

/// What turning listen on comes to, from the `grants` as they are, what
/// this run `needs`, the grants this process itself has `seen`, and
/// whether it is woofer `restarted` for a grant already.
pub(crate) fn plan_listen(
    grants: Grants,
    needs: Needs,
    seen: Grants,
    restarted: bool,
) -> ListenPlan {
    if let Some(missing) = grants.missing_for(needs) {
        return ListenPlan::Wait(missing);
    }
    match seen.missing_for(needs) {
        None => ListenPlan::Start,
        Some(unseen) if restarted => ListenPlan::Unseen(unseen),
        Some(unseen) => ListenPlan::Restart(unseen),
    }
}

/// How woofer starts again for a grant.
#[cfg(any(unix, test))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Restart {
    /// Exits, not cleanly, for the service manager to start a new
    /// process.
    Exit,
    /// Runs itself again in this process.
    Exec,
}

/// How woofer starts again: by exiting, when a service manager will start
/// a new process, the one sure to see the grant; by itself otherwise.
#[cfg(any(unix, test))]
pub(crate) fn restart_for(managed: bool) -> Restart {
    if managed {
        Restart::Exit
    } else {
        Restart::Exec
    }
}

/// The reply to `grant`: macOS asked, on a Mac; nothing to grant
/// elsewhere.
fn grant(granter: &dyn Granter, grant: Grant) -> String {
    if !cfg!(target_os = "macos") {
        return error("nothing to grant on this system");
    }
    match grant {
        Grant::Microphone => granter.ask_microphone(),
        Grant::Accessibility => granter.ask_accessibility(),
    }
    "ok".to_string()
}

/// What becomes of a developer run, given its part: it ends cleanly once
/// the part is off, as after a `/shutdown` or an `off`, and with the
/// error once it has failed; it goes on while the part is starting or on.
pub(crate) fn forced_outcome(part: &PartStatus) -> Option<anyhow::Result<()>> {
    match part.state {
        PartState::Off => Some(Ok(())),
        PartState::Failed => {
            let why = part.detail.as_deref().unwrap_or("failed");
            Some(Err(anyhow::anyhow!("{why}")))
        }
        PartState::Starting | PartState::On | PartState::Waiting => None,
    }
}

/// Why `record` is refused, if it is: a dictation is `dictating`, or the
/// Microphone this run `needs`, on a Mac unless it hears a file, is not
/// in the `grants`.
pub(crate) fn refuse_record(dictating: bool, grants: Grants, needs: Needs) -> Option<String> {
    if dictating {
        return Some(error("a dictation is already running"));
    }
    if needs.microphone && grants.microphone != Microphone::Granted {
        return Some(error(protocol::NO_MICROPHONE));
    }
    None
}

/// Writes `RECORD_SECONDS` of `recording` to `client` as it comes, a take
/// every `TAKE`, as little-endian f32, then stops it; less, should the
/// microphone fail, the client go or woofer end (`stop`).
fn send_recording(
    mut recording: Box<dyn Recorded>,
    client: &mut dyn Write,
    stop: &AtomicBool,
) -> anyhow::Result<()> {
    let mut left = (RECORD_SECONDS * RECORD_RATE) as usize;
    while left > 0 && !stop.load(Ordering::SeqCst) {
        std::thread::sleep(TAKE);
        let sent = recording
            .take_new()
            .and_then(|samples| Ok(send(client, &samples, &mut left)?));
        if let Err(e) = sent {
            recording.cancel();
            return Err(e);
        }
    }
    let rest = recording.stop()?;
    send(client, &rest, &mut left)?;
    Ok(())
}

/// Writes what `left` allows of `samples` to `client`, and counts it off.
fn send(client: &mut dyn Write, samples: &[f32], left: &mut usize) -> std::io::Result<()> {
    let samples = &samples[..samples.len().min(*left)];
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    client.write_all(&bytes)?;
    client.flush()?;
    *left -= samples.len();
    Ok(())
}

/// listen's hush: say, in this process, held as the key goes down, so
/// what agents say meanwhile waits until the dictation lets go of what
/// this returns, and stopped once the press is a dictation; in a run of
/// listen alone, nothing.
fn hush_for(slot: Hush) -> impl Fn() -> Box<dyn listen::session::Hush> + Send + 'static {
    move || {
        let speech = slot.lock().unwrap_or_else(PoisonError::into_inner).clone();
        match speech {
            Some(speech) => Box::new(Dictating {
                _deferred: speech.defer(DICTATION),
                speech,
            }),
            None => Box::new(()),
        }
    }
}

/// Whether say, in this process, speaks or has speech queued: live mode
/// hears nothing then on speakers. In a run of listen alone, never.
fn speaking_in(slot: Hush) -> impl Fn() -> bool + Send + 'static {
    move || {
        slot.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|speech| speech.speaking())
    }
}

/// say, held for a dictation: what agents say waits while this lives.
struct Dictating {
    speech: Arc<Speech>,
    _deferred: Deferred,
}

impl listen::session::Hush for Dictating {
    fn hush(&self) {
        self.speech.hush();
    }
}

struct Daemon {
    /// The part a developer run runs alone; nothing is saved then.
    forced: Option<Part>,
    /// Whether listen is on, as saved.
    parts: Parts,
    say: SayPart,
    listen: ListenPart,
    hush: Hush,
    /// listen's options: a developer run's, else the defaults.
    options: Arc<listen::part::Options>,
    granter: Box<dyn Granter>,
    /// Whether woofer had Accessibility as it started: a key tap made
    /// without it sees no keys, even once it is granted.
    trusted_at_start: bool,
    /// The grants as a fresh process last found them, while listen waited
    /// for one: this one's own check may answer as it did at the start.
    fresh: Option<Grants>,
    /// A fresh check failed, which was logged: once is enough.
    recheck_failed: bool,
    /// woofer run again in place for a grant, as `RESTARTED` says.
    restarted: bool,
    /// Told, once, that a grant is there but this process cannot see it.
    unseen: bool,
    /// `config.toml` as last read, and listen's settings in it.
    config_text: Option<String>,
    listen_config: listen::config::Config,
    /// Numbers each load of listen, so one no longer wanted is told apart.
    generation: u64,
    messages: mpsc::Sender<Message>,
    /// Asked to end: by a `stop`, or a `/shutdown` to say.
    stopping: bool,
    /// To end, then run again: a grant came after woofer started.
    restarting: bool,
    /// What `woofer clone` records with.
    capturer: Arc<dyn Capturer>,
    /// The last recording for `woofer clone`, running or done.
    recording: Option<Recorder>,
    /// What woofer is doing, as last read, numbered by its changes.
    now: Now,
    /// The clients waiting for it to change.
    waiting: Vec<Waiting>,
    /// Numbers each client that waits, so its going away is told apart.
    waiters: u64,
    /// Woken when a part tells of a change.
    stirred: Arc<Notify>,
    /// What is heard: the microphone's level, which listen notes, and
    /// speech's, which say notes and sends on `/level`, and a dictation's
    /// words, which listen notes and say sends on `/words`.
    feeds: Feeds,
}

impl Daemon {
    fn new(options: Options, messages: mpsc::Sender<Message>, restarted: bool) -> Daemon {
        let Options {
            forced,
            granter,
            capturer,
            ..
        } = options;
        let trusted_at_start = granter.check().accessibility;
        let (forced, options) = match forced {
            None => (None, listen::part::Options::default()),
            Some(Forced::Say) => (Some(Part::Speech), listen::part::Options::default()),
            Some(Forced::Listen(options)) => (Some(Part::Dictation), options),
        };
        let mut daemon = Daemon {
            forced,
            parts: Parts::default(),
            say: SayPart::Off,
            listen: ListenPart::Off,
            hush: Hush::default(),
            options: Arc::new(options),
            granter,
            trusted_at_start,
            fresh: None,
            recheck_failed: false,
            restarted,
            unseen: false,
            config_text: None,
            listen_config: listen::config::Config::default(),
            generation: 0,
            messages,
            stopping: false,
            restarting: false,
            capturer: Arc::from(capturer),
            recording: None,
            now: Now::default(),
            waiting: Vec::new(),
            waiters: 0,
            stirred: Arc::new(Notify::new()),
            feeds: Feeds::default(),
        };
        daemon.read_config();
        daemon
    }

    /// Turns on the parts, then answers until stopped, or until a forced
    /// part is done.
    async fn serve(&mut self, received: &mut mpsc::Receiver<Message>) -> anyhow::Result<()> {
        self.start().await;
        let mut tick = tokio::time::interval(TICK);
        let mut recheck = tokio::time::interval(RECHECK);
        // Not for each second it was not asked.
        recheck.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let stopped = stopped();
        tokio::pin!(stopped);
        let stirred = self.stirred.clone();
        loop {
            if self.stopping || self.restarting {
                return Ok(());
            }
            let forced = self.forced.map(|part| self.part_status(part));
            if let Some(ended) = forced.as_ref().and_then(forced_outcome) {
                return ended;
            }
            // After whatever woke the loop: a part telling of a change, or
            // the daemon turning one on or off.
            self.refresh();
            tokio::select! {
                () = &mut stopped => return Ok(()),
                message = received.recv() => match message {
                    Some(Message::Client { line, connection }) => self.answer(&line, connection).await,
                    Some(Message::Loaded { generation, listen }) => self.loaded(generation, listen).await,
                    Some(Message::ClientDone(id)) => self.client_done(id),
                    Some(Message::Unwaited(id)) => self.unwaited(id),
                    None => return Ok(()),
                },
                _ = tick.tick() => self.tick().await,
                _ = recheck.tick(), if matches!(self.listen, ListenPart::Waiting(_)) => self.recheck(),
                () = stirred.notified() => {}
            }
        }
    }

    /// say, but in a run of listen alone; then listen, when it is forced
    /// or saved on.
    async fn start(&mut self) {
        if self.forced != Some(Part::Dictation) {
            self.say_on().await;
        }
        let listen = match self.forced {
            Some(part) => part == Part::Dictation,
            None => {
                self.parts = Parts::load(&parts::file());
                self.parts.listen
            }
        };
        if listen {
            self.listen_on();
        }
    }

    async fn answer(&mut self, line: &str, mut connection: Box<dyn Connection>) {
        self.check_parts().await;
        let request = Request::parse(line);
        if let Some(Request::Now(after)) = request {
            self.refresh();
            if after == Some(self.now.n) {
                self.wait(connection);
                return;
            }
        }
        let reply = match request {
            Some(request) => self.reply(request, connection.as_ref()).await,
            None => refused(line),
        };
        if let Err(e) = writeln!(connection, "{reply}") {
            tracing::debug!("socket client: {e}");
        }
    }

    /// The reply to `request`, from the client on `connection`.
    async fn reply(&mut self, request: Request, connection: &dyn Connection) -> String {
        match request {
            Request::Status => {
                self.check_grants();
                serde_json::to_string(&self.status())
                    .unwrap_or_else(|e| error(&format!("status: {e}")))
            }
            Request::On => {
                self.listen_on();
                self.choose(true);
                "ok".to_string()
            }
            Request::Off => {
                let stopped = self.listen_off().await;
                self.choose(false);
                if stopped { "stopped" } else { "not running" }.to_string()
            }
            Request::Stop => {
                info!("stopping, as asked");
                self.stopping = true;
                "stopping".to_string()
            }
            Request::Key(verb) => self.key(verb),
            Request::Hear => self.hear(connection),
            Request::Grant(which) => grant(self.granter.as_ref(), which),
            Request::Record => self.record(connection),
            Request::Now(_) => self.now_line(),
            Request::Live(on) => self.live(on),
        }
    }

    /// Live mode on, off or flipped: `on` or `off`, as it now is; or why
    /// not.
    fn live(&self, on: Option<bool>) -> String {
        let listen = match self.listening() {
            Ok(listen) => listen,
            Err(why) => return why,
        };
        match listen.live(on) {
            Ok(on) => if on { "on" } else { "off" }.to_string(),
            Err(e) => error(&format!("{e:#}")),
        }
    }

    /// listen, while it is on; else the reply saying why it is not.
    fn listening(&self) -> Result<&Listen, String> {
        match &self.listen {
            ListenPart::On { listen, .. } => Ok(listen),
            ListenPart::Starting { .. } => Err(error("dictation is starting")),
            ListenPart::Waiting(missing) => Err(error(&format!(
                "dictation is waiting for {missing}; `woofer dictation on` asks for {}",
                pronoun(missing)
            ))),
            ListenPart::Off | ListenPart::Failed { .. } => {
                Err(error("dictation is off; `woofer dictation on` turns it on"))
            }
        }
    }

    /// What woofer is doing, as `now` answers it: one line of JSON.
    fn now_line(&self) -> String {
        serde_json::to_string(&self.now).unwrap_or_else(|e| error(&format!("now: {e}")))
    }

    /// What woofer is doing as its parts say now, numbered as last read:
    /// listen recording, and say's speech and mute, with no part on,
    /// nothing.
    fn doing(&self) -> Now {
        let status = match &self.listen {
            ListenPart::On { listen, .. } => Some(listen.status()),
            _ => None,
        };
        let dictating = status.as_ref().is_some_and(|status| status.recording);
        let live = status.as_ref().is_some_and(|status| status.live);
        let notice = status.and_then(|status| status.notice);
        let speech = self
            .hush
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        Now {
            n: self.now.n,
            dictating,
            speaking: speech.as_ref().is_some_and(|speech| speech.speaking()),
            muted: speech.as_ref().is_some_and(|speech| speech.muted()),
            speaker: speech.and_then(|speech| speech.speaker()),
            live,
            notice,
        }
    }

    /// Reads the parts again: a change is numbered, and each client
    /// waiting for one is answered.
    fn refresh(&mut self) {
        let doing = self.doing();
        if doing == self.now {
            return;
        }
        self.now = Now {
            n: self.now.n + 1,
            ..doing
        };
        let line = self.now_line();
        for waiting in std::mem::take(&mut self.waiting) {
            waiting.answer(&line);
        }
    }

    /// The client on `connection` waits for a change, watched from a
    /// thread of its own for going away.
    fn wait(&mut self, mut connection: Box<dyn Connection>) {
        let watched = match connection.try_clone() {
            Ok(watched) => watched,
            Err(e) => {
                let _ = writeln!(connection, "{}", error(&format!("cannot wait: {e}")));
                return;
            }
        };
        self.waiters += 1;
        let id = self.waiters;
        // Handled after this client is in line: the loop takes one message
        // at a time.
        let messages = self.messages.clone();
        hear::watch(watched, id, move |id| {
            let _ = messages.blocking_send(Message::Unwaited(id));
        });
        self.waiting.push(Waiting {
            id,
            since: Instant::now(),
            client: connection,
        });
    }

    /// The client waiting as `id` went away: it is let go, if it still
    /// waits.
    fn unwaited(&mut self, id: u64) {
        self.waiting.retain(|waiting| waiting.id != id);
    }

    /// The clients that have waited `WAIT` by `at` are answered, with what
    /// woofer is doing unchanged.
    fn expire(&mut self, at: Instant) {
        let (done, waiting) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|waiting: &Waiting| at.duration_since(waiting.since) >= WAIT);
        self.waiting = waiting;
        let line = self.now_line();
        for waiting in done {
            waiting.answer(&line);
        }
    }

    /// What a part tells to wake the loop, which then reads it again.
    fn changed(&self) -> Changed {
        let stirred = self.stirred.clone();
        Changed::new(move || stirred.notify_one())
    }

    /// Saves listen as on or off when that changes the choice, but not in
    /// a developer run, which leaves it alone.
    fn choose(&mut self, listen: bool) {
        if self.forced.is_some() || self.parts.listen == listen {
            return;
        }
        self.parts.listen = listen;
        if let Err(e) = self.parts.save(&parts::file()) {
            warn!("{e:#}");
        }
    }

    /// Turns say on: it binds its port now and loads its models behind
    /// the server. One that cannot start, its port held, is kept as
    /// failed.
    async fn say_on(&mut self) {
        let feeds = self.feeds.clone();
        match Say::on(say::config::Config::load(), self.changed(), feeds).await {
            Ok(say) => {
                *self.hush.lock().unwrap_or_else(PoisonError::into_inner) = Some(say.speech());
                self.say = SayPart::On(say);
            }
            Err(e) => self.say_failed(format!("{e:#}")),
        }
    }

    /// say kept as failed, with why, which is logged once: woofer runs on
    /// without it, and never tries it again.
    fn say_failed(&mut self, why: String) {
        warn!("speech failed: {why}");
        self.say = SayPart::Failed(why);
    }

    /// Turns say off, as woofer ends, or once it has failed.
    async fn say_off(&mut self) {
        self.hush
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let SayPart::On(say) = std::mem::replace(&mut self.say, SayPart::Off) {
            say.off().await;
        }
    }

    /// Turns listen on, unless it is on or starting, as its grants allow:
    /// it waits for one that is missing, saying which; once they are
    /// there, it starts loading, or, one having come since woofer started,
    /// woofer is to start again.
    fn listen_on(&mut self) {
        if matches!(
            self.listen,
            ListenPart::Starting { .. } | ListenPart::On { .. }
        ) {
            return;
        }
        // Not `check` alone: a key tap made by a process started without
        // Accessibility sees no keys, whatever it answers since.
        let seen = Grants {
            accessibility: self.trusted_at_start,
            ..self.granter.check()
        };
        let needs = Needs::of(&self.options);
        match plan_listen(self.grants(), needs, seen, self.restarted) {
            ListenPlan::Wait(missing) => {
                if !matches!(&self.listen, ListenPart::Waiting(was) if *was == missing) {
                    info!("dictation is waiting for {missing}");
                }
                self.listen = ListenPart::Waiting(missing);
            }
            ListenPlan::Restart(unseen) => {
                info!("{unseen} granted; {RESTARTING}");
                self.restarting = true;
                // So the answer that has it start again says so.
                self.generation += 1;
                self.listen = ListenPart::Starting {
                    generation: self.generation,
                    config: self.listen_config.clone(),
                    doing: Arc::new(Mutex::new(RESTARTING)),
                };
            }
            ListenPlan::Unseen(unseen) => {
                if !self.unseen {
                    warn!("this process cannot see {unseen}, though granted; start woofer again");
                    self.unseen = true;
                }
                self.listen = ListenPart::Waiting(unseen);
            }
            ListenPlan::Start => self.load_listen(),
        }
    }

    /// listen waiting for a grant, planned again: it starts, or woofer
    /// starts again, once the grants are there.
    fn check_grants(&mut self) {
        if matches!(self.listen, ListenPart::Waiting(_)) {
            self.listen_on();
        }
    }

    /// Every second: listen's grants while it waits for one, in a fresh
    /// process, since this one's own answer stays as it was when woofer
    /// started. A fresh check that fails is logged once, and listen waits
    /// on.
    fn recheck(&mut self) {
        let waiting = matches!(self.listen, ListenPart::Waiting(_));
        if waiting && !self.grants().enough_for(Needs::of(&self.options)) {
            match self.granter.fresh() {
                Ok(grants) => self.fresh = Some(grants),
                Err(e) if !self.recheck_failed => {
                    warn!("cannot check the grants in a fresh process: {e:#}");
                    self.recheck_failed = true;
                }
                Err(_) => {}
            }
        }
        self.check_grants();
    }

    /// The grants as this process finds them, and, for one it does not
    /// find, as a fresh process last did.
    fn grants(&self) -> Grants {
        let mut grants = self.granter.check();
        if let Some(fresh) = self.fresh {
            grants.accessibility |= fresh.accessibility;
            if grants.microphone != Microphone::Granted {
                grants.microphone = fresh.microphone;
            }
        }
        grants
    }

    /// Starts loading listen on a blocking thread: its model first if
    /// missing, then the recogniser. What came of it comes back as a
    /// message.
    fn load_listen(&mut self) {
        self.generation += 1;
        let generation = self.generation;
        let config = self.listen_config.clone();
        let models = common::paths::cache_dir();
        let present = listen::models::present(&models, &config);
        let doing = Arc::new(Mutex::new(if present { LOADING } else { FETCHING }));
        let (loading, said) = (config.clone(), doing.clone());
        let (options, hush) = (self.options.clone(), hush_for(self.hush.clone()));
        let speaking = speaking_in(self.hush.clone());
        let (messages, changed) = (self.messages.clone(), self.changed());
        let feeds = self.feeds.clone();
        tokio::task::spawn_blocking(move || {
            let loaded = panic::catch_unwind(AssertUnwindSafe(|| {
                load(
                    loading,
                    &options,
                    &models,
                    (hush, speaking),
                    changed,
                    feeds,
                    &said,
                )
            }))
            .unwrap_or_else(|_| Err(anyhow::anyhow!("dictation panicked while starting")));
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
                warn!("dictation failed: {why}");
                if let ListenPart::Starting { config, .. } =
                    std::mem::replace(&mut self.listen, ListenPart::Off)
                {
                    self.listen = ListenPart::Failed { why, config };
                }
            }
            Err(e) => tracing::debug!("a dictation no longer wanted did not load: {e:#}"),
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
            ListenPart::Starting { .. } | ListenPart::Waiting(_) | ListenPart::Failed { .. } => {
                true
            }
            ListenPart::Off => false,
        }
    }

    /// A dictation for the client on `connection`, whose words go back on
    /// it as they come: `ok`, its client watched for a `stop`; or why not.
    fn hear(&self, connection: &dyn Connection) -> String {
        let listen = match self.listening() {
            Ok(listen) => listen,
            Err(why) => return why,
        };
        let (output, watched) = match connection.try_clone().and_then(|output| {
            let watched = connection.try_clone()?;
            Ok((output, watched))
        }) {
            Ok(both) => both,
            Err(e) => return error(&format!("cannot hear: {e}")),
        };
        match listen.hear(Box::new(SocketOutput(output))) {
            Ok(id) => {
                // Handled after this reply is written: the loop takes one
                // message at a time.
                let messages = self.messages.clone();
                hear::watch(watched, id, move |id| {
                    let _ = messages.blocking_send(Message::ClientDone(id));
                });
                "ok".to_string()
            }
            Err(e) => error(&format!("{e:#}")),
        }
    }

    /// A recording for the client on `connection`, for `woofer clone`: once
    /// the microphone is open, say cut off and agents kept quiet until it
    /// ends, and the speakers turned down, as for a dictation, its samples
    /// go back on it from a thread of its own, then it closes. `ok`, or
    /// why not: the thread waits a `TAKE` before it first writes, by when
    /// the reply is written.
    fn record(&mut self, connection: &dyn Connection) -> String {
        if self
            .recording
            .as_ref()
            .is_some_and(|r| !r.thread.is_finished())
        {
            return error("woofer is recording already");
        }
        let dictating =
            matches!(&self.listen, ListenPart::On { listen, .. } if listen.status().recording);
        // As this process has them: it records, and a grant that only a
        // fresh one sees does not let it.
        let grants = self.granter.check();
        if let Some(why) = refuse_record(dictating, grants, Needs::of(&self.options)) {
            return why;
        }
        let mut client = match connection.try_clone() {
            Ok(client) => client,
            Err(e) => return error(&format!("cannot record: {e}")),
        };
        let recording = match self.capturer.start_at(RECORD_RATE) {
            Ok(recording) => recording,
            Err(e) => return error(&format!("cannot record: {e:#}")),
        };
        let speech = self
            .hush
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let quiet = speech.map(|speech| speech.hold(QUIET));
        let volume = self.listen_config.background.volume;
        let lowered = (volume < 100).then(|| self.capturer.lower(volume as f32 / 100.0));
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let thread = std::thread::Builder::new()
            .name("woofer-record".into())
            .spawn(move || {
                info!("recording for a clone");
                let started = Instant::now();
                let sent = send_recording(recording, &mut client, &stopping);
                drop((lowered, quiet));
                let took = started.elapsed().as_secs_f32();
                match sent {
                    Ok(()) => info!("recorded for {took:.1} s"),
                    Err(e) => warn!("recorded for {took:.1} s, then: {e:#}"),
                }
            });
        match thread {
            Ok(thread) => {
                self.recording = Some(Recorder { stop, thread });
                "ok".to_string()
            }
            Err(e) => error(&format!("cannot record: {e}")),
        }
    }

    /// Ends a recording still running, as woofer ends, so the speakers come
    /// back up.
    async fn record_off(&mut self) {
        if let Some(recorder) = self.recording.take() {
            recorder.stop.store(true, Ordering::SeqCst);
            let _ = tokio::task::spawn_blocking(move || recorder.thread.join()).await;
        }
    }

    /// The client of dictation `id` is done: it stops as a tap would, if
    /// it still runs.
    fn client_done(&self, id: u64) {
        if let ListenPart::On { listen, .. } = &self.listen {
            listen.client_done(id);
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
            ListenPart::Starting { .. } => error("dictation is starting"),
            ListenPart::Waiting(missing) => error(&format!("dictation is waiting for {missing}")),
            ListenPart::Off | ListenPart::Failed { .. } => {
                error("dictation is off; `woofer dictation on` turns it on")
            }
        }
    }

    /// Every 2 s: a part that ended on its own, listen's settings, and
    /// the clients that have waited long enough.
    async fn tick(&mut self) {
        self.check_parts().await;
        self.read_config();
        self.expire(Instant::now());
        if self.reload_wanted() {
            info!("dictation's settings changed; starting dictation again");
            self.listen_off().await;
            self.listen_on();
        }
    }

    /// Whether listen, on or failed, is to start again with the settings
    /// last read, which differ from its own: once no dictation is in
    /// progress.
    fn reload_wanted(&self) -> bool {
        let (on, changed, recording) = match &self.listen {
            ListenPart::On { listen, config } => (
                true,
                *config != self.listen_config,
                listen.status().recording,
            ),
            ListenPart::Failed { config, .. } => (true, *config != self.listen_config, false),
            _ => (false, false, false),
        };
        reload_due(changed, on, recording)
    }

    /// A part that ended on its own since it was last looked at: one that
    /// failed is kept as failed, with why, and a say a `/shutdown` stopped
    /// stops woofer, as `stop` does.
    async fn check_parts(&mut self) {
        let say = match &self.say {
            SayPart::On(say) => Some(say.state()),
            SayPart::Off | SayPart::Failed(_) => None,
        };
        match say {
            Some(State::Failed(why)) => {
                self.say_off().await;
                self.say_failed(why);
            }
            Some(State::Stopped) => {
                info!("speech stopped; stopping woofer");
                self.stopping = true;
            }
            Some(State::Starting(_) | State::On) | None => {}
        }
        let ended = match &self.listen {
            ListenPart::On { listen, config } => listen.ended().map(|why| (why, config.clone())),
            _ => None,
        };
        if let Some((why, config)) = ended {
            warn!("dictation failed: {why}");
            self.listen_off().await;
            self.listen = ListenPart::Failed { why, config };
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

    fn part_status(&self, part: Part) -> PartStatus {
        match part {
            Part::Speech => self.say_status(),
            Part::Dictation => self.listen_status(),
        }
    }

    fn status(&self) -> DaemonStatus {
        DaemonStatus {
            version: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
            say: self.say_status(),
            listen: self.listen_status(),
            grants: cfg!(target_os = "macos").then(|| self.grants()),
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
            ListenPart::Waiting(missing) => {
                part(PartState::Waiting, Some(format!("waiting for {missing}")))
            }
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
                    live: Some(status.live),
                    dictations: Some(status.dictations),
                    last_error: status.last_error,
                    secure_input: status.secure_input.map(|held| held.words()),
                    ..PartStatus::default()
                }
            }
            ListenPart::Failed { why, .. } => part(PartState::Failed, Some(why.clone())),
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

/// listen, its model fetched first if it is missing, as `doing` says,
/// telling `changed` as each dictation starts and stops, and `feeds` what
/// the microphone hears and each dictation's words. Blocks for seconds,
/// minutes for a fetch.
fn load(
    config: listen::config::Config,
    options: &listen::part::Options,
    models: &Path,
    (hush, speaking): (
        impl Fn() -> Box<dyn listen::session::Hush> + Send + 'static,
        impl Fn() -> bool + Send + 'static,
    ),
    changed: Changed,
    feeds: Feeds,
    doing: &Mutex<&'static str>,
) -> anyhow::Result<Listen> {
    fetched(models, &config)?;
    *doing.lock().unwrap_or_else(PoisonError::into_inner) = LOADING;
    let files = listen::session::Files {
        vocabulary: common::paths::vocabulary_file(),
        config: common::paths::config_file(),
        history: common::paths::history_file(),
    };
    Listen::on(
        config, options, models, files, hush, speaking, changed, feeds,
    )
}

/// What `config` hears with, fetched if it is missing, by one load at a
/// time: a second waits for the first, then finds it there.
fn fetched(models: &Path, config: &listen::config::Config) -> anyhow::Result<()> {
    let _fetching = FETCH.lock().unwrap_or_else(PoisonError::into_inner);
    listen::models::ensure(models, config)
}

/// Starts woofer again, `how` `restart_for` says, say and listen being
/// off: a grant is sure to be seen only by a process started after it. An
/// exit, not clean, has launchd start a new process; else this program
/// runs again in this process, as it was started, and if that fails,
/// exits. Nothing logged is lost to either: off Windows the log has no
/// queue to flush.
#[cfg(unix)]
fn restart(how: Restart) -> ! {
    use std::os::unix::process::CommandExt;
    if how == Restart::Exec {
        let err = match again() {
            Ok(mut again) => again.exec(),
            Err(err) => err,
        };
        tracing::error!("cannot start again: {err}");
    }
    std::process::exit(1);
}

/// This program as it was started, marked `RESTARTED`.
#[cfg(unix)]
fn again() -> std::io::Result<std::process::Command> {
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command
        .args(std::env::args_os().skip(1))
        .env(RESTARTED, "1");
    Ok(command)
}

/// Waits, off the async threads, for listen to stop.
async fn off(listen: Listen) {
    if let Err(e) = tokio::task::spawn_blocking(move || listen.off()).await {
        warn!("dictation did not stop: {e}");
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
/// daemon with no console: `woofer stop` stops it.
async fn ctrl_c() {
    if let Err(e) = tokio::signal::ctrl_c().await {
        warn!("Ctrl+C will not stop woofer: {e}");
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
            warn!("SIGTERM will not stop woofer: {e}");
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
    use listen::grants::Fake;
    use say::config::Settings;
    use say::engine::{NullOutput, Output, ToneTts};
    use say::language::Language;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Instant;

    /// A daemon as `new` makes one, listen as given, but for the config,
    /// which is never read here.
    fn daemon(part: ListenPart, grants: Grants, trusted_at_start: bool) -> Daemon {
        Daemon {
            forced: None,
            parts: Parts::default(),
            say: SayPart::Off,
            listen: part,
            hush: Hush::default(),
            options: Arc::new(listen::part::Options::default()),
            granter: Box::new(Fake::new(grants)),
            trusted_at_start,
            fresh: None,
            recheck_failed: false,
            restarted: false,
            unseen: false,
            config_text: None,
            listen_config: listen::config::Config::default(),
            generation: 0,
            messages: mpsc::channel(1).0,
            stopping: false,
            restarting: false,
            capturer: Arc::new(Tone::default()),
            recording: None,
            now: Now::default(),
            waiting: Vec::new(),
            waiters: 0,
            stirred: Arc::new(Notify::new()),
            feeds: Feeds::default(),
        }
    }

    /// Records a 1 kHz tone at any rate, `take` of it at each take, and
    /// keeps the rates asked and how far the speakers are turned down.
    #[derive(Clone)]
    struct Tone {
        take: Duration,
        rates: Arc<Mutex<Vec<u32>>>,
        lowered: Arc<Mutex<Option<f32>>>,
    }

    impl Default for Tone {
        /// 5 s a take, so a test records 10 s in two.
        fn default() -> Tone {
            Tone::taking(Duration::from_secs(5))
        }
    }

    impl Tone {
        fn taking(take: Duration) -> Tone {
            Tone {
                take,
                rates: Arc::default(),
                lowered: Arc::default(),
            }
        }

        fn rates(&self) -> Vec<u32> {
            self.rates.lock().unwrap().clone()
        }

        fn lowered(&self) -> Option<f32> {
            *self.lowered.lock().unwrap()
        }
    }

    impl Capturer for Tone {
        fn start(&self) -> anyhow::Result<Box<dyn Recorded>> {
            self.start_at(listen::engine::SAMPLE_RATE)
        }

        fn start_at(&self, rate: u32) -> anyhow::Result<Box<dyn Recorded>> {
            self.rates.lock().unwrap().push(rate);
            Ok(Box::new(Tones {
                rate,
                take: (self.take.as_secs_f64() * f64::from(rate)) as usize,
                at: 0,
            }))
        }

        fn lower(&self, to: f32) -> listen::audio::Lowered {
            *self.lowered.lock().unwrap() = Some(to);
            let level = self.lowered.clone();
            listen::audio::Lowered::new(move |then| {
                *level.lock().unwrap() = None;
                if let Some(then) = then {
                    then();
                }
            })
        }
    }

    struct Tones {
        rate: u32,
        take: usize,
        at: usize,
    }

    impl Tones {
        /// The tone's sample `i`.
        fn sample(rate: u32, i: usize) -> f32 {
            let turn = 1000.0 * i as f32 / rate as f32;
            0.5 * (std::f32::consts::TAU * turn).sin()
        }
    }

    impl Recorded for Tones {
        fn take_new(&mut self) -> anyhow::Result<Vec<f32>> {
            let from = self.at;
            self.at += self.take;
            Ok((from..self.at)
                .map(|i| Tones::sample(self.rate, i))
                .collect())
        }

        fn stop(mut self: Box<Self>) -> anyhow::Result<Vec<f32>> {
            self.take_new()
        }

        fn cancel(self: Box<Self>) {}
    }

    /// A client that sends nothing and keeps what it is sent; every handle
    /// to it gone, it is closed.
    #[derive(Clone, Default)]
    struct Kept(Arc<Mutex<Vec<u8>>>);

    impl Kept {
        fn bytes(&self) -> Vec<u8> {
            self.0.lock().unwrap().clone()
        }

        /// Whether the daemon has let go of every handle to it.
        fn closed(&self) -> bool {
            Arc::strong_count(&self.0) == 1
        }
    }

    impl std::io::Read for Kept {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Ok(0)
        }
    }

    impl Write for Kept {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Connection for Kept {
        fn try_clone(&self) -> std::io::Result<Box<dyn Connection>> {
            Ok(Box::new(self.clone()))
        }

        fn close_read(&self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// say, speaking into `Endless`, in the daemon's hush: the output, for
    /// its interruptions.
    fn speaking(d: &mut Daemon) -> Arc<Endless> {
        let output = Arc::new(Endless::default());
        let speech = Speech::new(
            Arc::new(ToneTts),
            output.clone(),
            600,
            say::voices::default_voice(),
        );
        *d.hush.lock().unwrap() = Some(Arc::new(speech));
        output
    }

    /// The samples of a recording's stream, after its `ok`.
    fn samples(bytes: &[u8]) -> Vec<f32> {
        assert_eq!(&bytes[..3], b"ok\n");
        let (whole, rest) = bytes[3..].as_chunks::<4>();
        assert!(rest.is_empty(), "a sample cut short");
        whole.iter().map(|b| f32::from_le_bytes(*b)).collect()
    }

    #[test]
    fn record_streams_10_s_of_samples_and_closes() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let tone = Tone::default();
        let mut d = daemon(ListenPart::Off, Grants::BOTH, true);
        d.capturer = Arc::new(tone.clone());
        let said = speaking(&mut d);
        let speech = d.hush.lock().unwrap().clone().unwrap();
        let client = Kept::default();
        runtime.block_on(d.answer("record", Box::new(client.clone())));
        assert_eq!(tone.lowered(), Some(0.5), "as a dictation turns them");
        assert!(speech.muted(), "agents kept quiet while it records");
        d.recording.take().unwrap().thread.join().unwrap();
        assert!(!speech.muted(), "and speaking again after");
        let bytes = client.bytes();
        assert_eq!(bytes.len(), 3 + 240_000 * 4);
        let samples = samples(&bytes);
        for i in [0, 1, 7, 239_999] {
            assert_eq!(samples[i], Tones::sample(24_000, i), "sample {i}");
        }
        assert!(client.closed());
        assert_eq!(tone.rates(), [24_000]);
        assert_eq!(tone.lowered(), None, "the speakers back up");
        assert_eq!(said.generation(), 1, "say cut off once");
    }

    /// A microphone that will not open.
    struct Unopened;

    impl Capturer for Unopened {
        fn start(&self) -> anyhow::Result<Box<dyn Recorded>> {
            anyhow::bail!("no input device")
        }

        fn start_at(&self, _rate: u32) -> anyhow::Result<Box<dyn Recorded>> {
            self.start()
        }

        fn lower(&self, _to: f32) -> listen::audio::Lowered {
            unreachable!("nothing to turn down for")
        }
    }

    #[test]
    fn a_microphone_that_will_not_open_leaves_say_speaking() {
        let mut d = daemon(ListenPart::Off, Grants::BOTH, true);
        d.capturer = Arc::new(Unopened);
        let said = speaking(&mut d);
        let speech = d.hush.lock().unwrap().clone().unwrap();
        assert_eq!(d.record(&Nowhere), "error: cannot record: no input device");
        assert_eq!(said.generation(), 0, "say not cut off");
        assert!(!speech.muted());
    }

    /// Hears no words, for a dictation that need only run.
    struct Deaf;

    impl listen::engine::Recognizer for Deaf {
        fn name(&self) -> &'static str {
            "deaf"
        }

        fn reset(&mut self) {}

        fn push(&mut self, _samples: &[f32]) -> anyhow::Result<String> {
            Ok(String::new())
        }

        fn finish(&mut self) -> anyhow::Result<String> {
            Ok(String::new())
        }
    }

    #[test]
    fn record_is_refused_while_a_dictation_runs() {
        let busy = "error: a dictation is already running";
        assert_eq!(
            refuse_record(true, Grants::BOTH, Needs::of(&Default::default())).as_deref(),
            Some(busy)
        );
        let dir = tempfile::tempdir().unwrap();
        let config = listen::config::Config {
            sounds: false,
            history: false,
            ..listen::config::Config::default()
        };
        let files = listen::session::Files {
            vocabulary: dir.path().join("vocabulary.txt"),
            config: dir.path().join("config.toml"),
            history: dir.path().join("history.txt"),
        };
        let listen = Listen::on_with(
            config.clone(),
            Box::new(Deaf),
            Box::new(Tone::default()),
            Box::new(SocketOutput(Box::new(Nowhere))),
            files,
            false,
            || Box::new(()),
            common::Changed::default(),
            common::words::Words::default(),
            None,
        )
        .unwrap();
        listen
            .hear(Box::new(SocketOutput(Box::new(Nowhere))))
            .unwrap();
        assert!(listen.status().recording);
        let tone = Tone::default();
        let mut d = daemon(ListenPart::On { listen, config }, Grants::BOTH, true);
        d.capturer = Arc::new(tone.clone());
        let said = speaking(&mut d);
        assert_eq!(d.record(&Nowhere), busy);
        assert!(tone.rates().is_empty(), "nothing recorded");
        assert_eq!(said.generation(), 0, "say left alone");
        if let ListenPart::On { listen, .. } = std::mem::replace(&mut d.listen, ListenPart::Off) {
            listen.off();
        }
    }

    /// On a Mac woofer records only with the Microphone granted; elsewhere
    /// there is nothing to grant, as there is nothing for a file heard
    /// instead.
    #[test]
    fn record_without_the_microphone_grant_points_at_woofer_listen_on() {
        let refused = "error: woofer has no Microphone grant; `woofer dictation on` asks for it";
        let unheard = Grants {
            accessibility: true,
            microphone: Microphone::NotAsked,
        };
        let needs = |microphone| Needs {
            accessibility: true,
            microphone,
        };
        assert_eq!(
            refuse_record(false, unheard, needs(true)).as_deref(),
            Some(refused)
        );
        assert_eq!(refuse_record(false, unheard, needs(false)), None);
        assert_eq!(refuse_record(false, Grants::BOTH, needs(true)), None);
        if cfg!(target_os = "macos") {
            let tone = Tone::default();
            let mut d = daemon(ListenPart::Off, unheard, true);
            d.capturer = Arc::new(tone.clone());
            assert_eq!(d.record(&Nowhere), refused);
            assert!(tone.rates().is_empty(), "nothing recorded");
        }
    }

    /// One recording at a time: a second would turn the speakers down
    /// from where the first left them.
    #[test]
    fn a_second_recording_is_refused_while_one_runs() {
        let mut d = daemon(ListenPart::Off, Grants::BOTH, true);
        assert_eq!(d.record(&Nowhere), "ok");
        assert_eq!(d.record(&Nowhere), "error: woofer is recording already");
        d.recording.take().unwrap().thread.join().unwrap();
        assert_eq!(d.record(&Nowhere), "ok", "once the first is done");
        d.recording.take().unwrap().thread.join().unwrap();
    }

    /// woofer ending mid-recording ends it, the speakers back up, rather
    /// than leave them down with the thread.
    #[test]
    fn woofer_ending_ends_a_recording_and_turns_the_speakers_back_up() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let tone = Tone::taking(TAKE);
        let mut d = daemon(ListenPart::Off, Grants::BOTH, true);
        d.capturer = Arc::new(tone.clone());
        speaking(&mut d);
        let speech = d.hush.lock().unwrap().clone().unwrap();
        let client = Kept::default();
        runtime.block_on(d.answer("record", Box::new(client.clone())));
        std::thread::sleep(TAKE * 2);
        assert!(speech.muted());
        let ending = Instant::now();
        runtime.block_on(d.record_off());
        assert!(
            ending.elapsed() < Duration::from_secs(1),
            "{:?}",
            ending.elapsed()
        );
        assert!(d.recording.is_none());
        assert_eq!(tone.lowered(), None, "the speakers back up");
        assert!(!speech.muted(), "say speaking again");
        assert!(client.closed());
        let samples = samples(&client.bytes());
        assert!(samples.len() < 480_000 / 4, "{} samples", samples.len());
    }

    /// A fake the test keeps hold of, to change under the daemon.
    #[cfg(target_os = "macos")]
    struct Shared(Arc<Fake>);

    #[cfg(target_os = "macos")]
    impl Granter for Shared {
        fn check(&self) -> Grants {
            self.0.check()
        }

        fn fresh(&self) -> anyhow::Result<Grants> {
            self.0.fresh()
        }

        fn ask_microphone(&self) {
            self.0.ask_microphone();
        }

        fn ask_accessibility(&self) {
            self.0.ask_accessibility();
        }
    }

    /// A daemon with listen off, Accessibility as given at its start, and
    /// the fake it checks `grants` with, for the test to change.
    #[cfg(target_os = "macos")]
    fn granted(grants: Grants, trusted_at_start: bool) -> (Daemon, Arc<Fake>) {
        let fake = Arc::new(Fake::new(grants));
        let mut d = daemon(ListenPart::Off, grants, trusted_at_start);
        d.granter = Box::new(Shared(fake.clone()));
        (d, fake)
    }

    /// A line another thread logs first, as a test beside this one may,
    /// is still captured.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_line_first_logged_by_another_thread_is_captured() {
        let log = logged(|| {
            let hit = || tracing::info!("hit");
            std::thread::spawn(hit).join().unwrap();
            hit();
        });
        assert_eq!(log, ["hit"]);
    }

    /// What `f` logged, a message a line.
    #[cfg(target_os = "macos")]
    fn logged(f: impl FnOnce()) -> Vec<String> {
        #[derive(Clone, Default)]
        struct Captured(Arc<Mutex<Vec<u8>>>);

        impl Write for Captured {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        crate::logging::keep_every_line();
        let captured = Captured::default();
        let writer = captured.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_ansi(false)
            .without_time()
            .with_level(false)
            .with_target(false)
            .finish();
        tracing::subscriber::with_default(subscriber, f);
        let text = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        text.lines().map(str::to_string).collect()
    }

    /// A client that sends and takes nothing.
    struct Nowhere;

    impl std::io::Read for Nowhere {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Ok(0)
        }
    }

    impl Write for Nowhere {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Connection for Nowhere {
        fn try_clone(&self) -> std::io::Result<Box<dyn Connection>> {
            Ok(Box::new(Nowhere))
        }

        fn close_read(&self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn hear_is_refused_until_listen_is_on() {
        let refused = |part| daemon(part, Grants::BOTH, true).hear(&Nowhere);
        let off = "error: dictation is off; `woofer dictation on` turns it on";
        assert_eq!(refused(ListenPart::Off), off);
        let failed = ListenPart::Failed {
            why: "dictation panicked".into(),
            config: listen::config::Config::default(),
        };
        assert_eq!(refused(failed), off);
        assert_eq!(
            refused(ListenPart::Waiting("Accessibility".into())),
            "error: dictation is waiting for Accessibility; `woofer dictation on` asks for it"
        );
        assert_eq!(
            refused(ListenPart::Waiting(
                "the Microphone and Accessibility".into()
            )),
            "error: dictation is waiting for the Microphone and Accessibility; `woofer dictation on` asks for them"
        );
        let starting = ListenPart::Starting {
            generation: 1,
            config: listen::config::Config::default(),
            doing: Arc::new(Mutex::new(LOADING)),
        };
        assert_eq!(refused(starting), "error: dictation is starting");
    }

    /// Live mode, as `woofer live` and the menu bar's switch ask: refused
    /// while dictation is off, else on and off, as it now is.
    #[test]
    fn live_mode_is_turned_on_and_off_while_listen_is_on() {
        let off = daemon(ListenPart::Off, Grants::BOTH, true);
        assert_eq!(
            off.live(Some(true)),
            "error: dictation is off; `woofer dictation on` turns it on"
        );
        let dir = tempfile::tempdir().unwrap();
        let config = listen::config::Config {
            sounds: false,
            history: false,
            ..listen::config::Config::default()
        };
        let files = listen::session::Files {
            vocabulary: dir.path().join("vocabulary.txt"),
            config: dir.path().join("config.toml"),
            history: dir.path().join("history.txt"),
        };
        let listen = Listen::on_with(
            config.clone(),
            Box::new(Deaf),
            Box::new(Tone::default()),
            Box::new(SocketOutput(Box::new(Nowhere))),
            files,
            false,
            || Box::new(()),
            common::Changed::default(),
            common::words::Words::default(),
            None,
        )
        .unwrap();
        let mut d = daemon(ListenPart::On { listen, config }, Grants::BOTH, true);
        assert_eq!(d.live(Some(true)), "on");
        assert!(d.doing().live);
        assert_eq!(d.live(None), "off");
        assert_eq!(d.live(Some(false)), "off");
        assert!(!d.doing().live);
        if let ListenPart::On { listen, .. } = std::mem::replace(&mut d.listen, ListenPart::Off) {
            listen.off();
        }
    }

    /// The answer that has woofer start again says so, not that listen
    /// still waits for the grant it now has.
    #[cfg(target_os = "macos")]
    #[test]
    fn accessibility_granted_since_woofer_started_has_listen_start_again() {
        let mut d = daemon(
            ListenPart::Waiting("Accessibility".into()),
            Grants::BOTH,
            false,
        );
        d.check_grants();
        assert!(d.restarting);
        assert_eq!(
            d.listen_status(),
            part(
                PartState::Starting,
                Some("starting again to use the grant".into())
            )
        );
    }

    /// macOS answers woofer as it did when woofer started, so Accessibility
    /// granted since shows only in a fresh process, asked while listen
    /// waits for it: once there, woofer starts again, once, and says it
    /// has the grant.
    #[cfg(target_os = "macos")]
    #[test]
    fn accessibility_granted_while_woofer_runs_is_seen_and_has_it_start_again_once() {
        let (mut d, fake) = granted(
            Grants {
                accessibility: false,
                microphone: Microphone::Granted,
            },
            false,
        );
        let log = logged(|| {
            d.listen_on();
            d.recheck();
            assert!(!d.restarting, "not granted yet");
            fake.set_fresh(Some(Grants::BOTH));
            d.recheck();
            assert!(d.restarting, "granted at the second check");
            d.recheck();
            d.check_grants();
        });
        assert_eq!(
            log,
            [
                "dictation is waiting for Accessibility",
                "Accessibility granted; starting again to use the grant",
            ]
        );
        assert_eq!(fake.fresh_checks(), 2, "none once woofer is to start again");
        assert!(!fake.check().accessibility, "this process's own answer");
        assert_eq!(d.status().grants.map(|g| g.accessibility), Some(true));
        assert_eq!(
            d.listen_status(),
            part(PartState::Starting, Some(RESTARTING.into()))
        );
    }

    /// A fresh process that cannot answer leaves listen waiting, and is
    /// logged once however often it is asked; one that answers later
    /// still counts.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_fresh_check_that_fails_is_logged_once_and_listen_waits_on() {
        let (mut d, fake) = granted(
            Grants {
                accessibility: false,
                microphone: Microphone::Granted,
            },
            false,
        );
        fake.set_fresh(None);
        let log = logged(|| {
            d.listen_on();
            for _ in 0..3 {
                d.recheck();
            }
        });
        assert_eq!(
            log,
            [
                "dictation is waiting for Accessibility",
                "cannot check the grants in a fresh process: no fresh process",
            ]
        );
        assert_eq!(fake.fresh_checks(), 3, "asked again each time");
        assert!(!d.restarting);
        assert_eq!(
            d.listen_status(),
            part(PartState::Waiting, Some("waiting for Accessibility".into()))
        );
        fake.set_fresh(Some(Grants::BOTH));
        d.recheck();
        assert!(d.restarting);
    }

    /// The Microphone granted while woofer runs, as from the menu bar, is
    /// seen in a fresh process too, and has woofer start again, once.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_microphone_granted_while_woofer_runs_is_seen_and_has_it_start_again_once() {
        let (mut d, fake) = granted(
            Grants {
                accessibility: true,
                microphone: Microphone::NotAsked,
            },
            true,
        );
        let log = logged(|| {
            d.listen_on();
            d.recheck();
            assert!(!d.restarting, "not granted yet");
            fake.set_fresh(Some(Grants::BOTH));
            d.recheck();
            assert!(d.restarting, "granted at the second check");
            d.recheck();
        });
        assert_eq!(
            log,
            [
                "dictation is waiting for the Microphone",
                "the Microphone granted; starting again to use the grant",
            ]
        );
        assert_eq!(fake.fresh_checks(), 2, "none once woofer is to start again");
        assert_eq!(d.status().grants, Some(Grants::BOTH));
        assert_eq!(
            d.listen_status(),
            part(PartState::Starting, Some(RESTARTING.into()))
        );
    }

    /// Whichever grant a fresh process finds first shows as granted while
    /// listen waits on for the other, which then has woofer start again.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_grant_seen_anew_shows_while_the_other_is_awaited() {
        let neither = Grants {
            accessibility: false,
            microphone: Microphone::NotAsked,
        };
        for (first, awaited) in [
            (
                Grants {
                    accessibility: true,
                    ..neither
                },
                "the Microphone",
            ),
            (
                Grants {
                    microphone: Microphone::Granted,
                    ..neither
                },
                "Accessibility",
            ),
        ] {
            let (mut d, fake) = granted(neither, false);
            let log = logged(|| {
                d.listen_on();
                fake.set_fresh(Some(first));
                d.recheck();
                d.recheck();
                d.check_grants();
                assert!(!d.restarting, "{awaited} is still missing");
                assert_eq!(d.status().grants, Some(first));
                fake.set_fresh(Some(Grants::BOTH));
                d.recheck();
            });
            assert_eq!(
                log,
                [
                    "dictation is waiting for the Microphone and Accessibility".to_string(),
                    format!("dictation is waiting for {awaited}"),
                    "the Microphone and Accessibility granted; starting again to use the grant"
                        .to_string(),
                ]
            );
            assert_eq!(fake.fresh_checks(), 3);
            assert!(d.restarting);
        }
    }

    /// Refused in the dialog the menu bar showed, the Microphone shows as
    /// denied, not as yet to be asked for.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_microphone_denied_since_woofer_started_shows_as_denied() {
        let (mut d, fake) = granted(
            Grants {
                accessibility: true,
                microphone: Microphone::NotAsked,
            },
            true,
        );
        let denied = Grants {
            accessibility: true,
            microphone: Microphone::Denied,
        };
        fake.set_fresh(Some(denied));
        d.listen_on();
        d.recheck();
        assert_eq!(d.status().grants, Some(denied));
        assert!(!d.restarting);
    }

    /// A recording is made by this process, which a grant it cannot see
    /// yet does not help.
    #[cfg(target_os = "macos")]
    #[test]
    fn record_is_refused_while_only_a_fresh_process_sees_the_microphone() {
        let neither = Grants {
            accessibility: false,
            microphone: Microphone::NotAsked,
        };
        let (mut d, fake) = granted(neither, false);
        fake.set_fresh(Some(Grants {
            microphone: Microphone::Granted,
            ..neither
        }));
        d.listen_on();
        d.recheck();
        assert_eq!(d.record(&Nowhere), error(protocol::NO_MICROPHONE));
    }

    /// woofer started again for a grant in place, which macOS still answers
    /// as missing while a fresh process finds it granted, waits rather than
    /// start again a second time, and says so once: woofer starts again
    /// once, never in a loop.
    #[cfg(target_os = "macos")]
    #[test]
    fn woofer_started_again_that_still_cannot_see_a_grant_waits_and_says_so_once() {
        for (own, missing) in [
            (
                Grants {
                    accessibility: false,
                    microphone: Microphone::Granted,
                },
                "Accessibility",
            ),
            (
                Grants {
                    accessibility: true,
                    microphone: Microphone::NotAsked,
                },
                "the Microphone",
            ),
        ] {
            let (mut first, fake) = granted(own, own.accessibility);
            fake.set_fresh(Some(Grants::BOTH));
            first.listen_on();
            first.recheck();
            assert!(first.restarting, "the first starts again");

            let (mut again, fake) = granted(own, own.accessibility);
            again.restarted = true;
            fake.set_fresh(Some(Grants::BOTH));
            let log = logged(|| {
                again.listen_on();
                for _ in 0..3 {
                    again.recheck();
                }
            });
            assert_eq!(
                log,
                [
                    format!("dictation is waiting for {missing}"),
                    format!(
                        "this process cannot see {missing}, though granted; start woofer again"
                    ),
                ]
            );
            assert!(!again.restarting, "never a second time");
            assert_eq!(fake.fresh_checks(), 1);
            assert_eq!(
                again.listen_status(),
                part(PartState::Waiting, Some(format!("waiting for {missing}")))
            );
        }
    }

    /// launchd's job, or the one Windows' supervisor runs, both told
    /// `--log-files`, exits for a new process, which tonight's grant
    /// showed in; a run in a terminal, which nothing would start again,
    /// runs itself again in place.
    #[test]
    fn a_managed_woofer_exits_to_start_again_and_one_in_a_terminal_runs_itself_again() {
        assert_eq!(restart_for(true), Restart::Exit);
        assert_eq!(restart_for(false), Restart::Exec);
    }

    /// The run in place carries the mark that keeps it from a second.
    #[cfg(unix)]
    #[test]
    fn woofer_run_again_in_place_is_marked_as_restarted() {
        let again = again().unwrap();
        assert_eq!(again.get_program(), std::env::current_exe().unwrap());
        let marked = again
            .get_envs()
            .any(|(key, value)| key == RESTARTED && value.is_some());
        assert!(marked, "{:?}", again.get_envs().collect::<Vec<_>>());
    }

    /// A listen that failed, as when the other language's model could
    /// not be fetched, starts again once its settings change, as one that
    /// is on does: switching back to a model that is there brings it back.
    #[test]
    fn a_failed_listen_starts_again_once_its_settings_change() {
        let english = listen::config::Config::default();
        let failed = ListenPart::Failed {
            why: "could not fetch the model".into(),
            config: english.clone(),
        };
        let mut daemon = daemon(failed, Grants::BOTH, true);
        assert!(!daemon.reload_wanted(), "nothing changed");
        daemon.listen_config.language = listen::config::Language::Any;
        assert!(daemon.reload_wanted());
        let mut off = self::daemon(ListenPart::Off, Grants::BOTH, true);
        off.listen_config.language = listen::config::Language::Any;
        assert!(!off.reload_wanted(), "off stays off");
    }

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

    #[test]
    fn listen_waits_restarts_or_starts_by_the_grants() {
        let grants = |accessibility, microphone| Grants {
            accessibility,
            microphone,
        };
        let needs = |accessibility, microphone| Needs {
            accessibility,
            microphone,
        };
        let wait = |why: &str| ListenPlan::Wait(why.to_string());
        let both = needs(true, true);
        // What is missing is waited for, whatever this process sees.
        for seen in [grants(false, Microphone::NotAsked), Grants::BOTH] {
            for (microphone, why) in [
                (Microphone::NotAsked, "the Microphone"),
                (Microphone::Denied, "the Microphone"),
                (Microphone::Restricted, "the Microphone"),
            ] {
                let missing = grants(true, microphone);
                assert_eq!(plan_listen(missing, both, seen, false), wait(why));
            }
            let missing = grants(false, Microphone::Granted);
            assert_eq!(
                plan_listen(missing, both, seen, false),
                wait("Accessibility")
            );
            let neither = grants(false, Microphone::NotAsked);
            assert_eq!(
                plan_listen(neither, both, seen, false),
                wait("the Microphone and Accessibility")
            );
        }
        assert_eq!(
            plan_listen(Grants::BOTH, both, Grants::BOTH, false),
            ListenPlan::Start
        );
        assert_eq!(
            plan_listen(Grants::BOTH, both, Grants::BOTH, true),
            ListenPlan::Start
        );
        // Granted, but not as this process sees it: woofer starts again,
        // unless it has already, when it waits.
        for (seen, unseen) in [
            (grants(false, Microphone::Granted), "Accessibility"),
            (grants(true, Microphone::NotAsked), "the Microphone"),
            (grants(true, Microphone::Denied), "the Microphone"),
            (
                grants(false, Microphone::NotAsked),
                "the Microphone and Accessibility",
            ),
        ] {
            assert_eq!(
                plan_listen(Grants::BOTH, both, seen, false),
                ListenPlan::Restart(unseen.into())
            );
            assert_eq!(
                plan_listen(Grants::BOTH, both, seen, true),
                ListenPlan::Unseen(unseen.into())
            );
        }
        // The Microphone alone needed: no key tap, so no start again.
        let heard = grants(false, Microphone::Granted);
        assert_eq!(
            plan_listen(heard, needs(false, true), heard, false),
            ListenPlan::Start
        );
        // `--no-keys --input --output` needs nothing.
        for given in [Grants::BOTH, grants(false, Microphone::Restricted)] {
            assert_eq!(
                plan_listen(given, needs(false, false), given, false),
                ListenPlan::Start,
                "{given:?}"
            );
        }
    }

    /// The daemon asks for a grant when `woofer dictation on` tells it to,
    /// so the grant is its own; only a Mac has any to ask for.
    #[test]
    fn a_grant_is_asked_of_macos_on_a_mac_alone() {
        let fake = Fake::new(Grants {
            accessibility: false,
            microphone: Microphone::NotAsked,
        });
        let replies = [
            grant(&fake, Grant::Microphone),
            grant(&fake, Grant::Accessibility),
        ];
        if cfg!(target_os = "macos") {
            assert_eq!(replies, ["ok", "ok"]);
            assert_eq!(fake.asked(), ["microphone", "accessibility"]);
        } else {
            let none = "error: nothing to grant on this system";
            assert_eq!(replies, [none, none]);
            assert!(fake.asked().is_empty());
        }
    }

    /// A developer run lasts as long as its part: it ends with the part's
    /// error when that fails, and cleanly when the part is off.
    #[test]
    fn a_forced_run_ends_when_its_part_does() {
        let state = |state, detail: Option<&str>| PartStatus {
            state,
            detail: detail.map(str::to_string),
            ..PartStatus::default()
        };
        assert!(matches!(
            forced_outcome(&state(PartState::Off, None)),
            Some(Ok(()))
        ));
        let failed = forced_outcome(&state(PartState::Failed, Some("port 1 is held")));
        assert_eq!(failed.unwrap().unwrap_err().to_string(), "port 1 is held");
        for going in [PartState::Starting, PartState::On, PartState::Waiting] {
            assert!(forced_outcome(&state(going, None)).is_none(), "{going:?}");
        }
    }

    /// Two loads of listen never fetch its model at once: the second
    /// waits, then finds it there. Here it is there already, so nothing
    /// is fetched.
    #[test]
    fn a_second_fetch_waits_for_the_first() {
        let models = tempfile::tempdir().unwrap();
        let english = listen::config::Config::default();
        let (dir, marker) = listen::engine::model(english.language);
        let whole = models.path().join(dir).join(marker);
        std::fs::create_dir_all(whole.parent().unwrap()).unwrap();
        std::fs::write(&whole, b"whole").unwrap();
        assert!(
            listen::models::present(models.path(), &english),
            "nothing to fetch"
        );

        let first = FETCH.lock().unwrap();
        let path = models.path().to_path_buf();
        let second = std::thread::spawn(move || fetched(&path, &english));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!second.is_finished(), "fetched beside the first");
        drop(first);
        second.join().unwrap().unwrap();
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
    fn a_dictation_hushes_the_say_in_this_process_and_nothing_without_one() {
        let slot: Hush = Arc::new(Mutex::new(None));
        let hush = hush_for(slot.clone());
        let none = hush();
        none.hush();
        drop(none);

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
        let dictation = hush();
        std::thread::sleep(Duration::from_millis(200));
        assert!(speech.speaking(), "stopped by the key alone");
        dictation.hush();
        let deadline = Instant::now() + Duration::from_secs(1);
        while speech.speaking() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!speech.speaking(), "still speaking 1 s after the hush");
    }

    /// What `client` was sent, as text.
    fn sent(client: &Kept) -> String {
        String::from_utf8(client.bytes()).unwrap()
    }

    /// Waits up to 2 s for the daemon to let go of every handle to
    /// `client`, the watch on it included.
    fn let_go(client: &Kept) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !client.closed() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        client.closed()
    }

    /// claude, speaking in `d`'s say, which plays on until interrupted.
    fn claude_speaks(d: &mut Daemon) -> say::speech::Speaker {
        speaking(d);
        let speech = d.hush.lock().unwrap().clone().unwrap();
        let claude = say::speech::Speaker {
            pid: 7,
            name: "claude".into(),
            project: Some("~/code/woofer".into()),
            label: None,
            folder: None,
        };
        speech
            .speak_for(
                "claude",
                Some(claude.clone()),
                "one two three",
                Language::English,
                Settings::default(),
            )
            .unwrap();
        claude
    }

    #[test]
    fn now_says_at_once_what_woofer_is_doing() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let mut d = daemon(ListenPart::Off, Grants::BOTH, true);
        let client = Kept::default();
        runtime.block_on(d.answer("now", Box::new(client.clone())));
        assert_eq!(
            sent(&client),
            "{\"n\":0,\"dictating\":false,\"speaking\":false,\"speaker\":null,\"muted\":false,\"live\":false}\n"
        );
        let claude = claude_speaks(&mut d);
        let client = Kept::default();
        runtime.block_on(d.answer("now", Box::new(client.clone())));
        let now: Now = serde_json::from_str(&sent(&client)).unwrap();
        assert_eq!(
            now,
            Now {
                n: 1,
                dictating: false,
                speaking: true,
                speaker: Some(claude),
                muted: false,
                live: false,
                notice: None,
            }
        );
    }

    /// A client asking after the change woofer is at waits for the next,
    /// and is answered then, and let go; one asking after an earlier
    /// change, or one this daemon never made, is answered at once.
    #[test]
    fn now_after_the_last_change_waits_for_the_next() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let mut d = daemon(ListenPart::Off, Grants::BOTH, true);
        let waiting = Kept::default();
        runtime.block_on(d.answer("now after 0", Box::new(waiting.clone())));
        assert_eq!(sent(&waiting), "", "nothing has changed");
        d.refresh();
        assert_eq!(sent(&waiting), "", "still nothing");

        claude_speaks(&mut d);
        d.refresh();
        let now: Now = serde_json::from_str(&sent(&waiting)).unwrap();
        assert_eq!((now.n, now.speaking), (1, true));
        assert!(let_go(&waiting));
        assert!(d.waiting.is_empty());

        for after in ["0", "99"] {
            let client = Kept::default();
            let line = format!("now after {after}");
            runtime.block_on(d.answer(&line, Box::new(client.clone())));
            let now: Now = serde_json::from_str(&sent(&client)).unwrap();
            assert_eq!(now.n, 1, "{line}");
        }
    }

    /// Muting and unmuting are changes too, for the menu bar's icon.
    #[test]
    fn now_says_whether_agents_are_muted() {
        let mut d = daemon(ListenPart::Off, Grants::BOTH, true);
        speaking(&mut d);
        let speech = d.hush.lock().unwrap().clone().unwrap();
        speech.mute(None);
        d.refresh();
        assert_eq!((d.now.n, d.now.muted), (1, true));
        speech.unmute();
        d.refresh();
        assert_eq!((d.now.n, d.now.muted), (2, false));
    }

    /// A dictation recording reads as dictating, and while it holds
    /// speech, nobody speaks.
    #[test]
    fn a_dictation_reads_as_dictating() {
        let dir = tempfile::tempdir().unwrap();
        let config = listen::config::Config {
            sounds: false,
            history: false,
            ..listen::config::Config::default()
        };
        let files = listen::session::Files {
            vocabulary: dir.path().join("vocabulary.txt"),
            config: dir.path().join("config.toml"),
            history: dir.path().join("history.txt"),
        };
        let listen = Listen::on_with(
            config.clone(),
            Box::new(Deaf),
            Box::new(Tone::default()),
            Box::new(SocketOutput(Box::new(Nowhere))),
            files,
            false,
            || Box::new(()),
            common::Changed::default(),
            common::words::Words::default(),
            None,
        )
        .unwrap();
        listen
            .hear(Box::new(SocketOutput(Box::new(Nowhere))))
            .unwrap();
        let mut d = daemon(ListenPart::On { listen, config }, Grants::BOTH, true);
        d.refresh();
        assert_eq!(
            d.now,
            Now {
                n: 1,
                dictating: true,
                ..Now::default()
            }
        );
        if let ListenPart::On { listen, .. } = std::mem::replace(&mut d.listen, ListenPart::Off) {
            listen.off();
        }
        d.refresh();
        assert_eq!(
            d.now,
            Now {
                n: 2,
                ..Now::default()
            }
        );
    }

    /// Fails as it hears.
    struct Broken;

    impl listen::engine::Recognizer for Broken {
        fn name(&self) -> &'static str {
            "broken"
        }

        fn reset(&mut self) {}

        fn push(&mut self, _samples: &[f32]) -> anyhow::Result<String> {
            anyhow::bail!("the model fell over")
        }

        fn finish(&mut self) -> anyhow::Result<String> {
            Ok(String::new())
        }
    }

    /// Why the last dictation typed nothing is told with what woofer is
    /// doing, for the window shown while you dictate to say.
    #[test]
    fn why_a_dictation_typed_nothing_reads_in_now() {
        let dir = tempfile::tempdir().unwrap();
        let config = listen::config::Config {
            sounds: false,
            history: false,
            ..listen::config::Config::default()
        };
        let files = listen::session::Files {
            vocabulary: dir.path().join("vocabulary.txt"),
            config: dir.path().join("config.toml"),
            history: dir.path().join("history.txt"),
        };
        let listen = Listen::on_with(
            config.clone(),
            Box::new(Broken),
            Box::new(Tone::default()),
            Box::new(SocketOutput(Box::new(Nowhere))),
            files,
            false,
            || Box::new(()),
            common::Changed::default(),
            common::words::Words::default(),
            None,
        )
        .unwrap();
        listen.key(KeyEvent::Down).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while listen.status().notice.is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut d = daemon(ListenPart::On { listen, config }, Grants::BOTH, true);
        d.refresh();
        let why = d.now.notice.as_ref().map(|notice| notice.why);
        assert_eq!(why, Some(listen::notice::Why::Recogniser));
        if let ListenPart::On { listen, .. } = std::mem::replace(&mut d.listen, ListenPart::Off) {
            listen.off();
        }
    }

    /// A waiting client that goes away is let go at once, and never
    /// answered.
    #[test]
    fn a_waiting_client_that_goes_away_is_let_go() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (messages, mut received) = mpsc::channel(16);
        let mut d = daemon(ListenPart::Off, Grants::BOTH, true);
        d.messages = messages;
        // Reads nothing but its end: gone as soon as it is watched.
        let gone = Kept::default();
        runtime.block_on(d.answer("now after 0", Box::new(gone.clone())));
        assert_eq!(d.waiting.len(), 1);
        let Some(Message::Unwaited(id)) = received.blocking_recv() else {
            panic!("the watch never said the client went");
        };
        d.unwaited(id);
        assert!(d.waiting.is_empty());
        assert!(let_go(&gone));
        assert_eq!(sent(&gone), "");
    }

    /// A client waits `WAIT` at most, then is answered with what woofer is
    /// doing all the same, under the same number.
    #[test]
    fn a_client_waits_for_a_change_no_longer_than_wait() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let mut d = daemon(ListenPart::Off, Grants::BOTH, true);
        let waiting = Kept::default();
        runtime.block_on(d.answer("now after 0", Box::new(waiting.clone())));
        d.expire(Instant::now() + WAIT - Duration::from_secs(1));
        assert_eq!(sent(&waiting), "");
        d.expire(Instant::now() + WAIT);
        assert_eq!(
            sent(&waiting),
            "{\"n\":0,\"dictating\":false,\"speaking\":false,\"speaker\":null,\"muted\":false,\"live\":false}\n"
        );
        assert!(d.waiting.is_empty());
        assert!(let_go(&waiting));
    }

    /// A part telling of a change wakes the daemon's loop.
    #[test]
    fn a_part_telling_of_a_change_wakes_the_loop() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let d = daemon(ListenPart::Off, Grants::BOTH, true);
        d.changed().tell();
        let woken = runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(1), d.stirred.notified()).await
        });
        assert!(woken.is_ok());
    }

    #[test]
    fn what_an_agent_says_during_a_dictation_plays_once_it_ends() {
        let slot: Hush = Arc::new(Mutex::new(None));
        let hush = hush_for(slot.clone());
        let output = Arc::new(NullOutput::new());
        let speech = Arc::new(Speech::new(
            Arc::new(ToneTts),
            output.clone(),
            600,
            say::voices::default_voice(),
        ));
        *slot.lock().unwrap() = Some(speech.clone());
        let dictation = hush();
        speech
            .speak_for(
                "claude",
                None,
                "one two three",
                Language::English,
                Settings::default(),
            )
            .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(output.plays(), 0, "played over the dictation");
        assert!(!speech.muted());
        drop(dictation);
        let deadline = Instant::now() + Duration::from_secs(1);
        while speech.speaking() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(output.plays(), 1, "never played once it ended");
    }
}
