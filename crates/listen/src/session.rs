//! One thread that runs dictations: key events in, audio pulled from the
//! recording, heard by the recogniser, filtered, and typed once, as the
//! dictation ends. A dictation can also be started for a client, which
//! takes its words, as they come, instead of the keyboard.
//!
//! Each is heard with the user's vocabulary, and, where the app it is for
//! works in a folder the config file has a project for, with that
//! project's own before it (`project`, `focus`); with `learn_vocabulary`
//! on, with what the docs of that project taught between the two
//! (`learn`).
//!
//! A stopped dictation records on for a moment, its tail, longer while
//! speech goes on, so a word still being said as the key comes up is
//! heard whole (see `tail`); a cancelled one ends at once, and types
//! nothing.
//!
//! As its tail ends, a dictation the recogniser can hear again whole is
//! (`Recognizer::reread`), and the second hearing is typed in place of
//! the stream; any other is typed as it streamed. It is typed where it
//! began: if another window has come to the front by then, as another
//! agent's script brings its own, the dictation's is brought back for it,
//! and the other given the front back after (`Output::raise`); not if
//! that window is gone or will not come, or a password field has the
//! keyboard. Where a held modifier would reach the typed keys and
//! make shortcuts of them (all but macOS, which types without modifiers),
//! it waits for the key to come up.
//!
//! Every turn of live mode goes to the window in front as live mode began,
//! brought back for it the same way, until that closes, which ends live
//! mode. With `apps`, every dictation, a key's or a turn, goes instead to
//! the window of one of those apps you were last in, brought back the
//! same way, and never to another app's (`Session::aim`).
//!
//! A terminal that takes words without the keyboard (`crate::terminal`) is
//! sent them, wherever its window is, and the typing above is for when it
//! does not: in Rex for every dictation, in Herdr for the turns of live
//! mode, which are sent while the next is heard (`Session::deliver`).
//!
//! A dictation that heard no speech (`Tail::spoken`) types nothing: on
//! the room alone, under a second of it, Unified often hears "Okay." or
//! "Yeah.". Where something is to blame for nothing being typed, the
//! window shown while you dictate says what (`crate::notice`).
//!
//! One that starts soon after the last, in the same window with no key
//! or click since that was typed, is also heard after it as one stretch
//! before it is typed, and where a sentence runs on from the one into
//! the other, the full stop that ended the first is taken back and the
//! second typed without its capital (`fix::join`).

use crate::audio::cue::{self, Cue, sound};
use crate::audio::{Capturer, Lowered, Recorded};
use crate::builtin;
use crate::config::Config;
use crate::engine::{self, Recognizer};
use crate::fix;
use crate::history;
use crate::keys::KeyEvent;
use crate::learn::Learner;
use crate::live;
use crate::notice::{Notice, Why};
use crate::output::Output;
use crate::pauses::Pauses;
use crate::project;
use crate::secure::Secure;
use crate::tail::{self, Tail};
use crate::terminal::{Sent, Terminal};
use crate::text::TextFilter;
use crate::trigger::{Action, Input, Trigger};
use crate::turn::{self, Turn};
use crate::vocabulary::Vocabulary;
use common::spoken::Spoken;
use common::words::Words;
use common::{Changed, Os};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the recording is read while dictating.
const POLL: Duration = Duration::from_millis(80);
/// A client's dictation stops after this long without a word: the client
/// says when it is done.
const QUIET: Duration = Duration::from_secs(120);
/// A tapped dictation ends itself once the pause after a thought is as
/// long as the thought asks for (`turn`), and stops after this long
/// without a word whatever it said: walked away from, or a noise hides
/// the pause from the audio.
const SILENT: Duration = Duration::from_secs(20);
/// Any dictation stops after this long.
pub const LONGEST: Duration = Duration::from_secs(600);
/// A press is a dictation, not the start of a shortcut, once it has lasted
/// this long with no other key: then say is hushed. say is held from the
/// press, so nothing it is told meanwhile starts; recording and the start
/// sound begin with the press too, so no word is lost and none waits.
const ANNOUNCE: Duration = Duration::from_millis(250);
/// A client's dictation has paused once its recogniser has given no text
/// for one of its steps and this long more: then what the filter holds
/// back is sent, not left for the next word or the end. Speech gives text
/// every step (`engine::step`); the margin covers a poll and a step's
/// work, under 60 ms. A shorter wait would send each step's last word on
/// its own, and split the vocabulary's names of two words.
const SETTLE: Duration = Duration::from_millis(250);

/// A dictation that starts this soon after the last one ended may go on
/// with its sentence, and the two are heard as one stretch (`join`). A
/// sentence said over several presses picks up within a breath or a
/// thought, a few seconds; after 10 the next is far likelier a new one,
/// and the last one's words and audio, kept in memory until then, are
/// let go. What is heard decides, not the clock: at 0.7 s between them
/// and at 6.8 s the same pairs were heard as one sentence.
const JOINS: Duration = Duration::from_secs(10);

/// How long a window brought back to the front for a dictation has to get
/// there; one that takes longer is not typed into.
const BRING: Duration = Duration::from_millis(500);
/// How long the keys typed into a window brought back get to reach it
/// before the front is given back: the system hands each to the app in
/// front as it takes it, not as it was typed.
const LAND: Duration = Duration::from_millis(150);

/// A turn of live mode not sent to its terminal is typed into that
/// window only this soon after it was said: later, as once it has waited
/// for a draft, another terminal may have focus there, and Return would
/// send it to that one's agent.
const LATE: Duration = Duration::from_secs(5);

/// How long a session that ends waits for the turns of live mode on their
/// way to a terminal.
const PARTING: Duration = Duration::from_secs(1);

/// Whether the start sound plays before the microphone opens on `os`. On a
/// Mac the microphone opens only once its device has started, about half
/// a second, so the sound goes first and both are ready together. On
/// Linux the stream opens at once and the device starts behind it, and a
/// virtual machine's host starts its devices one at a time: the sound
/// first has the host start the speakers, then the microphone, live half
/// a second after the sound, so the first word said after it is lost.
/// There the microphone opens first, and the sound's speakers start
/// behind it.
fn sound_first(os: Os) -> bool {
    os != Os::Linux
}

/// Plays a cue: the system's player, or a test's.
type Player = Arc<dyn Fn(Cue) + Send + Sync>;

/// What `callbox status` reports.
#[derive(Debug, Clone, Default)]
pub struct Status {
    pub engine: String,
    pub key: String,
    pub recording: bool,
    /// Live mode is on (`live`).
    pub live: bool,
    pub dictations: u64,
    pub last_error: Option<String>,
    /// Why the last dictation typed nothing, until the next starts.
    pub notice: Option<Notice>,
    /// Secure input, while it lasts and so the key starts nothing.
    pub secure_input: Option<crate::secure::Held>,
}

/// What a session is told.
pub enum Event {
    /// The key, and when.
    Key(KeyEvent, Instant),
    /// Start a dictation, as a tap would, whose words go to `client` and
    /// never the keyboard. `started` says whether it did, or why not.
    Hear {
        client: Box<dyn Output>,
        id: u64,
        started: Sender<Result<(), Refusal>>,
    },
    /// The client of dictation `id` is done: stop it as the quiet does.
    ClientDone(u64),
    /// Live mode on, off, or, with `None`, flipped: `done` says which it
    /// now is, or why it could not.
    Live {
        on: Option<bool>,
        done: Sender<Result<bool, Refusal>>,
    },
    /// Cancel any dictation, as Esc does, and end.
    Off,
}

/// Why a dictation for a client, or live mode, did not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Another dictation runs or records its tail, its text waits for the
    /// key, or the key that stopped it is still down.
    Busy,
    /// The recording would not start: why, as the last error says it.
    Unrecorded(String),
}

/// say, kept from talking over a dictation. Taken as the key goes down,
/// so nothing an agent says next starts while the press may be one;
/// hushed once it is one, so what an agent is saying stops; dropped as
/// the dictation ends, however it ends, so what waited plays.
pub trait Hush: Send {
    /// Stops what say is saying, and drops what it had queued.
    fn hush(&self);
}

/// Nothing to hush, as in a run of listen alone.
impl Hush for () {
    fn hush(&self) {}
}

/// The files a session reads and writes.
pub struct Files {
    /// Read at each dictation.
    pub vocabulary: PathBuf,
    /// The config file, read at each dictation that starts in a folder,
    /// for the vocabulary of the project it is under.
    pub config: PathBuf,
    /// Where finished dictations are kept, if `config.history`.
    pub history: PathBuf,
}

pub struct Session {
    config: Config,
    files: Files,
    engine: Box<dyn Recognizer>,
    capturer: Box<dyn Capturer>,
    output: Box<dyn Output>,
    trigger: Trigger,
    recording: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
    current: Option<Dictation>,
    /// Text of a finished dictation, waiting for the key to come up.
    waiting: Option<Waiting>,
    /// Holds say as a press begins: what it is told next waits for as
    /// long as what this returns is held, and that is hushed once the
    /// press is a dictation.
    hush: Option<Box<dyn Fn() -> Box<dyn Hush> + Send>>,
    /// Counts the keys pressed and clicks made, but the dictation key,
    /// as the key watcher sees them: a dictation goes on with the last
    /// one's sentence only while that still ends at the cursor. Without
    /// it, none does.
    touched: Option<Arc<AtomicU64>>,
    /// The last dictation, while the next may go on with its sentence.
    last: Option<Last>,
    play: Player,
    /// The start sound plays before the microphone opens, not after.
    sound_first: bool,
    /// Told as `recording` changes.
    changed: Changed,
    /// Where a dictation's words are noted, while a client listens.
    words: Words,
    /// The terms agents said lately.
    spoken: Spoken,
    /// What learns a project's vocabulary from its docs, if anything does.
    learner: Option<Learner>,
    /// How likely a voice, its last 8 s, has finished, where that can be
    /// heard (`smart_turn`): a tapped dictation ends itself sooner when it
    /// has.
    voice: Option<Voice>,
    /// Live mode, while it is on.
    live: Option<Live>,
    /// The turns of live mode on their way to a terminal that takes its
    /// time (`Terminal::waits`), oldest first, sent one at a time so they
    /// land in the order said.
    sending: VecDeque<Sending>,
    /// Whether say is speaking, the output is in your ears, and the
    /// screen is locked, for live mode: the system's, or a test's.
    speaking: Ask,
    headphones: Ask,
    locked: Ask,
    /// Turns the microphone's voice detection on, where it has one, for
    /// live mode: it hears you past say's echo on speakers. Off as what it
    /// returns is dropped.
    vad: Box<dyn Fn() -> Option<Ask> + Send>,
    /// The notices given so far (`notice`).
    notices: u64,
    /// Whether secure input lasts, and who holds it: while it does, the
    /// key starts no dictation.
    secure: Secure,
    /// The key went down as secure input lasted: until it comes up, it
    /// and every key are let go.
    blocked: bool,
}

/// Text waiting for the key to come up: the window it is for, and whether
/// it is a turn of live mode, sent with Return.
struct Waiting {
    text: String,
    front: Option<i64>,
    terminal: Option<Box<dyn Terminal>>,
    live: bool,
}

/// Asks the system a yes or no.
type Ask = Box<dyn Fn() -> bool + Send>;

/// Live mode, on: the microphone open, and what it heard between turns.
struct Live {
    recording: Box<dyn Recorded>,
    onset: live::Onset,
    ring: live::Ring,
    duplex: live::Duplex,
    /// Hands the microphone on to the turn being said.
    relay: live::Relay,
    /// The microphone's voice detection, where it has one: whether it
    /// hears a voice now, the speakers' echo cancelled.
    vad: Option<Ask>,
    /// When it began, or a turn last started: it ends after `live::IDLE`
    /// without one.
    heard: Instant,
    /// When the screen was last checked for a lock.
    checked: Instant,
    /// say spoke since the last turn ended, or live mode began: the next
    /// turn answers an agent.
    spoke: bool,
    /// What the microphone took while the key is down and may yet be held:
    /// heard once the press is a tap, dropped once it is a hold.
    press: Vec<f32>,
    /// What it took that was said after the key last moved, for the next
    /// take.
    later: Vec<f32>,
    /// The window its turns go to, as `Session::aim` last told it; `None`
    /// while there is none.
    target: Option<i64>,
}

/// A turn of live mode on its way to a terminal.
struct Sending {
    /// The window it is for, to be typed into if it is not sent.
    front: Option<i64>,
    text: String,
    /// When it was said.
    since: Instant,
    /// The terminal, until it is told.
    terminal: Option<Box<dyn Terminal>>,
    /// What came of it, once told.
    sent: Option<Receiver<Sent>>,
}

/// Judges how likely a voice has finished, 0 to 1, from its last 8 s.
pub type Voice = Box<dyn FnMut(&[f32]) -> Option<f32> + Send>;

/// A dictation typed, kept for `JOINS` in case the next goes on with its
/// sentence.
struct Last {
    /// What stands where it was typed, as far back as is known.
    text: String,
    /// The app it was typed into.
    front: Option<i64>,
    /// The keys and clicks counted once it was typed.
    touches: u64,
    /// When its key came up.
    ended: Instant,
}

struct Dictation {
    recording: Box<dyn Recorded>,
    filter: TextFilter,
    /// The app in front when it started.
    front: Option<i64>,
    /// The terminal that had focus there then, where it takes the words
    /// without the keyboard.
    terminal: Option<Box<dyn Terminal>>,
    /// Everything filtered so far.
    said: String,
    /// How much of `said` its client has, in bytes.
    sent: usize,
    started: Instant,
    /// When words last came: a dictation with the key up stops once none
    /// have for a while.
    last_speech: Instant,
    /// The audio's frame they last came on, none before any: a pause is
    /// heard in them where a noise keeps the audio from going quiet.
    worded_at: Option<usize>,
    /// What the recogniser gave, which says how long a pause ends a
    /// tapped dictation.
    turn: Turn,
    /// say is hushed: the press is no shortcut.
    announced: bool,
    /// The speakers, turned down as the key went down, and up again at
    /// once if it was a shortcut.
    lowered: Option<Lowered>,
    /// What takes the words instead of the keyboard, and its dictation's
    /// id; dropped as the dictation ends.
    client: Option<(u64, Box<dyn Output>)>,
    /// say, held: hushed once the press is a dictation, and let go as this
    /// is dropped with the dictation, however that ends.
    say: Option<Box<dyn Hush>>,
    /// When it was stopped: it records on for its tail from then.
    stopped: Option<Instant>,
    /// The audio heard, told speech or not, which says when the tail is
    /// over, and whether there is anything to type.
    tail: Tail,
    /// When the recording was last taken.
    taken: Instant,
    /// The vocabulary it is heard with, which its second hearing is
    /// filtered with too.
    vocabulary: Vocabulary,
    /// A turn of live mode: typed alone, and sent with Return.
    live: bool,
    /// The recogniser failed while it was heard.
    broke: bool,
}

impl Dictation {
    /// Whether the recogniser has given a word yet.
    fn worded(&self) -> bool {
        self.last_speech > self.started
    }
}

impl Session {
    pub fn new(
        config: Config,
        files: Files,
        engine: Box<dyn Recognizer>,
        capturer: Box<dyn Capturer>,
        output: Box<dyn Output>,
        recording: Arc<AtomicBool>,
        status: Arc<Mutex<Status>>,
    ) -> Session {
        // Written and loaded now, so the first start sound isn't late.
        if config.sounds {
            cue::ready();
        }
        Session {
            config,
            files,
            // Long pauses cut short: past one, the first word was lost.
            engine: Box::new(Pauses::new(engine)),
            capturer,
            output,
            trigger: Trigger::new(),
            recording,
            status,
            current: None,
            waiting: None,
            hush: None,
            touched: None,
            last: None,
            play: Arc::new(sound),
            sound_first: sound_first(Os::HERE),
            changed: Changed::default(),
            words: Words::default(),
            spoken: Spoken::default(),
            learner: None,
            voice: None,
            live: None,
            sending: VecDeque::new(),
            speaking: Box::new(|| false),
            headphones: Box::new(crate::audio::speakers::headphones),
            locked: Box::new(live::locked),
            vad: Box::new(|| None),
            notices: 0,
            secure: Secure::default(),
            blocked: false,
        }
    }

    /// Learn with `learner` the vocabulary of the project each dictation
    /// starts in, from its docs, once `learn_vocabulary` is on.
    pub fn learning(mut self, learner: Learner) -> Session {
        self.learner = Some(learner);
        self
    }

    /// Count on `touched` for the keys pressed and clicks made, but the
    /// dictation key, so a dictation typed with none since the last was
    /// may go on with its sentence (`join`).
    pub fn watching(mut self, touched: Arc<AtomicU64>) -> Session {
        self.touched = Some(touched);
        self
    }

    /// Tell `changed` each time a dictation starts recording or stops.
    pub fn telling(mut self, changed: Changed) -> Session {
        self.changed = changed;
        self
    }

    /// Hear each dictation with `spoken`, the terms agents said lately,
    /// right after a project's entry's (`Vocabulary::and_said`).
    pub fn hearing(mut self, spoken: Spoken) -> Session {
        self.spoken = spoken;
        self
    }

    /// Note in `words`, while a client listens, what each dictation has
    /// heard so far, and as it ends, what it came to.
    pub fn showing(mut self, words: Words) -> Session {
        self.words = words;
        self
    }

    /// Judge with `voice` whether a tapped dictation's speaker has
    /// finished, as a pause begins.
    pub fn judging(mut self, voice: Voice) -> Session {
        self.voice = Some(voice);
        self
    }

    /// Ask `speaking` whether say speaks: in live mode, on speakers, what
    /// the microphone hears then is no turn.
    pub fn minding(mut self, speaking: impl Fn() -> bool + Send + 'static) -> Session {
        self.speaking = Box::new(speaking);
        self
    }

    /// Turn the microphone's voice detection on with `vad` as live mode
    /// begins, where it has one (`audio::vad::detect`): on speakers it
    /// hears you over say.
    pub fn detecting(
        mut self,
        vad: impl Fn() -> Option<crate::audio::vad::Voice> + Send + 'static,
    ) -> Session {
        self.vad = Box::new(vad);
        self
    }

    /// Start no dictation at the key while `secure` says secure input
    /// lasts.
    pub fn securing(mut self, secure: Secure) -> Session {
        self.secure = secure;
        self
    }

    /// Run `hush` as each press begins, so the user is not talked over,
    /// hush what it returns once the press is a dictation, and hold it
    /// until the dictation ends.
    pub fn hushing(mut self, hush: impl Fn() -> Box<dyn Hush> + Send + 'static) -> Session {
        self.hush = Some(Box::new(hush));
        self
    }

    /// Run until `Event::Off`, or until every sender of `events` is gone.
    pub fn run(mut self, events: Receiver<Event>) {
        'events: loop {
            match events.recv_timeout(self.wait(Instant::now())) {
                Ok(event) => {
                    if !self.handle(event) {
                        break;
                    }
                    // And whatever queued meanwhile, before the tick: a key
                    // pressed while the microphone opened makes the press
                    // a shortcut, which the tick must know before it
                    // would hush say.
                    while let Ok(event) = events.try_recv() {
                        if !self.handle(event) {
                            break 'events;
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.tick();
        }
        // A dictation in its tail was stopped: it ends as it would have,
        // with what it heard so far.
        if self.ending() {
            self.finish();
            self.publish(false);
        }
        self.leave_live("listen stopped");
        // And what is on its way is seen off, if it soon is: a thread that
        // has a turn sends it yet, but nothing would type it instead.
        let stopped = Instant::now();
        while !self.sending.is_empty() && stopped.elapsed() < PARTING {
            std::thread::sleep(Duration::from_millis(10));
            self.deliver();
        }
        if !self.sending.is_empty() {
            tracing::info!("{} live turns not known to be sent", self.sending.len());
        }
    }

    /// How long to wait, from `now`, for an event before the next tick: a
    /// poll, or until a dictation's base tail has passed, if sooner. With
    /// no dictation, live mode off and no turn on its way, only an event
    /// wakes it, but for letting the last dictation go.
    fn wait(&self, now: Instant) -> Duration {
        if !self.sending.is_empty() && self.current.is_none() {
            return POLL;
        }
        if self.current.is_none() && self.live.is_none() {
            // A poll past, as it is let go only once over `JOINS` old.
            return self.last.as_ref().map_or(Duration::MAX, |last| {
                (last.ended + JOINS + POLL).saturating_duration_since(now)
            });
        }
        let base = self
            .current
            .as_ref()
            .and_then(|d| d.stopped)
            .map(|at| (at + tail::BASE).saturating_duration_since(now));
        match base {
            Some(left) if !left.is_zero() => left.min(POLL),
            _ => POLL,
        }
    }

    /// The dictation is stopped, and records its tail.
    fn ending(&self) -> bool {
        self.current.as_ref().is_some_and(|d| d.stopped.is_some())
    }

    /// Acts on `event`; false once the session is to end.
    fn handle(&mut self, event: Event) -> bool {
        match event {
            Event::Key(event, at) => self.key(event, at),
            Event::Hear {
                client,
                id,
                started,
            } => {
                let heard = self.hear(client, id);
                let running = heard.is_ok();
                // Nobody waits for it any more: no one would hear it.
                if started.send(heard).is_err() && running {
                    let action = self.trigger.on(Input::Escape);
                    self.act(action);
                }
            }
            Event::ClientDone(id) => self.client_done(id),
            Event::Live { on, done } => {
                let _ = done.send(self.switch_live(on));
            }
            Event::Off => {
                let action = self.trigger.on(Input::Escape);
                self.act(action);
                return false;
            }
        }
        true
    }

    /// Start a dictation for `client`, as a tap would, unless one runs,
    /// its text waits for the key, or the key that stopped it is down.
    fn hear(&mut self, client: Box<dyn Output>, id: u64) -> Result<(), Refusal> {
        let busy = self.current.is_some()
            || self.waiting.is_some()
            || self.trigger.recording()
            || self.trigger.key_down()
            || self.live.is_some();
        if busy {
            return Err(Refusal::Busy);
        }
        let now = Instant::now();
        let action = self.trigger.on(Input::Down(now));
        self.act(action);
        if let Some(d) = self.current.as_mut() {
            d.client = Some((id, client));
        }
        let action = self.trigger.on(Input::Up(now));
        self.act(action);
        if self.current.as_ref().is_some_and(|d| d.client.is_some()) {
            return Ok(());
        }
        // It pressed from idle, so only the recording failed to start.
        let why = self.status.lock().unwrap().last_error.clone();
        Err(Refusal::Unrecorded(why.unwrap_or_default()))
    }

    /// Stop the dictation for client `id`, if it is the one running.
    fn client_done(&mut self, id: u64) {
        let ours = self.current.as_ref().and_then(|d| d.client.as_ref());
        if ours.is_some_and(|(running, _)| *running == id) {
            let action = self.trigger.on(Input::Timeout);
            self.act(action);
        }
    }

    fn key(&mut self, event: KeyEvent, at: Instant) {
        // A client's dictation is no shortcut: a key typed meanwhile, as
        // Enter in the client's terminal, is not its to cancel.
        let client = self.current.as_ref().is_some_and(|d| d.client.is_some());
        if event == KeyEvent::Other && client {
            return;
        }
        if self.block(event) {
            return;
        }
        // Heard as the key was until now.
        if matches!(event, KeyEvent::Down | KeyEvent::Up) {
            self.listen_live(Some(at));
        }
        let input = match event {
            KeyEvent::Down => Input::Down(at),
            KeyEvent::Up => Input::Up(at),
            KeyEvent::Other => Input::Other,
            KeyEvent::Escape => Input::Escape,
        };
        let action = self.trigger.on(input);
        self.act(action);
    }

    /// Whether to let `event` go: the key going down while secure input
    /// lasts, with nothing under way, starts no dictation and says why,
    /// and every key until it comes up goes with it. macOS would hide Esc
    /// and the rest from the tap, and type nothing. A dictation, its text
    /// waiting, or live mode, is the key's as ever.
    fn block(&mut self, event: KeyEvent) -> bool {
        match event {
            KeyEvent::Down => {
                let idle = self.current.is_none()
                    && self.waiting.is_none()
                    && self.live.is_none()
                    && !self.trigger.recording()
                    && !self.trigger.key_down();
                self.blocked = idle && self.secure.lasting().is_some();
                if self.blocked {
                    tracing::info!("the key started no dictation: secure input lasts");
                    self.notice(Why::Blocked, false);
                }
                self.blocked
            }
            KeyEvent::Up => std::mem::take(&mut self.blocked),
            KeyEvent::Other | KeyEvent::Escape => self.blocked,
        }
    }

    /// Act on what the trigger decided.
    fn act(&mut self, action: Action) {
        // Before the slow part, so the key watcher knows at once whether
        // Esc is dictation's: while recording, and while a stopped
        // dictation's text waits for the key to come up.
        let stopping = action == Action::Stop && !self.may_type();
        self.publish(stopping);
        match action {
            Action::None => {}
            Action::Start => self.start(),
            Action::Latch => self.announce(),
            Action::Stop => self.stop(),
            Action::Cancel => self.cancel(),
            // A client's dictation is stopped by the key, never taken for a
            // double tap's first.
            Action::Live(true) if self.current.as_ref().is_some_and(|d| d.client.is_some()) => {
                self.trigger.set_live(false);
                self.stop();
            }
            Action::Live(true) => self.enter_live(),
            Action::Live(false) => self.leave_live("asked to"),
            Action::Send => self.send_turn(),
            Action::Pause => self.pause(),
        }
        if self.may_type()
            && let Some(w) = self.waiting.take()
        {
            if !w.live {
                self.put(w.terminal, w.front, 0, &w.text, false);
            } else if !self.send_line(w.front, w.text.trim_end(), w.terminal) {
                self.refused(w.front);
            }
        }
        self.publish(false);
    }

    /// A dictation records, as `callbox status` and `callbox now` say: one
    /// the key runs, a turn of live mode, or one stopped whose text would
    /// wait for the key to come up, in its tail or after.
    fn dictating(&self) -> bool {
        self.trigger.recording()
            || self.waiting.is_some()
            || (self.ending() && !self.may_type())
            || self.current.as_ref().is_some_and(|d| d.live && d.worded())
    }

    /// Text may be typed now: the key is up, or doesn't reach the typing,
    /// as it never reaches a client's.
    fn may_type(&self) -> bool {
        !self.trigger.key_down()
            || self.output.ignores_held_keys()
            || self.current.as_ref().is_some_and(|d| d.client.is_some())
    }

    /// Whether a dictation records, or is `stopping` with text that will
    /// wait for the key, and whether live mode is on, as `callbox status`
    /// and `callbox now` read them; Esc is dictation's while either is. A
    /// change is told.
    fn publish(&self, stopping: bool) {
        let recording = self.dictating() || stopping;
        let live = self.live.is_some();
        let was = self.recording.swap(recording || live, Ordering::SeqCst);
        let mut status = self.status.lock().unwrap();
        let changed =
            was != (recording || live) || status.recording != recording || status.live != live;
        // The last dictation's notice is no longer news.
        if recording && !status.recording {
            status.notice = None;
        }
        status.recording = recording;
        status.live = live;
        drop(status);
        if changed {
            self.changed.tell();
        }
    }

    /// The press is a dictation: hush say, held since the key went down,
    /// which waits until the dictation ends.
    fn announce(&mut self) {
        let Some(d) = self.current.as_mut() else {
            return;
        };
        if d.announced {
            return;
        }
        d.announced = true;
        if let Some(say) = &d.say {
            say.hush();
        }
    }

    fn start(&mut self) {
        // A press in the last dictation's tail ends it first. Where the key
        // would reach the typing, what it types waits for this press to
        // come up, and goes before anything of the next.
        if self.ending() {
            self.finish();
        }
        // Held before the microphone opens, which takes a moment, so
        // nothing an agent says meanwhile starts over the first word.
        // Dropped, should the microphone fail or the press be a shortcut,
        // it speaks on at once; hushed once the press is a dictation.
        let say = self.hush.as_ref().map(|hush| hush());
        if self.config.sounds && self.sound_first {
            (self.play)(Cue::Start);
        }
        // Down before the microphone opens too, so the first word is not
        // heard over the music. Dropped, should the microphone fail, it
        // comes back up at once.
        let volume = self.config.background.volume;
        let lowered = (volume < 100).then(|| self.capturer.lower(volume as f32 / 100.0));
        let recording = match self.record() {
            Ok(r) => r,
            Err(e) => {
                self.fail(format!("cannot record: {e:#}"));
                self.trigger.on(Input::Escape);
                return;
            }
        };
        if self.config.sounds && !self.sound_first {
            (self.play)(Cue::Start);
        }
        self.engine.reset();
        // With `apps`, for the window of one of theirs that `aim` tells,
        // heard with its project's vocabulary.
        let (front, vocabulary) = if self.config.apps.is_empty() {
            (self.output.front(), self.vocabulary(None))
        } else {
            let front = self.aim(None);
            (front, self.vocabulary(front))
        };
        self.engine.bias(&vocabulary);
        let terminal = front.and_then(|front| self.output.terminal(front, false));
        let now = Instant::now();
        // From the press, which the recording began with: a microphone
        // slow to open eats into `ANNOUNCE`, rather than adding to it.
        let started = self.trigger.pressed().unwrap_or(now);
        self.current = Some(Dictation {
            recording,
            filter: TextFilter::new(&vocabulary),
            front,
            terminal,
            said: String::new(),
            sent: 0,
            started,
            last_speech: now,
            worded_at: None,
            turn: Turn::default(),
            announced: false,
            lowered,
            client: None,
            say,
            stopped: None,
            tail: Tail::default(),
            taken: now,
            vocabulary,
            live: false,
            broke: false,
        });
        tracing::info!("dictation started");
    }

    /// A recording of the microphone. Where the start sound goes first,
    /// it is not waited for: a Mac's takes half a second to start, and
    /// the keys pressed meanwhile, a double tap's second among them, are
    /// acted on at once, its recording hearing nothing until then. On
    /// Linux it is, so the sound plays once it has.
    fn record(&self) -> anyhow::Result<Box<dyn Recorded>> {
        if self.sound_first {
            self.capturer.open()
        } else {
            self.capturer.start()
        }
    }

    /// Live mode on, off, or flipped with `None`, from the menu bar or
    /// `callbox live`: whether it now is on. Not while the key or a client
    /// dictates.
    fn switch_live(&mut self, on: Option<bool>) -> Result<bool, Refusal> {
        let was = self.live.is_some();
        let on = on.unwrap_or(!was);
        if on == was {
            return Ok(was);
        }
        if !on {
            self.leave_live("turned off");
            return Ok(false);
        }
        let busy = self.current.is_some()
            || self.waiting.is_some()
            || self.trigger.recording()
            || self.trigger.key_down();
        if busy {
            return Err(Refusal::Busy);
        }
        if self.config.sounds && self.sound_first {
            (self.play)(Cue::LiveOn);
        }
        // Waited for: the menu bar or `callbox live` asked, and is told
        // if it cannot start.
        let recording = self.capturer.start().map_err(|e| {
            let why = format!("cannot record: {e:#}");
            self.fail(why.clone());
            Refusal::Unrecorded(why)
        })?;
        if self.config.sounds && !self.sound_first {
            (self.play)(Cue::LiveOn);
        }
        self.begin_live(recording);
        Ok(true)
    }

    /// A double tap: live mode on, with the first tap's microphone, whose
    /// dictation is let go untyped.
    fn enter_live(&mut self) {
        let recording = match self.current.take() {
            Some(d) => d.recording,
            None => match self.record() {
                Ok(recording) => recording,
                Err(e) => {
                    self.fail(format!("cannot record: {e:#}"));
                    self.trigger.set_live(false);
                    return;
                }
            },
        };
        self.engine.reset();
        // The first tap struck the start's note: one note rises from it.
        if self.config.sounds {
            (self.play)(Cue::LiveOnTap);
        }
        self.begin_live(recording);
    }

    /// Live mode on, hearing `recording`.
    fn begin_live(&mut self, recording: Box<dyn Recorded>) {
        let now = Instant::now();
        // A turn sent goes on from no dictation before it.
        self.forget();
        let vad = (self.vad)();
        let target = self.aim(None);
        tracing::info!(
            "live mode on, {}",
            if vad.is_some() {
                "the microphone's voice detection on"
            } else {
                "the microphone has no voice detection"
            }
        );
        self.live = Some(Live {
            recording,
            onset: live::Onset::default(),
            ring: live::Ring::default(),
            duplex: live::Duplex::default(),
            relay: live::Relay::default(),
            vad,
            heard: now,
            checked: now,
            spoke: false,
            press: Vec::new(),
            later: Vec::new(),
            target,
        });
        if !self.trigger.live() {
            self.trigger.set_live(true);
        }
        self.publish(false);
    }

    /// The window a turn of live mode starting now is for, its last one
    /// `target`: that, or the one in front as live mode began, callbox's
    /// own passed over. With `apps`, as for any dictation, the one in
    /// front if it is of an app there; else `target` until it closes; else
    /// the topmost of those apps', if any is open.
    fn aim(&self, target: Option<i64>) -> Option<i64> {
        let apps = &self.config.apps;
        if apps.is_empty() {
            return target.or_else(|| self.output.front_other());
        }
        self.output
            .front_other()
            .filter(|&front| self.output.of_app(front, apps))
            .or_else(|| target.filter(|&target| !self.output.gone(target)))
            .or_else(|| self.output.front_of(apps))
    }

    /// Why a dictation for `target`, a turn of live mode if `live`, has no
    /// window to go to, if it has none: never then typed into whatever is
    /// in front. Where the system never says what is (Wayland), only
    /// `apps` needs it to, and a key's dictation never does.
    fn nowhere(&self, target: Option<i64>, live: bool) -> Option<Why> {
        if target.is_some() {
            None
        } else if !self.config.apps.is_empty() {
            Some(Why::App)
        } else if live {
            self.output.front().map(|_| Why::Window)
        } else {
            None
        }
    }

    /// Live mode off, for `why`: a turn in its tail is sent, one still
    /// being said dropped, and the microphone closed.
    fn leave_live(&mut self, why: &str) {
        if self.live.is_none() {
            return;
        }
        if self.current.as_ref().is_some_and(|d| d.live) {
            if self.ending() {
                self.finish();
            } else {
                self.cancel();
            }
        }
        let Some(live) = self.live.take() else {
            return;
        };
        live.recording.cancel();
        if self.trigger.live() {
            self.trigger.set_live(false);
        }
        if self.config.sounds {
            (self.play)(Cue::LiveOff);
        }
        tracing::info!("live mode off: {why}");
        self.publish(false);
    }

    /// A tap in live mode: the turn being said ends now, what was said as
    /// the key was down in it.
    fn send_turn(&mut self) {
        if let Some(live) = self.live.as_mut() {
            let press = std::mem::take(&mut live.press);
            self.hear_live(&press);
        }
        if self
            .current
            .as_ref()
            .is_some_and(|d| d.live && d.stopped.is_none())
        {
            tracing::info!("a live turn sent by a tap");
            self.stop();
        }
    }

    /// The key is held in live mode: what was said since it went down is
    /// dropped, and so is all until it comes up (`hear_live`). A turn
    /// being said before it is sent at once: its tail would be what is
    /// dropped.
    fn pause(&mut self) {
        tracing::info!("live mode paused: the key is held");
        if self.current.as_ref().is_some_and(|d| d.live) {
            if !self.ending() {
                self.stop();
            }
            self.finish();
        }
        if let Some(live) = self.live.as_mut() {
            live.press.clear();
            live.ring.clear();
            live.onset.reset();
        }
    }

    /// Take what live mode's microphone heard, and hear it (`hear_live`):
    /// all of it, or, as the key moves, what was said until `key`, the
    /// rest left for the next take. The key may be acted on late, as after
    /// a turn was typed. Live mode ends as the screen locks, a turn being
    /// said dropped with it.
    fn listen_live(&mut self, key: Option<Instant>) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let mut samples = std::mem::take(&mut live.later);
        match live.recording.take_new() {
            Ok(taken) => samples.extend(taken),
            Err(e) => {
                self.fail(format!("recording failed: {e:#}"));
                self.leave_live("the microphone failed");
                return;
            }
        }
        let now = Instant::now();
        if let Some(key) = key {
            live.later = live::split(&mut samples, now.saturating_duration_since(key));
        }
        // Through a turn too: one being said as the screen locks is
        // dropped, in its tail as well, so nothing is typed there.
        if now.duration_since(live.checked) >= live::CHECK {
            live.checked = now;
            if (self.locked)() {
                if let Some(turn) = self.current.take_if(|d| d.live) {
                    turn.recording.cancel();
                    self.engine.reset();
                    self.shown("");
                    self.forget();
                }
                self.leave_live("the screen locked");
                return;
            }
        }
        self.hear_live(&samples);
    }

    /// Live mode hears `samples`: the turn being said is handed them;
    /// between turns they start one once speech does, unless say is
    /// speaking on speakers, where only the microphone's voice detection
    /// tells you from it. While the key is down they are kept apart, as it
    /// may yet be held; once it is, they are dropped, and the room's floor
    /// never hears them. It ends after `live::IDLE` without a turn,
    /// counted again from the end of a hold.
    fn hear_live(&mut self, samples: &[f32]) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let now = Instant::now();
        let pressing = self.trigger.pressing().is_some();
        let paused = self.trigger.paused();
        if self.current.is_some() || paused {
            live.heard = now;
        }
        if self.current.is_some() {
            if pressing {
                live.press.extend_from_slice(samples);
            } else {
                live.relay.push(samples);
            }
            return;
        }
        if now.duration_since(live.heard) >= live::IDLE {
            self.leave_live("5 minutes without a turn");
            return;
        }
        let speaking = (self.speaking)();
        live.spoke |= speaking;
        let headphones = speaking && (self.headphones)();
        if live.duplex.deaf(now, speaking, headphones) {
            live.onset.reset();
            live.ring.clear();
            live.press.clear();
            // You, talking over say: the turn starts from this take, as
            // what came before was say's.
            if !pressing && !paused && live.vad.as_ref().is_some_and(|vad| vad()) {
                tracing::info!("live mode heard you over say");
                live.ring.push(samples);
                self.start_turn();
            }
            return;
        }
        if paused {
            return;
        }
        if pressing {
            live.press.extend_from_slice(samples);
            return;
        }
        live.ring.push(samples);
        if live.onset.push(samples) {
            self.start_turn();
        }
    }

    /// Speech in live mode: a turn starts, heard from the audio kept
    /// before it, with say held and hushed, for the window `aim` tells.
    fn start_turn(&mut self) {
        let say = self.hush.as_ref().map(|hush| hush());
        if let Some(say) = &say {
            say.hush();
        }
        let Some(target) = self.live.as_ref().map(|live| live.target) else {
            return;
        };
        let front = self.aim(target);
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let now = Instant::now();
        live.target = front;
        live.onset.reset();
        live.heard = now;
        live.relay.push(&live.ring.take());
        let relay = live.relay.clone();
        self.engine.reset();
        let vocabulary = self.vocabulary(front);
        self.engine.bias(&vocabulary);
        let terminal = front.and_then(|front| self.output.terminal(front, true));
        self.current = Some(Dictation {
            recording: Box::new(relay),
            filter: TextFilter::new(&vocabulary),
            front,
            terminal,
            said: String::new(),
            sent: 0,
            started: now,
            last_speech: now,
            worded_at: None,
            turn: Turn::default(),
            announced: true,
            lowered: None,
            client: None,
            say,
            stopped: None,
            tail: Tail::default(),
            taken: now,
            vocabulary,
            live: true,
            broke: false,
        });
        tracing::info!("live mode heard speech: a turn started");
        self.publish(false);
    }

    /// Send a turn of live mode's `text` for `front`, its window, with
    /// Return: straight to `terminal`, or typed (`put`); whether it was,
    /// or is on its way to one that takes its time (`deliver`).
    fn send_line(
        &mut self,
        front: Option<i64>,
        text: &str,
        terminal: Option<Box<dyn Terminal>>,
    ) -> bool {
        if terminal.as_ref().is_some_and(|t| t.waits()) && !self.output.secure() {
            self.sending.push_back(Sending {
                front,
                text: text.to_string(),
                since: Instant::now(),
                terminal,
                sent: None,
            });
            self.deliver();
            return true;
        }
        self.put(terminal, front, 0, text, true)
    }

    /// Send the oldest turn on its way, on a thread of its own, and once
    /// it is sent the next. One that was not is typed as any other is,
    /// unless the screen has locked since or it is `LATE`; live mode ends
    /// if its window has closed.
    fn deliver(&mut self) {
        while let Some(first) = self.sending.front_mut() {
            if let Some(terminal) = first.terminal.take() {
                let (tell, sent) = channel();
                let text = first.text.clone();
                std::thread::spawn(move || {
                    let _ = tell.send(terminal.send(0, &text, true));
                });
                first.sent = Some(sent);
            }
            let sent = match first.sent.as_ref().map(|sent| sent.try_recv()) {
                Some(Ok(sent)) => sent,
                Some(Err(TryRecvError::Empty)) => return,
                Some(Err(TryRecvError::Disconnected)) | None => Sent::Unsure,
            };
            let Some(Sending {
                front, text, since, ..
            }) = self.sending.pop_front()
            else {
                return;
            };
            if self.settled(sent) {
                continue;
            }
            if (self.locked)() {
                tracing::info!("not typing: the screen is locked");
                self.notice(Why::Window, self.config.history);
            } else if since.elapsed() >= LATE {
                tracing::info!("not typing: too long since it was said");
                self.notice(Why::Window, self.config.history);
            } else if !self.type_at(front, 0, &text, true) {
                self.refused(front);
            }
        }
    }

    /// Whether words `sent` so to a terminal are not to be typed: they are
    /// there, or may be, which is told.
    fn settled(&mut self, sent: Sent) -> bool {
        match sent {
            Sent::Yes => {}
            Sent::Unsure => self.notice(Why::Typing, self.config.history),
            Sent::No => tracing::info!("typing the words instead"),
        }
        sent != Sent::No
    }

    /// Put `text` in `front`, after taking back `erase` characters, with
    /// Return if `send`: straight to `terminal`, if there is one, and
    /// typed (`type_at`) if that took none of it; whether it was, all of
    /// it. With a password field in front, as typed: not at all.
    fn put(
        &mut self,
        terminal: Option<Box<dyn Terminal>>,
        front: Option<i64>,
        erase: usize,
        text: &str,
        send: bool,
    ) -> bool {
        if let Some(terminal) = terminal
            && !self.output.secure()
        {
            let sent = terminal.send(erase, text, send);
            if self.settled(sent) {
                return sent == Sent::Yes;
            }
        }
        self.type_at(front, erase, text, send)
    }

    /// The vocabulary a dictation starting now is heard with: the user's,
    /// and before it that of the project the app of `window`, or else the
    /// one in front, works in, if the system says where that is
    /// (`Output::folder_of`, `Output::folder`) and the config file has an
    /// entry for it, then, with `learn_vocabulary` on, what its docs
    /// taught. Anywhere else, the user's alone. The terms agents said
    /// lately go right after the project's, and with `builtin_vocabulary`
    /// on, the built-in ones last.
    fn vocabulary(&self, window: Option<i64>) -> Vocabulary {
        let listed = self.listed(window);
        let before = listed.terms().len();
        let vocabulary = listed.and_said(&self.spoken.terms());
        // How many, never which: they are what an agent said.
        let said = vocabulary.terms().len() - before;
        if said > 0 {
            tracing::info!("heard with {said} terms an agent said");
        }
        if self.config.builtin_vocabulary {
            vocabulary.and_built_in(builtin::TERMS)
        } else {
            vocabulary
        }
    }

    /// The vocabulary listed for a dictation starting now (`vocabulary`).
    fn listed(&self, window: Option<i64>) -> Vocabulary {
        let home = common::paths::home();
        let asked = Instant::now();
        let folder = match window {
            Some(window) => self.output.folder_of(window),
            None => self.output.folder(),
        };
        tracing::debug!(
            "the folder it is for {} in {} ms",
            if folder.is_some() {
                "found"
            } else {
                "not told"
            },
            asked.elapsed().as_millis()
        );
        let Some(folder) = folder else {
            return Vocabulary::load(&self.files.vocabulary);
        };
        let project = project::load(&self.files.config, Some(&home), &folder);
        let learned = match &self.learner {
            Some(learner) if self.config.learn_vocabulary => learner.learned(&folder),
            _ => None,
        };
        let vocabulary = Vocabulary::load_layered(
            project.as_ref().map_or("", |p| &p.lines),
            learned.as_ref().map_or("", |l| &l.lines),
            &self.files.vocabulary,
        );
        // An entry is a setting, so the log may name it; never its words,
        // nor what was learned, which are the project's.
        if let Some(project) = &project {
            tracing::info!(
                "heard with the vocabulary of {}, {} terms with the user's",
                project.dir,
                vocabulary.terms().len()
            );
        }
        if let Some(learned) = &learned {
            tracing::info!(
                "heard with {} terms learned from that project{}",
                learned.terms,
                if learned.learning.is_some() {
                    ", learning them again"
                } else {
                    ""
                }
            );
        }
        vocabulary
    }

    /// Tell the recogniser whether the dictation's words are wanted as
    /// they come: by its client, by a client of `words`, as the window
    /// shown while you dictate is, or while a tapped one records, as what
    /// they say ends it (`turn`). Any other is typed once it ends, and may
    /// be heard only then.
    fn preview(&mut self) {
        let Some(d) = self.current.as_ref() else {
            return;
        };
        let tapped = self.trigger.recording() && !self.trigger.key_down();
        let on = d.client.is_some() || self.words.listened() || tapped || d.live;
        self.engine.preview(on);
    }

    fn tick(&mut self) {
        let held = self.trigger.held(Instant::now());
        if held != Action::None {
            self.act(held);
        }
        self.deliver();
        self.listen_live(None);
        self.preview();
        let Some(d) = self.current.as_mut() else {
            // No dictation can go on with the last one's sentence now.
            if self
                .last
                .as_ref()
                .is_some_and(|l| l.ended.elapsed() > JOINS)
            {
                self.forget();
            }
            return;
        };
        let samples = match d.recording.take_new() {
            Ok(s) => s,
            Err(e) => {
                self.fail(format!("recording failed: {e:#}"));
                self.failed();
                return;
            }
        };
        let now = Instant::now();
        // What is said as the key is down in live mode is kept apart, not
        // taken.
        d.taken = self.trigger.pressing().unwrap_or(now);
        d.tail.push(&samples);
        d.turn.hear(&samples);
        let heard = match self.engine.push(&samples) {
            Ok(h) => h,
            Err(e) => {
                self.fail(format!("recogniser failed: {e:#}"));
                if let Some(d) = self.current.as_mut() {
                    d.broke = true;
                }
                self.failed();
                return;
            }
        };
        // Words, not sound: music or a fan keeps no dictation going.
        let first = d.live && !d.worded();
        if !heard.trim().is_empty() {
            d.last_speech = now;
            d.worded_at = Some(d.tail.frames());
        }
        // A turn of live mode shows once it has a word, so a cough never
        // does.
        let shown = first && d.worded();
        if shown && let Some(live) = self.live.as_mut() {
            live.onset.clear_noise();
        }
        d.turn.push(&heard);
        let mut text = d.filter.push(&heard);
        // Only a client has its words as they come: what is typed waits
        // for them all, and no pause splits it.
        let paused =
            now.duration_since(d.last_speech) >= engine::step(self.config.language) + SETTLE;
        if d.client.is_some() && paused {
            text.push_str(&d.filter.flush());
        }
        d.said.push_str(&text);
        let due = !d.announced && now.duration_since(d.started) >= ANNOUNCE;
        if due {
            self.announce();
        }
        self.send();
        self.show();
        let Some(d) = self.current.as_ref() else {
            return;
        };
        // A stopped one only waits out its tail.
        if let Some(at) = d.stopped {
            if d.tail.over(at.elapsed()) {
                self.finish();
                self.publish(false);
            }
            return;
        }
        if shown {
            self.publish(false);
        }
        // A turn of live mode that gives no word was a noise, not speech,
        // and starts no more while it goes on.
        if d.live && !d.worded() && now.duration_since(d.started) > live::CONFIRM {
            let noise = d.tail.level();
            match (noise, self.live.as_mut()) {
                (Some(db), Some(live)) => {
                    tracing::info!(
                        "live mode heard no word: no turn, its noise at {db:.0} dBFS ignored"
                    );
                    live.onset.ignore(db);
                }
                _ => tracing::info!("live mode heard no word: no turn"),
            }
            self.cancel();
            self.publish(false);
            return;
        }
        let tapped = !self.trigger.key_down();
        let hands_free = tapped && d.client.is_none();
        let silent = if hands_free { SILENT } else { QUIET };
        let quiet = tapped && now.duration_since(d.last_speech) > silent;
        if quiet || now.duration_since(d.started) > LONGEST {
            tracing::info!("dictation timed out");
            self.end();
        } else if hands_free && self.said() {
            self.end();
        }
    }

    /// End the dictation, as it timed out or was said: a turn of live
    /// mode as the trigger has no part in.
    fn end(&mut self) {
        if self.current.as_ref().is_some_and(|d| d.live) {
            self.stop();
            self.publish(false);
        } else {
            let action = self.trigger.on(Input::Timeout);
            self.act(action);
        }
    }

    /// A tapped dictation has said what it meant to: the pause since its
    /// speech is as long as how its words end asks for (`turn`).
    fn said(&mut self) -> bool {
        let step = engine::step(self.config.language);
        let answers = self.live.as_ref().is_some_and(|live| live.spoke);
        let Some(d) = self.current.as_mut() else {
            return false;
        };
        let words = d.worded_at.map(|at| (at, d.tail.since(at)));
        let Some(pause) = turn::pause(d.tail.quiet(), words, step) else {
            return false;
        };
        let engine = &mut self.engine;
        let peek = || {
            engine.peek().unwrap_or_else(|e| {
                tracing::warn!("recogniser failed to look at what it holds back: {e:#}");
                None
            })
        };
        let voice = &mut self.voice;
        let judge = |audio: &[f32]| voice.as_mut().and_then(|judge| judge(audio));
        let wait = |v: &turn::Verdict| {
            if d.live {
                live::wait(v, answers)
            } else {
                v.wait
            }
        };
        let who = if d.live { "a live turn" } else { "dictation" };
        let answering = match (d.live, answers) {
            (false, _) => "",
            (true, true) => ", answering an agent",
            (true, false) => ", answering no agent",
        };
        let heard = |pause: turn::Pause| {
            if pause.by_words {
                "heard in its words, the audio not quiet"
            } else {
                "heard in the audio"
            }
        };
        // What a shorter wait would have cut off: none is under `FINISHED`.
        if let Some((before, verdict)) = d.turn.spoke_on(pause)
            && before.quiet >= turn::FINISHED
        {
            tracing::info!(
                "{who} went on {:.1} s into a pause {} that would have ended it at {:.1} s, {verdict}{answering}",
                before.quiet.as_secs_f32(),
                heard(before),
                wait(&verdict).as_secs_f32(),
            );
        }
        let quiet = pause.quiet;
        match d.turn.verdict(pause, step, peek, judge) {
            Some(verdict) if quiet >= wait(&verdict) => {
                tracing::info!(
                    "{who} ended itself {:.1} s into a pause {}, {verdict}{answering}",
                    quiet.as_secs_f32(),
                    heard(pause),
                );
                true
            }
            _ => false,
        }
    }

    /// The recording or the recogniser failed: a dictation in its tail
    /// ends with what it heard, as it was stopped, and any other as Esc
    /// would end it.
    fn failed(&mut self) {
        if self.ending() {
            self.finish();
            self.publish(false);
        } else {
            let action = self.trigger.on(Input::Escape);
            self.act(action);
        }
    }

    /// Stop the dictation at the key: the speakers come back up and the
    /// stop sound plays now, but it records on for its tail before it
    /// finishes.
    fn stop(&mut self) {
        let Some(d) = self.current.as_mut() else {
            return;
        };
        // A turn of live mode ends with no sound, as it began.
        let cue = self.config.sounds && !d.live;
        turn_up(d.lowered.take(), cue.then(|| self.play.clone()));
        let now = Instant::now();
        d.stopped = Some(now);
        d.tail.stop(now.saturating_duration_since(d.taken));
    }

    /// End the stopped dictation: the rest of its recording heard, and
    /// its client sent the rest of its words; or, typed, heard again whole
    /// where it can be, and typed as heard so where it began, after the
    /// one before it as one sentence where they are one (`join`), or left
    /// for the key to come up. Typed, it is kept for the next to go on
    /// from.
    fn finish(&mut self) {
        self.preview();
        let Some(mut d) = self.current.take() else {
            return;
        };
        if d.live
            && let Some(live) = self.live.as_mut()
        {
            live.spoke = false;
        }
        let before = self.last.take();
        // A turn of live mode its window did not take.
        let mut refused = false;
        let elapsed = d
            .stopped
            .unwrap_or_else(Instant::now)
            .saturating_duration_since(d.started);
        // Asked before it stops, which lets it go.
        let zeros = d.recording.zeros();
        let rest = d.recording.stop().unwrap_or_else(|e| {
            tracing::warn!("recording ended badly: {e:#}");
            Vec::new()
        });
        d.tail.push(&rest);
        let heard = self
            .engine
            .push(&rest)
            .and_then(|mut h| {
                h.push_str(&self.engine.finish()?);
                Ok(h)
            })
            .unwrap_or_else(|e| {
                tracing::warn!("recogniser failed at the end: {e:#}");
                d.broke = true;
                String::new()
            });
        let rest = d.filter.push(&heard) + &d.filter.finish();
        d.said.push_str(&rest);
        // Whatever the recogniser made of a dictation with no speech in
        // it, the room's noise or a sound, was never said.
        if !d.tail.spoken() {
            if !d.said.is_empty() {
                tracing::info!("no speech heard: {} characters not typed", d.said.len());
            }
            d.said.clear();
        }
        {
            let mut status = self.status.lock().unwrap();
            status.dictations += 1;
        }
        let tail = d.stopped.map_or(Duration::ZERO, |at| at.elapsed());
        tracing::info!(
            "dictation stopped after {:.1} s and a {:.2} s tail, {} characters to type",
            elapsed.as_secs_f32(),
            tail.as_secs_f32(),
            d.said.len() - d.sent
        );
        if let Some((_, client)) = d.client.as_mut() {
            let rest = &d.said[d.sent..];
            if !rest.is_empty()
                && let Err(e) = client.type_text(rest)
            {
                tracing::info!("the client took no more: {e:#}");
            }
        } else if d.tail.spoken() {
            // The second hearing may hear words where the stream heard
            // none.
            if let Some(fixed) = self.again(&d.said, &d.vocabulary) {
                d.said = fixed;
            }
            if d.said.trim().is_empty() {
                d.said.clear();
            } else if let Some(why) = self.nowhere(d.front, d.live) {
                tracing::info!("not typing: no window to type into");
                self.notice(why, self.config.history);
            } else if d.live && self.may_type() {
                refused = !self.send_line(d.front, d.said.trim_end(), d.terminal.take());
            } else if self.may_type() {
                let joined = before.and_then(|before| {
                    let join = self.join(&before, &d.said, d.started, d.front, &d.vocabulary)?;
                    Some((join, before.text))
                });
                let (erase, text, stands) = match &joined {
                    Some((join, before)) => (join.erase, &join.text, join.apply(before)),
                    None => (0, &d.said, d.said.clone()),
                };
                if self.put(d.terminal.take(), d.front, erase, text, false) {
                    self.last = Some(Last {
                        text: stands,
                        front: d.front,
                        touches: self.touches(),
                        ended: d.stopped.unwrap_or_else(Instant::now),
                    });
                }
            } else {
                self.waiting = Some(Waiting {
                    text: d.said.clone(),
                    front: d.front,
                    terminal: d.terminal.take(),
                    live: d.live,
                });
            }
        }
        // Nothing came of it at all: say why, where something is to blame.
        if d.client.is_none() && d.said.trim().is_empty() {
            if zeros {
                tracing::info!("the microphone sent only silence");
                self.notice(Why::Silence, false);
            } else if d.broke {
                self.notice(Why::Recogniser, false);
            }
        }
        self.shown(&d.said);
        // Nothing the next could go on from: its audio is let go too.
        if self.last.is_none() {
            self.engine.forget();
        }
        self.remember(&d.said);
        if refused {
            self.refused(d.front);
        }
    }

    /// A turn of live mode did not go to `front`, the window it was for:
    /// live mode ends if that closed. With `apps`, the next turn finds
    /// another.
    fn refused(&mut self, front: Option<i64>) {
        if self.config.apps.is_empty() && front.is_some_and(|w| self.output.gone(w)) {
            self.leave_live("the window closed");
        }
    }

    /// Let go of the last dictation's words and audio.
    fn forget(&mut self) {
        self.last = None;
        self.engine.forget();
    }

    /// The dictation just ended as heard again whole, through a filter of
    /// its own with `vocabulary`, or `streamed`, as it streamed, where
    /// that heard nothing; `None` where the recogniser cannot hear it so,
    /// or fails to.
    fn again(&mut self, streamed: &str, vocabulary: &Vocabulary) -> Option<String> {
        let started = Instant::now();
        let heard = match self.engine.reread() {
            Ok(heard) => heard?,
            Err(e) => {
                tracing::warn!("hearing the dictation again failed: {e:#}");
                return None;
            }
        };
        let mut filter = TextFilter::new(vocabulary);
        let again = filter.push(&heard) + &filter.finish();
        let fixed = if again.trim().is_empty() {
            streamed.to_string()
        } else {
            again
        };
        tracing::info!(
            "heard again in {} ms: {}",
            started.elapsed().as_millis(),
            if fixed == streamed {
                "nothing to fix"
            } else {
                "words put right"
            }
        );
        Some(fixed)
    }

    /// How the dictation `text`, which `started` then in `front`, is
    /// typed after the one `before` it, if the two are one sentence:
    /// heard as one stretch, its words filtered with `vocabulary`, the
    /// full stop that ended the first is taken back and the second typed
    /// without its capital (`fix::join`). Only if it started within
    /// `JOINS` of the first's end, in the same window, and no key was
    /// pressed or click made since the first was typed, so that still
    /// ends at the cursor.
    fn join(
        &mut self,
        before: &Last,
        text: &str,
        started: Instant,
        front: Option<i64>,
        vocabulary: &Vocabulary,
    ) -> Option<fix::Join> {
        let soon = started.saturating_duration_since(before.ended) <= JOINS;
        if !soon || !self.output.erases() || before.front != front {
            return None;
        }
        if !self.untouched(before.touches) {
            return None;
        }
        let started = Instant::now();
        let (heard, then) = match self.engine.rejoin() {
            Ok(heard) => heard?,
            Err(e) => {
                tracing::warn!("hearing two dictations as one failed: {e:#}");
                return None;
            }
        };
        let mut filter = TextFilter::new(vocabulary);
        let heard = filter.push(&heard) + &filter.flush();
        let then = filter.push(&then) + &filter.finish();
        let join = fix::join(&before.text, text, &heard, &then);
        tracing::info!(
            "heard after the dictation before in {} ms: {}",
            started.elapsed().as_millis(),
            if join.is_some() {
                "one sentence"
            } else {
                "nothing to join"
            }
        );
        join
    }

    /// Whether keys and clicks are counted, and none was pressed or made
    /// since `touches` were.
    fn untouched(&self, touches: u64) -> bool {
        self.touched
            .as_ref()
            .is_some_and(|touched| touched.load(Ordering::SeqCst) == touches)
    }

    /// Drop the dictation: none of it was typed, and none is.
    fn cancel(&mut self) {
        // One in its tail was stopped: only Esc before the key that stopped
        // it comes up, where what it types would wait for that, drops it.
        if self.ending() && self.may_type() {
            return;
        }
        let recording = self.current.as_ref().is_some_and(|d| d.stopped.is_none());
        if let Some(mut d) = self.current.take() {
            d.recording.cancel();
            self.engine.reset();
            // Played at the key already, for one stopped; none for a turn
            // of live mode.
            let cue = self.config.sounds && d.announced && d.stopped.is_none() && !d.live;
            turn_up(d.lowered.take(), cue.then(|| self.play.clone()));
            tracing::info!("dictation cancelled");
            if d.broke && d.client.is_none() {
                self.notice(Why::Recogniser, false);
            }
            self.shown("");
            // The next goes on from no sentence.
            self.forget();
        }
        // The one a press ended in its tail was stopped, not cancelled:
        // what it left waiting goes as this key comes up.
        if !recording {
            self.waiting = None;
        }
    }

    /// Note what the dictation has heard so far, as it would be typed,
    /// with what the filter still holds, for a client of `words` to show:
    /// while one listens, once it has heard speech.
    fn show(&self) {
        let Some(d) = self.current.as_ref() else {
            return;
        };
        if self.words.listened() && d.tail.spoken() {
            let shown = d.said.clone() + &d.filter.held();
            self.words.heard(shown.trim(), false);
        }
    }

    /// Note that the dictation ended with `said`, what was typed or sent,
    /// put right where it was heard again: nothing, where it was
    /// cancelled or heard no speech.
    fn shown(&self, said: &str) {
        if self.words.listened() {
            self.words.heard(said.trim(), true);
        }
    }

    /// Send its client what the dictation has heard since it last did,
    /// once it has heard speech. A client that takes no more ends the
    /// dictation, as Esc does.
    fn send(&mut self) {
        let Some(d) = self.current.as_mut() else {
            return;
        };
        let Some((_, client)) = d.client.as_mut() else {
            return;
        };
        if d.sent == d.said.len() || !d.tail.spoken() {
            return;
        }
        let sent = client.type_text(&d.said[d.sent..]);
        d.sent = d.said.len();
        if let Err(e) = sent {
            tracing::info!("the client took no more: {e:#}");
            let action = self.trigger.on(Input::Escape);
            self.act(action);
        }
    }

    /// Take back the `erase` characters before the cursor and type `text`
    /// there, in the window `front`, where the dictation began, then press
    /// Return if `send`; whether it was typed, all of it. Another window
    /// in front by then is passed over: `front` is brought back for it, and
    /// the other given the front back after, so the borrow is brief.
    /// Where it typed nothing, the window says why.
    fn type_at(&mut self, front: Option<i64>, erase: usize, text: &str, send: bool) -> bool {
        // Before any window is raised: the rest of a password being typed
        // would go to that instead.
        let other = if self.output.secure() {
            None
        } else {
            self.bring_back(front)
        };
        let typed = self.type_here(front, erase, text);
        let sent = typed.is_ok() && (!send || self.send_here(front));
        if let Some(other) = other {
            std::thread::sleep(LAND);
            if self.output.raise(other) {
                tracing::info!("gave the front back to the window before it");
            }
        }
        if let Err(why) = typed {
            // Kept, as every dictation that ends with words is.
            self.notice(why, self.config.history);
        }
        sent
    }

    /// Bring `front`, the window a dictation began in, back to the front
    /// if another has come there, waiting `BRING` at most for it: the
    /// other, to give the front back to, once `front` was asked to come.
    fn bring_back(&self, front: Option<i64>) -> Option<i64> {
        let (Some(then), Some(now)) = (front, self.output.front()) else {
            return None;
        };
        if then == now {
            return None;
        }
        let asked = Instant::now();
        if !self.output.raise(then) {
            tracing::info!("the window it began in cannot be brought back");
            return None;
        }
        while self.output.front() != Some(then) && asked.elapsed() < BRING {
            std::thread::sleep(Duration::from_millis(10));
        }
        if self.output.front() == Some(then) {
            tracing::info!(
                "brought the window it began in back to the front in {} ms",
                asked.elapsed().as_millis()
            );
        }
        Some(now)
    }

    /// Press Return in `front`, while it is in front: live mode sends each
    /// turn so. Whether it was.
    fn send_here(&mut self, front: Option<i64>) -> bool {
        if let Err((_, why)) = guard(self.output.as_ref(), front) {
            tracing::info!("not sending: {why}");
            return false;
        }
        match self.output.enter() {
            Ok(()) => {
                tracing::info!("a live turn sent");
                true
            }
            Err(e) => {
                tracing::warn!("sending failed: {e:#}");
                false
            }
        }
    }

    /// `type_at`, once `front` is in front, if it came; or why not.
    fn type_here(&mut self, front: Option<i64>, erase: usize, text: &str) -> Result<(), Why> {
        if let Err((why, said)) = guard(self.output.as_ref(), front) {
            tracing::info!("not typing: {said}");
            return Err(why);
        }
        let started = Instant::now();
        let output = &mut self.output;
        let taken = if erase > 0 {
            output.erase(erase)
        } else {
            Ok(())
        };
        match taken.and_then(|()| output.type_text(text)) {
            Ok(()) => {
                tracing::info!("typed in {} ms", started.elapsed().as_millis());
                Ok(())
            }
            Err(e) => {
                tracing::warn!("typing failed: {e:#}");
                Err(Why::Typing)
            }
        }
    }

    /// The keys and clicks counted so far, if any are.
    fn touches(&self) -> u64 {
        self.touched
            .as_ref()
            .map_or(0, |touched| touched.load(Ordering::SeqCst))
    }

    /// Keep a finished dictation's words, typed or not.
    fn remember(&self, said: &str) {
        if !self.config.history || said.trim().is_empty() {
            return;
        }
        if let Err(e) = history::add(&self.files.history, said.trim()) {
            tracing::warn!("could not keep the dictation: {e:#}");
        }
    }

    fn fail(&mut self, error: String) {
        tracing::warn!("{error}");
        self.status.lock().unwrap().last_error = Some(error);
    }

    /// Says `why` nothing came of the dictation just ended, or of the
    /// key, for the window to show until the next starts, and that its
    /// words were `kept` in history. Where secure input is to blame and
    /// lasts, it names who holds it.
    fn notice(&mut self, why: Why, kept: bool) {
        self.notices += 1;
        let n = self.notices;
        let held = matches!(why, Why::Secure | Why::Blocked)
            .then(|| self.secure.lasting())
            .flatten()
            .map(|held| held.words());
        self.status.lock().unwrap().notice = Some(Notice { n, why, kept, held });
        self.changed.tell();
    }
}

/// Why nothing may be typed now, if anything, and how the log says it.
fn guard(output: &dyn Output, front: Option<i64>) -> Result<(), (Why, &'static str)> {
    if output.secure() {
        return Err((Why::Secure, "secure input has the keyboard"));
    }
    // Where the system never says what is in front (Wayland), there is
    // nothing to compare; where it did at the start and cannot now, stop.
    match (front, output.front()) {
        (Some(then), Some(now)) if then != now => {
            Err((Why::Window, "another window came to the front"))
        }
        (Some(_), None) => Err((Why::Window, "the window in front cannot be told")),
        _ => Ok(()),
    }
}

/// Turn the speakers back up, if they were turned down, and then play the
/// stop sound through `cue`, if given, so it is heard whole.
fn turn_up(lowered: Option<Lowered>, cue: Option<Player>) {
    let then = move || {
        if let Some(play) = cue {
            play(Cue::Stop);
        }
    };
    match lowered {
        Some(lowered) => lowered.raise(then),
        None => then(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::config::Language;
    use crate::learn::{Extract, Learner};
    use crate::secure::{Held, Secure};
    use crate::terminal::{Sent, Terminal};
    use crate::trigger::HOLD;
    use crate::turn;
    use anyhow::Context;
    use anyhow::Result;
    use common::words::Words;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{Sender, channel};

    /// Hears a fixed script: each push returns the next piece.
    pub(crate) struct Script(pub(crate) Vec<&'static str>);

    impl Recognizer for Script {
        fn name(&self) -> &'static str {
            "script"
        }
        fn reset(&mut self) {}
        fn push(&mut self, _samples: &[f32]) -> Result<String> {
            Ok(if self.0.is_empty() {
                String::new()
            } else {
                self.0.remove(0).to_string()
            })
        }
        fn finish(&mut self) -> Result<String> {
            Ok(std::mem::take(&mut self.0).concat())
        }
    }

    /// Records a word, then silence.
    pub(crate) struct Silence;
    impl Capturer for Silence {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            Ok(Box::new(Quiet::default()))
        }
    }
    /// A word, then silence: speech heard, none running into the tail.
    #[derive(Default)]
    struct Quiet {
        said: bool,
    }
    impl Recorded for Quiet {
        fn take_new(&mut self) -> Result<Vec<f32>> {
            Ok(take(&mut self.said))
        }
        /// The word, if it was never taken.
        fn stop(self: Box<Self>) -> Result<Vec<f32>> {
            Ok(if self.said { Vec::new() } else { word() })
        }
        fn cancel(self: Box<Self>) {}
    }

    /// A word, as a microphone records one, 180 ms: the room, 100 ms of
    /// speech, and the room again, so it runs into no tail.
    fn word() -> Vec<f32> {
        use crate::audio::speech::tests::noise;
        let mut seed = 1;
        let mut audio = noise(20, -60.0, &mut seed);
        audio.extend(noise(100, -20.0, &mut seed));
        audio.extend(noise(60, -60.0, &mut seed));
        audio
    }

    /// A take of a recording that says a word first, unless it has `said`
    /// it, then silence.
    fn take(said: &mut bool) -> Vec<f32> {
        if std::mem::replace(said, true) {
            vec![0.0; 160]
        } else {
            word()
        }
    }

    #[derive(Clone, Default)]
    pub(crate) struct Typed {
        pub(crate) text: Arc<Mutex<String>>,
        front: Arc<Mutex<Option<i64>>>,
        /// The window in front with callbox's own passed over, where that
        /// is not the one in front.
        other: Arc<Mutex<Option<i64>>>,
        /// The folder the app in front works in.
        folder: Arc<Mutex<Option<PathBuf>>>,
        /// The windows on screen, front to back, each with its app's
        /// executable and the folder it works in.
        apps: Arc<Mutex<Vec<App>>>,
        /// The windows closed since.
        closed: Arc<Mutex<Vec<i64>>>,
        /// Types past a held key, as macOS does.
        past_held: bool,
        /// Characters taken back.
        erased: Arc<AtomicUsize>,
        /// The windows still there to be brought to the front.
        windows: Arc<Mutex<Vec<i64>>>,
        /// A window asked to the front stays behind.
        stays: Arc<AtomicBool>,
        /// Each window asked to the front, in turn.
        raised: Arc<Mutex<Vec<i64>>>,
        /// A password field has the keyboard.
        password: Arc<AtomicBool>,
        /// The window whose password field has it while that is in front.
        password_in: Arc<Mutex<Option<i64>>>,
        /// The window in front as each text and Return went in.
        typed_in: Arc<Mutex<Vec<Option<i64>>>>,
        /// Typing fails.
        fails: Arc<AtomicBool>,
        /// A terminal that takes words without the keyboard, in every
        /// window, if any is.
        straight: Option<Straight>,
    }

    /// Takes words as Herdr does, turns of live mode alone and in its own
    /// time, or as Rex does.
    #[derive(Clone, Default)]
    struct Straight {
        herdr: bool,
        /// How each sending ends, then as sent.
        ends: Arc<Mutex<Vec<Sent>>>,
        /// What was sent, with how much was taken back for it and whether
        /// Return was pressed.
        got: Arc<Mutex<Vec<(usize, String, bool)>>>,
        /// A draft is being written there: what is sent waits.
        draft: Arc<AtomicBool>,
    }
    impl Straight {
        fn got(&self) -> Vec<(usize, String, bool)> {
            self.got.lock().unwrap().clone()
        }
    }
    impl Terminal for Straight {
        fn waits(&self) -> bool {
            self.herdr
        }
        fn send(self: Box<Self>, erase: usize, text: &str, enter: bool) -> Sent {
            while self.draft.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            let mut ends = self.ends.lock().unwrap();
            let sent = if ends.is_empty() {
                Sent::Yes
            } else {
                ends.remove(0)
            };
            if sent == Sent::Yes {
                let got = (erase, text.to_string(), enter);
                self.got.lock().unwrap().push(got);
            }
            sent
        }
    }

    /// A window, its app's executable and the folder it works in.
    type App = (i64, &'static str, Option<PathBuf>);

    impl Typed {
        /// `window` closes, and `next` comes to the front.
        fn close(&self, window: i64, next: i64) {
            self.closed.lock().unwrap().push(window);
            self.windows.lock().unwrap().retain(|&w| w != window);
            self.apps.lock().unwrap().retain(|app| app.0 != window);
            *self.front.lock().unwrap() = Some(next);
        }

        /// `apps` are on screen, front to back, the first in front.
        fn show(&self, apps: &[(i64, &'static str)]) {
            *self.front.lock().unwrap() = apps.first().map(|app| app.0);
            *self.windows.lock().unwrap() = apps.iter().map(|app| app.0).collect();
            *self.apps.lock().unwrap() = apps.iter().map(|&(w, app)| (w, app, None)).collect();
        }
    }

    impl Output for Typed {
        fn front(&self) -> Option<i64> {
            *self.front.lock().unwrap()
        }
        fn raise(&self, window: i64) -> bool {
            self.raised.lock().unwrap().push(window);
            if !self.windows.lock().unwrap().contains(&window) {
                return false;
            }
            if !self.stays.load(Ordering::SeqCst) {
                *self.front.lock().unwrap() = Some(window);
            }
            true
        }
        fn front_other(&self) -> Option<i64> {
            self.other.lock().unwrap().or_else(|| self.front())
        }
        fn folder(&self) -> Option<PathBuf> {
            self.folder.lock().unwrap().clone()
        }
        fn folder_of(&self, window: i64) -> Option<PathBuf> {
            let apps = self.apps.lock().unwrap();
            match apps.iter().find(|app| app.0 == window) {
                Some((_, _, folder)) => folder.clone(),
                None => self.folder(),
            }
        }
        fn of_app(&self, window: i64, names: &[String]) -> bool {
            let apps = self.apps.lock().unwrap();
            let app = apps.iter().find(|app| app.0 == window);
            app.is_some_and(|(_, app, _)| crate::output::named(app.as_ref(), names))
        }
        fn front_of(&self, names: &[String]) -> Option<i64> {
            let apps = self.apps.lock().unwrap().clone();
            apps.iter()
                .map(|app| app.0)
                .find(|&window| self.of_app(window, names))
        }
        fn gone(&self, window: i64) -> bool {
            self.closed.lock().unwrap().contains(&window)
        }
        fn terminal(&self, _window: i64, live: bool) -> Option<Box<dyn Terminal>> {
            let straight = self.straight.clone().filter(|s| live || !s.herdr)?;
            Some(Box::new(straight))
        }
        fn secure(&self) -> bool {
            let window = *self.password_in.lock().unwrap();
            self.password.load(Ordering::SeqCst) || (window.is_some() && window == self.front())
        }
        fn type_text(&mut self, text: &str) -> Result<()> {
            if self.fails.load(Ordering::SeqCst) {
                anyhow::bail!("the keyboard is gone");
            }
            self.typed_in.lock().unwrap().push(self.front());
            self.text.lock().unwrap().push_str(text);
            Ok(())
        }
        fn ignores_held_keys(&self) -> bool {
            self.past_held
        }
        fn erases(&self) -> bool {
            true
        }
        fn erase(&mut self, chars: usize) -> Result<()> {
            let mut text = self.text.lock().unwrap();
            for _ in 0..chars {
                text.pop().context("nothing to erase")?;
            }
            self.erased.fetch_add(chars, Ordering::SeqCst);
            Ok(())
        }
        /// Return, as a line's end.
        fn enter(&mut self) -> Result<()> {
            self.typed_in.lock().unwrap().push(self.front());
            self.text.lock().unwrap().push('\n');
            Ok(())
        }
    }

    fn past_held() -> Typed {
        Typed {
            past_held: true,
            ..Typed::default()
        }
    }

    fn session(script: Vec<&'static str>, typed: &Typed) -> Session {
        with_config(
            script,
            typed,
            Config {
                sounds: false,
                history: false,
                ..Config::default()
            },
        )
    }

    fn with_config(script: Vec<&'static str>, typed: &Typed, config: Config) -> Session {
        with_capturer(script, typed, config, Box::new(Silence))
    }

    fn with_capturer(
        script: Vec<&'static str>,
        typed: &Typed,
        config: Config,
        capturer: Box<dyn Capturer>,
    ) -> Session {
        Session::new(
            config,
            Files {
                vocabulary: PathBuf::from("/nonexistent/vocabulary.txt"),
                config: PathBuf::from("/nonexistent/config.toml"),
                history: PathBuf::from("/nonexistent/history.txt"),
            },
            Box::new(Script(script)),
            capturer,
            Box::new(typed.clone()),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Status::default())),
        )
    }

    /// Records in silence, and keeps how far the speakers are turned down,
    /// and how far they were as the microphone opened.
    #[derive(Clone, Default)]
    struct Speakers(Arc<Mutex<Option<f32>>>, Arc<Mutex<Option<Option<f32>>>>);
    impl Speakers {
        /// How far down they are turned, if they are.
        fn lowered(&self) -> Option<f32> {
            *self.0.lock().unwrap()
        }

        /// How far down they were as the microphone opened, once it has.
        fn lowered_as_recording(&self) -> Option<Option<f32>> {
            *self.1.lock().unwrap()
        }
    }
    impl Capturer for Speakers {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            *self.1.lock().unwrap() = Some(self.lowered());
            Ok(Box::new(Quiet::default()))
        }
        fn lower(&self, to: f32) -> Lowered {
            *self.0.lock().unwrap() = Some(to);
            let level = self.0.clone();
            Lowered::new(move |then| {
                *level.lock().unwrap() = None;
                if let Some(then) = then {
                    then();
                }
            })
        }
    }

    fn lowering(speakers: &Speakers, volume: u32) -> Session {
        let config = Config {
            sounds: false,
            history: false,
            background: crate::config::Background { volume },
            ..Config::default()
        };
        with_capturer(
            vec![],
            &Typed::default(),
            config,
            Box::new(speakers.clone()),
        )
    }

    fn press(s: &mut Session, held: Duration) {
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.key(KeyEvent::Up, t + held);
    }

    /// Records a word, then silence, and keeps whether the start sound had
    /// played as the microphone opened.
    #[derive(Clone, Default)]
    struct Sounded(Arc<AtomicBool>, Arc<Mutex<Option<bool>>>);
    impl Capturer for Sounded {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            *self.1.lock().unwrap() = Some(self.0.load(Ordering::SeqCst));
            Ok(Box::new(Quiet::default()))
        }
    }

    /// Whether the start sound had played as the microphone opened, in a
    /// session with sounds on that plays them `first` or after.
    fn sounded_as_opened(first: bool) -> Option<bool> {
        let sounded = Sounded::default();
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        let mut s = with_capturer(vec![], &Typed::default(), config, Box::new(sounded.clone()));
        // Past `new`, which would write the sounds to the cache.
        s.config.sounds = true;
        let played = sounded.0.clone();
        s.play = Arc::new(move |cue| {
            if matches!(cue, Cue::Start) {
                played.store(true, Ordering::SeqCst);
            }
        });
        s.sound_first = first;
        s.key(KeyEvent::Down, Instant::now());
        assert!(sounded.0.load(Ordering::SeqCst), "no start sound");
        *sounded.1.lock().unwrap()
    }

    /// On a Mac the start sound plays as the microphone opens, which waits
    /// for the device; on Linux the microphone opens first, so a virtual
    /// machine's host starts it before the sound's speakers.
    #[test]
    fn the_start_sound_goes_first_on_a_mac_and_the_microphone_on_linux() {
        assert!(sound_first(Os::Mac));
        assert!(sound_first(Os::Windows));
        assert!(!sound_first(Os::Linux));
        assert_eq!(sounded_as_opened(true), Some(true));
        assert_eq!(sounded_as_opened(false), Some(false));
    }

    /// Hears a fixed script, and keeps the terms of the vocabulary each
    /// dictation was to be heard with, in their order.
    struct Biased(Script, Arc<Mutex<Vec<String>>>);
    impl Recognizer for Biased {
        fn name(&self) -> &'static str {
            "biased"
        }
        fn reset(&mut self) {}
        fn bias(&mut self, vocabulary: &Vocabulary) {
            *self.1.lock().unwrap() = vocabulary.terms().to_vec();
        }
        fn push(&mut self, samples: &[f32]) -> Result<String> {
            self.0.push(samples)
        }
        fn finish(&mut self) -> Result<String> {
            self.0.finish()
        }
    }

    /// What a dictation of `heard` types with the app in front working in
    /// `folder`, and the terms it was heard with: the user's vocabulary
    /// lists Herdr, heard as "herder", and Kokoro, heard as "cocoa", and
    /// the config file is `config`.
    fn dictated_in(
        folder: Option<&std::path::Path>,
        config: &str,
        heard: &'static str,
    ) -> (String, Vec<String>) {
        dictated_learning(folder, config, heard, false, None, Spoken::default())
    }

    /// As `dictated_in`, with learning a project's vocabulary from its
    /// docs `on` or off, by `learner`, and `spoken` the terms agents said.
    fn dictated_learning(
        folder: Option<&std::path::Path>,
        config: &str,
        heard: &'static str,
        on: bool,
        learner: Option<Learner>,
        spoken: Spoken,
    ) -> (String, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            vocabulary: dir.path().join("vocabulary.txt"),
            config: dir.path().join("config.toml"),
            history: dir.path().join("history.txt"),
        };
        std::fs::write(&files.vocabulary, "Herdr: herder\nKokoro: cocoa\n").unwrap();
        std::fs::write(&files.config, config).unwrap();
        let typed = past_held();
        *typed.folder.lock().unwrap() = folder.map(PathBuf::from);
        let terms = Arc::new(Mutex::new(Vec::new()));
        let mut s = Session::new(
            Config {
                sounds: false,
                history: false,
                learn_vocabulary: on,
                builtin_vocabulary: false,
                ..Config::default()
            },
            files,
            Box::new(Biased(Script(vec![heard]), terms.clone())),
            Box::new(Silence),
            Box::new(typed.clone()),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Status::default())),
        )
        .hearing(spoken);
        if let Some(learner) = learner {
            s = s.learning(learner);
        }
        press(&mut s, Duration::from_millis(100));
        s.tick();
        press(&mut s, Duration::from_millis(80));
        past_the_tail(&mut s);
        let terms = terms.lock().unwrap().clone();
        (typed_now(&typed), terms)
    }

    /// The config file's entry for `dir`, whose vocabulary says "herder"
    /// is Herta and lists Gülsu, with a sound.
    fn project(dir: &std::path::Path) -> String {
        format!(
            "[dictation]\nsounds = false\n\n[projects.{:?}]\nvoice = \"eve\"\nvocabulary = [\"Herta: herder\", \"Gülsu: ~girls\"]\n",
            dir.to_str().unwrap()
        )
    }

    /// In a project's folder, a dictation is heard with the project's
    /// vocabulary before the user's: its way of hearing a word stands,
    /// its terms come first, and a sound is the recogniser's alone.
    #[test]
    fn a_dictation_in_a_project_is_heard_with_its_vocabulary_first() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        std::fs::create_dir_all(app.join("src")).unwrap();
        let heard = "ask herder about cocoa and the girls ";
        let (typed, terms) = dictated_in(Some(&app.join("src")), &project(&app), heard);
        assert_eq!(typed, "ask Herta about Kokoro and the girls ");
        assert_eq!(terms, ["Herta", "Gülsu", "Herdr", "Kokoro"]);
    }

    /// With learning on, a dictation in a repository is heard with what
    /// its docs taught, and its name, after its entry's terms and before
    /// the user's, read from what was learned last: the model is never
    /// waited on. A term either lists is theirs, with its ways of being
    /// heard.
    #[test]
    fn a_dictation_in_a_project_is_heard_with_what_its_docs_taught() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("isbnio");
        std::fs::create_dir_all(app.join(".git")).unwrap();
        std::fs::create_dir_all(app.join("src")).unwrap();
        std::fs::write(app.join("README.md"), "# isbn.io").unwrap();
        let cache = root.path().join("cache");
        let asked = Arc::new(AtomicUsize::new(0));
        let counted = asked.clone();
        let extract: Extract = Arc::new(move |_: &[PathBuf]| {
            counted.fetch_add(1, Ordering::SeqCst);
            Some(vec!["Zanzibar".into(), "Kokoro".into(), "Herta".into()])
        });
        // Learned once, as an earlier dictation would have had it.
        let learning = Learner::new(cache.clone(), extract.clone()).learned(&app);
        learning.unwrap().learning.unwrap().join().unwrap();
        let heard = "ask herder about cocoa ";
        let dictated = |on| {
            let learner = Learner::new(cache.clone(), extract.clone());
            dictated_learning(
                Some(&app.join("src")),
                &project(&app),
                heard,
                on,
                Some(learner),
                Spoken::default(),
            )
        };
        let (typed, terms) = dictated(true);
        assert_eq!(typed, "ask Herta about Kokoro ");
        assert_eq!(
            terms,
            ["Herta", "Gülsu", "isbnio", "Zanzibar", "Herdr", "Kokoro"]
        );
        assert_eq!(asked.load(Ordering::SeqCst), 1, "learned already");
        // Off, as it is unless turned on: none of it.
        let (_, terms) = dictated(false);
        assert_eq!(terms, ["Herta", "Gülsu", "Herdr", "Kokoro"]);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    /// A dictation is heard with the terms agents said lately, after the
    /// project's and before the user's, each once, and none replaces a word
    /// outright: "hetzner" stays as heard unless the audio says otherwise.
    #[test]
    fn a_dictation_is_heard_with_the_terms_an_agent_said() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        let spoken = Spoken::default();
        spoken.said("I moved it to Hetzner, and asked Herdr about Gülsu.");
        let heard = "is hetzner up ";
        let (typed, terms) =
            dictated_learning(Some(&app), &project(&app), heard, false, None, spoken);
        assert_eq!(typed, "is hetzner up ");
        assert_eq!(terms, ["Herta", "Gülsu", "Hetzner", "Herdr", "Kokoro"]);
        let (_, terms) = dictated_learning(None, "", heard, false, None, Spoken::default());
        assert_eq!(terms, ["Herdr", "Kokoro"]);
    }

    /// The built-in terms are heard after the user's and those agents
    /// said, and are none once turned off.
    #[test]
    fn a_dictation_is_heard_with_the_built_in_terms_last() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            vocabulary: dir.path().join("vocabulary.txt"),
            config: dir.path().join("config.toml"),
            history: dir.path().join("history.txt"),
        };
        std::fs::write(&files.vocabulary, "Herdr: herder\n").unwrap();
        let spoken = Spoken::default();
        spoken.said("I moved it to Scaleway.");
        let mut s = Session::new(
            Config::default(),
            files,
            Box::new(Script(vec![])),
            Box::new(Silence),
            Box::new(past_held()),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Status::default())),
        )
        .hearing(spoken);
        let with = s.vocabulary(None);
        assert_eq!(with.terms()[..2], ["Scaleway", "Herdr"]);
        let built_in = Vocabulary::default().and_built_in(builtin::TERMS);
        assert_eq!(with.terms()[2..], *built_in.terms());
        s.config.builtin_vocabulary = false;
        assert_eq!(s.vocabulary(None).terms(), ["Scaleway", "Herdr"]);
    }

    /// Anywhere else, and where the folder in front cannot be told, the
    /// user's vocabulary alone, as before there were projects.
    #[test]
    fn a_dictation_outside_every_project_is_heard_with_the_user_s_vocabulary() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        let other = root.path().join("other");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let heard = "ask herder about cocoa ";
        let user = (
            "ask Herdr about Kokoro ".to_string(),
            vec!["Herdr".to_string(), "Kokoro".into()],
        );
        assert_eq!(dictated_in(Some(&other), &project(&app), heard), user);
        assert_eq!(dictated_in(None, &project(&app), heard), user);
        // Nor does a config file that cannot be read get in the way.
        assert_eq!(dictated_in(Some(&app), "projects = [", heard), user);
        assert_eq!(dictated_in(Some(&app), "", heard), user);
    }

    #[test]
    fn a_held_dictation_types_nothing_until_it_ends() {
        let typed = past_held();
        let mut s = session(vec!["Hello ", "world "], &typed);
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        std::thread::sleep(ANNOUNCE);
        s.tick();
        s.tick();
        assert_eq!(typed_now(&typed), "", "typed while it records");
        s.key(KeyEvent::Up, t + Duration::from_secs(2));
        assert_eq!(typed_now(&typed), "", "typed in its tail");
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "Hello world ");
    }

    #[test]
    fn a_tapped_dictation_types_nothing_until_it_ends() {
        let typed = past_held();
        let mut s = session(vec!["Hello ", "world "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        assert_eq!(typed_now(&typed), "", "typed while it records");
        press(&mut s, Duration::from_millis(80));
        assert_eq!(typed_now(&typed), "", "typed in its tail");
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "Hello world ");
    }

    /// Where the key would reach the typing, a dictation whose tail ends
    /// with the press that stopped it still down waits for it to come up.
    #[test]
    fn a_dictation_waits_for_the_key_to_come_up_where_it_would_reach_the_typing() {
        let typed = Typed::default();
        let mut s = session(vec!["Hello ", "world "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        past_the_tail(&mut s);
        assert!(s.current.is_none(), "still in its tail");
        assert_eq!(typed_now(&typed), "", "typed with the key down");
        assert!(s.recording.load(Ordering::SeqCst), "Esc is dictation's");
        s.key(KeyEvent::Up, t + Duration::from_millis(80));
        assert_eq!(typed_now(&typed), "Hello world ");
        assert!(!s.recording.load(Ordering::SeqCst));
    }

    /// As if the recogniser last gave text `gap` ago.
    fn quiet_for(s: &mut Session, gap: Duration) {
        s.current.as_mut().unwrap().last_speech = Instant::now() - gap;
    }

    fn english() -> Duration {
        engine::step(Language::English)
    }

    fn stopped(s: &Session) -> bool {
        s.current.as_ref().is_some_and(|d| d.stopped.is_some())
    }

    /// A tapped dictation walked away from, or whose pause a noise hides
    /// from the audio, stops after 20 s without a word.
    #[test]
    fn a_tapped_dictation_stops_after_20_s_without_a_word() {
        let typed = Typed::default();
        let mut s = session(vec!["Hello world ", "", "", ""], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        quiet_for(&mut s, SILENT - Duration::from_secs(1));
        s.tick();
        assert!(!stopped(&s), "stopped within 20 s without a word");
        quiet_for(&mut s, SILENT + Duration::from_secs(1));
        s.tick();
        assert!(stopped(&s), "still on 20 s without a word");
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "Hello world ");
    }

    /// A client says when it is done: its dictation stops after 2 minutes
    /// without a word, as a tapped one did before it ended itself.
    #[test]
    fn a_client_dictation_stops_after_2_minutes_without_a_word() {
        let mut s = session(vec!["Hello world. ", "", "", ""], &Typed::default());
        let client = Typed::default();
        assert_eq!(s.hear(Box::new(client.clone()), 1), Ok(()));
        s.tick();
        quiet_for(&mut s, QUIET - Duration::from_secs(1));
        s.tick();
        assert!(!stopped(&s), "stopped within 2 minutes without a word");
        quiet_for(&mut s, QUIET + Duration::from_secs(1));
        s.tick();
        assert!(stopped(&s), "still on 2 minutes without a word");
    }

    /// Records a word, then the room, 80 ms a take, as a microphone does.
    struct Talk;
    impl Capturer for Talk {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            Ok(Box::new(Talking {
                said: false,
                seed: 9,
            }))
        }
    }
    struct Talking {
        said: bool,
        seed: u32,
    }
    impl Recorded for Talking {
        fn take_new(&mut self) -> Result<Vec<f32>> {
            use crate::audio::speech::tests::noise;
            Ok(if std::mem::replace(&mut self.said, true) {
                noise(80, -60.0, &mut self.seed)
            } else {
                word()
            })
        }
        fn stop(self: Box<Self>) -> Result<Vec<f32>> {
            Ok(Vec::new())
        }
        fn cancel(self: Box<Self>) {}
    }

    /// Hears a fixed script, and holds `held` back for audio after it, as
    /// the recogniser holds a pause's last words: once the script is
    /// heard, a step's 12 pushes more give them, as the end and a look
    /// before then do.
    struct Withholds {
        script: Script,
        held: &'static str,
        waited: usize,
    }
    impl Withholds {
        fn held(&self) -> &'static str {
            if self.waited < 12 { self.held } else { "" }
        }
    }
    impl Recognizer for Withholds {
        fn name(&self) -> &'static str {
            "withholds"
        }
        fn reset(&mut self) {}
        fn push(&mut self, samples: &[f32]) -> Result<String> {
            if !self.script.0.is_empty() {
                return self.script.push(samples);
            }
            self.waited += 1;
            Ok(if self.waited == 12 { self.held } else { "" }.to_string())
        }
        fn finish(&mut self) -> Result<String> {
            Ok(self.script.finish()? + self.held())
        }
        fn peek(&mut self) -> Result<Option<String>> {
            Ok(Some(self.held().to_string()))
        }
    }

    fn withholding(script: Vec<&'static str>, held: &'static str) -> Box<dyn Recognizer> {
        Box::new(Withholds {
            script: Script(script),
            held,
            waited: 0,
        })
    }

    /// A session that records a word then the room, heard by `engine`.
    fn talking(engine: Box<dyn Recognizer>, typed: &Typed) -> Session {
        Session::new(
            Config {
                sounds: false,
                history: false,
                ..Config::default()
            },
            Files {
                vocabulary: PathBuf::from("/nonexistent/vocabulary.txt"),
                config: PathBuf::from("/nonexistent/config.toml"),
                history: PathBuf::from("/nonexistent/history.txt"),
            },
            engine,
            Box::new(Talk),
            Box::new(typed.clone()),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Status::default())),
        )
    }

    /// Ticks, 80 ms of audio each, until the dictation stops or `within`
    /// passes: how long into the pause after its word it stopped.
    fn ends_after(s: &mut Session, within: Duration) -> Option<Duration> {
        loop {
            s.tick();
            let d = s.current.as_ref()?;
            let (_, quiet) = d.tail.quiet()?;
            if d.stopped.is_some() {
                return Some(quiet);
            }
            if quiet > within {
                return None;
            }
        }
    }

    /// Tapped, said, and left for the pause to end it: how long into the
    /// pause it ended, within 10 s, and what it typed.
    fn tapped(engine: Box<dyn Recognizer>) -> (Option<Duration>, String) {
        tapped_judged(engine, None)
    }

    /// As `tapped`, with the voice heard as `finished` this likely.
    fn tapped_judged(
        engine: Box<dyn Recognizer>,
        finished: Option<f32>,
    ) -> (Option<Duration>, String) {
        let typed = past_held();
        let mut s = talking(engine, &typed);
        if let Some(finished) = finished {
            s = s.judging(Box::new(move |audio| {
                assert!(!audio.is_empty(), "judged on nothing");
                Some(finished)
            }));
        }
        press(&mut s, Duration::from_millis(100));
        let ended = ends_after(&mut s, Duration::from_secs(10));
        past_the_tail(&mut s);
        (ended, typed_now(&typed))
    }

    /// A finished thought ends a second into its pause where the voice
    /// sounds finished too, and is waited on where it doesn't.
    #[test]
    fn a_finished_thought_the_voice_doubts_is_waited_on() {
        let said = || withholding(vec!["Change the port"], " to 2255.");
        let (ended, _) = tapped_judged(said(), Some(0.9));
        assert!(at(ended, turn::FINISHED), "{ended:?}");
        let (ended, typed) = tapped_judged(said(), Some(0.2));
        assert!(at(ended, turn::DOUBTED), "{ended:?}");
        assert_eq!(typed, "Change the port to 2255. ");
    }

    /// Ended within a tick of `at`.
    fn at(ended: Option<Duration>, at: Duration) -> bool {
        ended.is_some_and(|ended| ended >= at && ended < at + Duration::from_millis(80))
    }

    /// A tapped dictation ends itself a second into the pause after a
    /// thought said as finished, the words still held back looked at.
    #[test]
    fn a_finished_thought_ends_a_tapped_dictation_a_second_into_the_pause() {
        let (ended, typed) = tapped(withholding(vec!["Change the port"], " to 2255."));
        assert!(at(ended, turn::FINISHED), "{ended:?}");
        assert_eq!(typed, "Change the port to 2255. ");
    }

    /// From a recogniser that cannot show what it holds back, the end is
    /// known once it has heard the pause out.
    #[test]
    fn without_a_look_a_finished_thought_ends_once_the_pause_is_heard_out() {
        let (ended, _) = tapped(Box::new(Script(vec!["Change the port to 2255. "])));
        let heard_out = turn::heard_out(engine::step(Config::default().language));
        assert!(at(ended, heard_out), "{ended:?}");
    }

    /// "I think we should..." is waited out: a thought still going.
    #[test]
    fn a_pause_mid_thought_is_waited_out_longer() {
        let (ended, typed) = tapped(withholding(vec!["I think we"], " should"));
        assert!(at(ended, turn::OPEN), "{ended:?}");
        assert_eq!(typed, "I think we should ");
        let (ended, _) = tapped(withholding(vec!["Look at the build first"], ","));
        assert!(at(ended, turn::OPEN), "{ended:?}");
    }

    #[test]
    fn a_thought_with_no_mark_ends_between() {
        let (ended, _) = tapped(withholding(vec!["Change the port"], ""));
        assert!(at(ended, turn::UNMARKED), "{ended:?}");
    }

    /// Held, a dictation ends only with the key, however long the pause
    /// after a finished thought.
    #[test]
    fn a_held_dictation_never_ends_itself() {
        let mut s = talking(withholding(vec!["Done"], "."), &past_held());
        s.key(KeyEvent::Down, Instant::now());
        assert_eq!(
            ends_after(&mut s, turn::OPEN + Duration::from_secs(1)),
            None
        );
        assert!(s.trigger.recording());
    }

    /// A client says when it is done, whatever the pause.
    #[test]
    fn a_client_dictation_never_ends_itself() {
        let mut s = talking(withholding(vec!["Done"], "."), &Typed::default());
        assert_eq!(s.hear(Box::new(Typed::default()), 1), Ok(()));
        assert_eq!(
            ends_after(&mut s, turn::OPEN + Duration::from_secs(1)),
            None
        );
        assert!(s.trigger.recording());
    }

    /// A microphone that plays what it is told to, 80 ms a take, and the
    /// room between; it counts the times it was opened and closed.
    #[derive(Clone, Default)]
    struct OpenMic {
        script: Arc<Mutex<std::collections::VecDeque<Vec<f32>>>>,
        opened: Arc<AtomicUsize>,
        closed: Arc<AtomicUsize>,
    }

    impl OpenMic {
        /// `ms` of the room, then `speech` of speech.
        fn then(&self, ms: usize, speech: usize) -> &OpenMic {
            use crate::audio::speech::tests::noise;
            let mut seed = ms as u32 + 7;
            let mut audio = noise(ms, -60.0, &mut seed);
            audio.extend(noise(speech, -20.0, &mut seed));
            let mut script = self.script.lock().unwrap();
            script.extend(audio.chunks(1280).map(<[f32]>::to_vec));
            self
        }

        /// `ms` of music or a room's chatter: 160 ms at -30 dBFS, 40 of
        /// the room, which rises over the floor as speech does.
        fn babble(&self, ms: usize) -> &OpenMic {
            use crate::audio::speech::tests::noise;
            let mut seed = ms as u32 + 11;
            let mut audio = Vec::new();
            while audio.len() < ms * 16 {
                audio.extend(noise(160, -30.0, &mut seed));
                audio.extend(noise(40, -60.0, &mut seed));
            }
            let mut script = self.script.lock().unwrap();
            script.extend(audio.chunks(1280).map(<[f32]>::to_vec));
            self
        }

        /// Takes left to play.
        fn left(&self) -> usize {
            self.script.lock().unwrap().len()
        }

        fn opened(&self) -> usize {
            self.opened.load(Ordering::SeqCst)
        }

        fn closed(&self) -> usize {
            self.closed.load(Ordering::SeqCst)
        }
    }

    impl Capturer for OpenMic {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            self.opened.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(self.clone()))
        }
    }

    impl Recorded for OpenMic {
        fn take_new(&mut self) -> Result<Vec<f32>> {
            use crate::audio::speech::tests::noise;
            let next = self.script.lock().unwrap().pop_front();
            Ok(next.unwrap_or_else(|| noise(80, -60.0, &mut 5)))
        }
        fn stop(self: Box<Self>) -> Result<Vec<f32>> {
            self.closed.fetch_add(1, Ordering::SeqCst);
            Ok(Vec::new())
        }
        fn cancel(self: Box<Self>) {
            self.closed.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Hears one phrase a turn: each, once, on the first push after the
    /// reset that starts its turn.
    struct Turns(Vec<&'static str>, bool);

    impl Recognizer for Turns {
        fn name(&self) -> &'static str {
            "turns"
        }
        fn reset(&mut self) {
            self.1 = true;
        }
        fn push(&mut self, _samples: &[f32]) -> Result<String> {
            if !std::mem::take(&mut self.1) || self.0.is_empty() {
                return Ok(String::new());
            }
            Ok(self.0.remove(0).to_string())
        }
        fn finish(&mut self) -> Result<String> {
            Ok(String::new())
        }
        fn peek(&mut self) -> Result<Option<String>> {
            Ok(Some(String::new()))
        }
    }

    /// What live mode is told of the system: whether say speaks, the
    /// output is in your ears, the screen is locked, and the microphone's
    /// voice detection hears a voice; and how many detections are on.
    #[derive(Clone, Default)]
    struct System {
        speaking: Arc<AtomicBool>,
        headphones: Arc<AtomicBool>,
        locked: Arc<AtomicBool>,
        voice: Arc<AtomicBool>,
        detecting: Arc<AtomicUsize>,
    }

    impl System {
        fn set(flag: &Arc<AtomicBool>, on: bool) {
            flag.store(on, Ordering::SeqCst);
        }

        fn detecting(&self) -> usize {
            self.detecting.load(Ordering::SeqCst)
        }
    }

    /// Voice detection, on until dropped.
    struct Detecting(Arc<AtomicUsize>);

    impl Drop for Detecting {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// A session on `room`, heard by `engine`, told of `system`, typing
    /// into `typed` in window 1, with say held through `say`.
    fn live(
        engine: Box<dyn Recognizer>,
        room: &OpenMic,
        typed: &Typed,
        system: &System,
        say: &Say,
    ) -> Session {
        *typed.front.lock().unwrap() = Some(1);
        let mut s = Session::new(
            Config {
                sounds: false,
                history: false,
                ..Config::default()
            },
            Files {
                vocabulary: PathBuf::from("/nonexistent/vocabulary.txt"),
                config: PathBuf::from("/nonexistent/config.toml"),
                history: PathBuf::from("/nonexistent/history.txt"),
            },
            engine,
            Box::new(room.clone()),
            Box::new(typed.clone()),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Status::default())),
        )
        .hushing(say.hush());
        let flag = |flag: &Arc<AtomicBool>| -> Box<dyn Fn() -> bool + Send> {
            let flag = flag.clone();
            Box::new(move || flag.load(Ordering::SeqCst))
        };
        s.speaking = flag(&system.speaking);
        s.headphones = flag(&system.headphones);
        s.locked = flag(&system.locked);
        let (voice, detecting) = (system.voice.clone(), system.detecting.clone());
        s.vad = Box::new(move || {
            detecting.fetch_add(1, Ordering::SeqCst);
            let on = Detecting(detecting.clone());
            let voice = voice.clone();
            Some(Box::new(move || {
                let _on = &on;
                voice.load(Ordering::SeqCst)
            }))
        });
        s
    }

    /// Live mode on or off, as the menu bar asks: what it answered.
    fn turn_live(s: &mut Session, on: Option<bool>) -> Result<bool, Refusal> {
        let (done, answer) = channel();
        assert!(s.handle(Event::Live { on, done }));
        answer.recv().unwrap()
    }

    /// Ticks, 80 ms of audio each, `n` times.
    fn ticks(s: &mut Session, n: usize) {
        for _ in 0..n {
            s.tick();
        }
    }

    /// Ticks until something is typed, at most `n` times: how many it took.
    fn until_typed(s: &mut Session, typed: &Typed, n: usize) -> Option<usize> {
        (1..=n).find(|_| {
            s.tick();
            !typed_now(typed).is_empty()
        })
    }

    fn is_live(s: &Session) -> bool {
        s.live.is_some() && s.status.lock().unwrap().live
    }

    /// A double tap turns live mode on, the first tap's microphone kept
    /// open, and Esc is live mode's; another double tap turns it off.
    #[test]
    fn a_double_tap_turns_live_mode_on_and_off() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        let mut s = live(
            Box::new(Turns(vec![], false)),
            &room,
            &typed,
            &System::default(),
            &say,
        );
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.key(KeyEvent::Up, t + Duration::from_millis(90));
        s.key(KeyEvent::Down, t + Duration::from_millis(250));
        s.key(KeyEvent::Up, t + Duration::from_millis(330));
        assert!(is_live(&s));
        assert!(s.current.is_none(), "the first tap's dictation goes on");
        assert_eq!((room.opened(), room.closed()), (1, 0));
        assert_eq!(say.held(), 0, "agents may speak between turns");
        assert!(s.recording.load(Ordering::SeqCst), "Esc is live mode's");
        assert!(!s.status.lock().unwrap().recording, "nothing is being said");
        ticks(&mut s, 3);
        let t = Instant::now();
        for (down, up) in [(0, 80), (200, 280)] {
            s.key(KeyEvent::Down, t + Duration::from_millis(down));
            s.key(KeyEvent::Up, t + Duration::from_millis(up));
        }
        assert!(!is_live(&s));
        assert_eq!(room.closed(), 1);
        assert!(!s.recording.load(Ordering::SeqCst));
        assert_eq!(typed_now(&typed), "");
    }

    /// A third tap on the heels of the double tap that left live mode
    /// starts no dictation.
    #[test]
    fn a_third_tap_after_leaving_live_mode_starts_no_dictation() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        let engine = Box::new(Turns(vec![], false));
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 3);
        let t = Instant::now();
        for (down, up) in [(0, 80), (200, 280), (420, 500)] {
            s.key(KeyEvent::Down, t + Duration::from_millis(down));
            s.key(KeyEvent::Up, t + Duration::from_millis(up));
        }
        assert!(!is_live(&s));
        assert!(s.current.is_none(), "the third tap started a dictation");
        assert!(!s.recording.load(Ordering::SeqCst));
        assert_eq!(room.opened(), 1);
    }

    /// Live mode chimes on and off, two notes where a dictation has one,
    /// however it is turned; with sounds off, it doesn't.
    #[test]
    fn live_mode_chimes_on_and_off() {
        for sounds in [true, false] {
            let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
            let engine = Box::new(Turns(vec![], false));
            let mut s = live(engine, &room, &typed, &System::default(), &say);
            // Past `new`, which would write the sounds to the cache.
            s.config.sounds = sounds;
            let cues = Arc::new(Mutex::new(Vec::new()));
            let played = cues.clone();
            s.play = Arc::new(move |cue| played.lock().unwrap().push(cue));
            turn_live(&mut s, Some(true)).unwrap();
            turn_live(&mut s, Some(false)).unwrap();
            for _ in 0..2 {
                let t = Instant::now();
                for (down, up) in [(0, 80), (200, 280)] {
                    s.key(KeyEvent::Down, t + Duration::from_millis(down));
                    s.key(KeyEvent::Up, t + Duration::from_millis(up));
                }
                ticks(&mut s, 3);
            }
            assert!(!is_live(&s));
            let want = match sounds {
                // The double tap's first is a tap, as yet, and live mode
                // rises from its note.
                true => vec![
                    Cue::LiveOn,
                    Cue::LiveOff,
                    Cue::Start,
                    Cue::LiveOnTap,
                    Cue::LiveOff,
                ],
                false => vec![],
            };
            assert_eq!(*cues.lock().unwrap(), want);
        }
    }

    /// How long a Mac's microphone takes to start, as `Slow`'s does.
    const OPENING: Duration = Duration::from_millis(400);

    /// A microphone that takes `opening` to start, as a Mac's does:
    /// `start` waits for it, `open` does not, and its recording hands over
    /// nothing until it has, then the room, or, if it `fails`, fails.
    #[derive(Clone, Default)]
    struct Slow {
        opening: Duration,
        fails: bool,
        /// Recordings asked of `start`, of `open`, and cancelled.
        started: Arc<AtomicUsize>,
        opened: Arc<AtomicUsize>,
        cancelled: Arc<AtomicUsize>,
    }

    impl Slow {
        fn new(opening: Duration, fails: bool) -> Slow {
            Slow {
                opening,
                fails,
                ..Slow::default()
            }
        }

        /// How many recordings were asked of `start` and of `open`.
        fn asked(&self) -> (usize, usize) {
            (
                self.started.load(Ordering::SeqCst),
                self.opened.load(Ordering::SeqCst),
            )
        }

        fn cancelled(&self) -> usize {
            self.cancelled.load(Ordering::SeqCst)
        }

        fn recording(&self, ready: Instant) -> Box<dyn Recorded> {
            Box::new(Starting {
                ready,
                fails: self.fails,
                cancelled: self.cancelled.clone(),
            })
        }
    }

    impl Capturer for Slow {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            self.started.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(self.opening);
            if self.fails {
                anyhow::bail!("no default input device");
            }
            Ok(self.recording(Instant::now()))
        }

        fn open(&self) -> Result<Box<dyn Recorded>> {
            self.opened.fetch_add(1, Ordering::SeqCst);
            Ok(self.recording(Instant::now() + self.opening))
        }
    }

    /// `Slow`'s recording, its device started at `ready`.
    struct Starting {
        ready: Instant,
        fails: bool,
        cancelled: Arc<AtomicUsize>,
    }

    impl Recorded for Starting {
        fn take_new(&mut self) -> Result<Vec<f32>> {
            use crate::audio::speech::tests::noise;
            if Instant::now() < self.ready {
                return Ok(Vec::new());
            }
            if self.fails {
                anyhow::bail!("the microphone did not open: no default input device");
            }
            Ok(noise(80, -60.0, &mut 5))
        }
        fn stop(self: Box<Self>) -> Result<Vec<f32>> {
            std::thread::sleep(self.ready.saturating_duration_since(Instant::now()));
            if self.fails {
                anyhow::bail!("the microphone did not open: no default input device");
            }
            Ok(Vec::new())
        }
        fn cancel(self: Box<Self>) {
            self.cancelled.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A session on `slow`, with sounds on, played `first` or after the
    /// microphone opens, and the cues it played.
    fn slowly(slow: &Slow, first: bool) -> (Session, Arc<Mutex<Vec<Cue>>>) {
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        let mut s = with_capturer(vec![], &Typed::default(), config, Box::new(slow.clone()));
        // Past `new`, which would write the sounds to the cache.
        s.config.sounds = true;
        s.sound_first = first;
        s.locked = Box::new(|| false);
        s.headphones = Box::new(|| false);
        let cues = Arc::new(Mutex::new(Vec::new()));
        let played = cues.clone();
        s.play = Arc::new(move |cue| played.lock().unwrap().push(cue));
        (s, cues)
    }

    fn last_error(s: &Session) -> String {
        s.status
            .lock()
            .unwrap()
            .last_error
            .clone()
            .unwrap_or_default()
    }

    /// A double tap chimes live mode on at its second tap: the first
    /// tap's microphone, still starting on a Mac, holds up neither tap.
    #[test]
    fn a_double_tap_chimes_live_mode_on_while_the_microphone_starts() {
        let slow = Slow::new(OPENING, false);
        let (mut s, cues) = slowly(&slow, true);
        let asked = Instant::now();
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.key(KeyEvent::Up, t + Duration::from_millis(60));
        s.key(KeyEvent::Down, t + Duration::from_millis(120));
        let took = asked.elapsed();
        assert!(took < OPENING / 2, "live mode came on after {took:?}");
        assert_eq!(*cues.lock().unwrap(), [Cue::Start, Cue::LiveOnTap]);
        assert_eq!(slow.asked(), (0, 1));
        s.key(KeyEvent::Up, t + Duration::from_millis(180));
        ticks(&mut s, 3);
        assert!(is_live(&s), "live mode ended as its microphone started");
        assert!(last_error(&s).is_empty());
    }

    /// On Linux the microphone opens before the start sound, so a press
    /// there waits for it.
    #[test]
    fn on_linux_a_press_waits_for_the_microphone_to_start() {
        let slow = Slow::new(Duration::ZERO, false);
        let (mut s, cues) = slowly(&slow, false);
        s.key(KeyEvent::Down, Instant::now());
        assert_eq!(slow.asked(), (1, 0));
        assert_eq!(*cues.lock().unwrap(), [Cue::Start]);
    }

    /// A press that turns out a shortcut lets go of the microphone still
    /// starting, without waiting for it.
    #[test]
    fn a_shortcut_lets_go_of_the_microphone_still_starting() {
        let slow = Slow::new(OPENING, false);
        let (mut s, _) = slowly(&slow, true);
        let asked = Instant::now();
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.key(KeyEvent::Other, t);
        assert!(asked.elapsed() < OPENING / 2);
        assert!(s.current.is_none());
        assert_eq!(slow.cancelled(), 1);
    }

    /// A microphone that cannot start ends the dictation as one that
    /// fails at once does, wherever it fails: the error said, nothing
    /// typed, and the key free for the next.
    #[test]
    fn a_microphone_that_cannot_start_ends_the_dictation() {
        for first in [true, false] {
            let slow = Slow::new(Duration::from_millis(20), true);
            let (mut s, _) = slowly(&slow, first);
            let t = Instant::now();
            s.key(KeyEvent::Down, t);
            s.key(KeyEvent::Up, t + Duration::from_millis(60));
            std::thread::sleep(Duration::from_millis(30));
            ticks(&mut s, 2);
            assert!(s.current.is_none(), "first {first}");
            assert!(!s.trigger.recording(), "first {first}");
            assert!(!s.recording.load(Ordering::SeqCst), "first {first}");
            let e = last_error(&s);
            assert!(e.contains("no default input device"), "{e}");
        }
    }

    /// Live mode turned on by a double tap whose microphone cannot start
    /// ends as it fails, the error said.
    #[test]
    fn live_mode_ends_as_its_microphone_cannot_start() {
        let slow = Slow::new(Duration::from_millis(20), true);
        let (mut s, cues) = slowly(&slow, true);
        let t = Instant::now();
        for (down, up) in [(0, 60), (120, 180)] {
            s.key(KeyEvent::Down, t + Duration::from_millis(down));
            s.key(KeyEvent::Up, t + Duration::from_millis(up));
        }
        assert!(is_live(&s), "live mode never came on");
        std::thread::sleep(Duration::from_millis(30));
        ticks(&mut s, 2);
        assert!(!is_live(&s));
        assert!(!s.recording.load(Ordering::SeqCst));
        assert_eq!(slow.cancelled(), 1, "the microphone was let go");
        assert_eq!(cues.lock().unwrap().last(), Some(&Cue::LiveOff));
        let e = last_error(&s);
        assert!(e.contains("no default input device"), "{e}");
    }

    /// A turn starts as speech does, and ends a second later than a
    /// tapped dictation would: it is typed and sent with Return, and the
    /// next turn is waited for.
    #[test]
    fn a_turn_is_typed_and_sent() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(1000, 600);
        let engine = withholding(vec!["Change the port"], " to 2255.");
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        assert_eq!(turn_live(&mut s, Some(true)), Ok(true));
        ticks(&mut s, 12);
        assert!(s.current.is_none(), "a turn started in the room");
        ticks(&mut s, 4);
        assert!(s.current.is_some(), "no turn started");
        assert_eq!(say.held(), 1, "say is held while a turn is said");
        let took = until_typed(&mut s, &typed, 60).expect("never typed");
        assert_eq!(typed_now(&typed), "Change the port to 2255.\n");
        // Speech ended 1.6 s in; the turn a second, and a second of grace,
        // into the pause; the tail after.
        let pause = Duration::from_millis(80) * (16 + took as u32) - Duration::from_millis(1600);
        let at = turn::FINISHED + live::GRACE;
        assert!(
            pause >= at && pause < at + Duration::from_millis(800),
            "{pause:?}"
        );
        assert!(is_live(&s) && s.current.is_none());
        assert_eq!(say.held(), 0);
    }

    /// Hears `Turns`, and keeps the terms it was biased with.
    struct Heard(Turns, Arc<Mutex<Vec<String>>>);
    impl Recognizer for Heard {
        fn name(&self) -> &'static str {
            "heard"
        }
        fn reset(&mut self) {
            self.0.reset();
        }
        fn bias(&mut self, vocabulary: &Vocabulary) {
            *self.1.lock().unwrap() = vocabulary.terms().to_vec();
        }
        fn push(&mut self, samples: &[f32]) -> Result<String> {
            self.0.push(samples)
        }
        fn finish(&mut self) -> Result<String> {
            self.0.finish()
        }
        fn peek(&mut self) -> Result<Option<String>> {
            self.0.peek()
        }
    }

    /// A turn in live mode is heard as a key's dictation is: with the
    /// vocabulary of the project its window works in, its entry's, then what
    /// its docs taught, then the user's.
    #[test]
    fn a_turn_is_heard_with_the_vocabulary_of_the_project_in_front() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("isbnio");
        std::fs::create_dir_all(app.join(".git")).unwrap();
        std::fs::create_dir_all(app.join("src")).unwrap();
        std::fs::write(app.join("README.md"), "# isbn.io").unwrap();
        let extract: Extract = Arc::new(|_: &[PathBuf]| Some(vec!["Zanzibar".into()]));
        let learner = Learner::new(root.path().join("cache"), extract);
        // Learned once, as an earlier dictation would have had it.
        let learning = learner.learned(&app).unwrap().learning;
        learning.unwrap().join().unwrap();
        let files = Files {
            vocabulary: root.path().join("vocabulary.txt"),
            config: root.path().join("config.toml"),
            history: root.path().join("history.txt"),
        };
        std::fs::write(&files.vocabulary, "Herdr: herder\nKokoro: cocoa\n").unwrap();
        std::fs::write(&files.config, project(&app)).unwrap();

        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(1000, 600);
        *typed.folder.lock().unwrap() = Some(app.join("src"));
        let terms = Arc::new(Mutex::new(Vec::new()));
        let engine = Box::new(Heard(
            Turns(vec!["Ask herder about cocoa."], false),
            terms.clone(),
        ));
        let mut s = live(engine, &room, &typed, &System::default(), &say).learning(learner);
        s.files = files;
        s.config.learn_vocabulary = true;
        s.config.builtin_vocabulary = false;
        assert_eq!(turn_live(&mut s, Some(true)), Ok(true));
        until_typed(&mut s, &typed, 80).expect("never typed");
        assert_eq!(typed_now(&typed), "Ask Herta about Kokoro.\n");
        assert_eq!(
            *terms.lock().unwrap(),
            ["Herta", "Gülsu", "isbnio", "Zanzibar", "Herdr", "Kokoro"]
        );
    }

    /// A finished thought whose voice sounds sure of it is sent a second
    /// into its pause, with no grace; one it sounds less sure of waits
    /// the grace out.
    #[test]
    fn a_turn_its_voice_is_sure_of_is_sent_with_no_grace() {
        for (finished, at) in [(0.9, turn::FINISHED), (0.6, turn::FINISHED + live::GRACE)] {
            let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
            room.then(1000, 600);
            let engine = withholding(vec!["Change the port"], " to 2255.");
            let mut s = live(engine, &room, &typed, &System::default(), &say)
                .judging(Box::new(move |_| Some(finished)));
            turn_live(&mut s, Some(true)).unwrap();
            ticks(&mut s, 16);
            assert!(s.current.is_some(), "no turn started");
            let took = until_typed(&mut s, &typed, 60).expect("never typed");
            let pause =
                Duration::from_millis(80) * (16 + took as u32) - Duration::from_millis(1600);
            assert!(
                pause >= at && pause < at + Duration::from_millis(800),
                "{finished}: {pause:?}"
            );
        }
    }

    /// A finished thought whose voice sounded unfinished at first is heard
    /// again a second into its pause: sent a grace later if it is then sure
    /// of it, and after the long wait if not.
    #[test]
    fn a_turn_its_voice_doubted_is_heard_again() {
        for (again, at) in [(0.9, turn::FINISHED), (0.7, turn::DOUBTED)] {
            let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
            room.then(1000, 600);
            let engine = withholding(vec!["Change the port"], " to 2255.");
            let mut scores = vec![again, 0.1];
            let mut s = live(engine, &room, &typed, &System::default(), &say)
                .judging(Box::new(move |_| scores.pop()));
            turn_live(&mut s, Some(true)).unwrap();
            ticks(&mut s, 16);
            assert!(s.current.is_some(), "no turn started");
            let took = until_typed(&mut s, &typed, 120).expect("never typed");
            let pause =
                Duration::from_millis(80) * (16 + took as u32) - Duration::from_millis(1600);
            let at = at + live::GRACE;
            assert!(
                pause >= at && pause < at + Duration::from_millis(800),
                "{again}: {pause:?}"
            );
        }
    }

    /// What is logged, a line each.
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<String>>>);
    impl tracing::field::Visit for Log {
        fn record_debug(&mut self, _: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0.lock().unwrap().push(format!("{value:?}"));
        }
    }
    impl tracing::Subscriber for Log {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::Id {
            tracing::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::Id, _: &tracing::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            event.record(&mut self.clone());
        }
        fn enter(&self, _: &tracing::Id) {}
        fn exit(&self, _: &tracing::Id) {}
    }

    /// A pause spoken on after is logged with how long it lasted and what
    /// it was judged, and none of the words. Heard in any language, as its
    /// step is the same on every system: at English's elsewhere than a Mac
    /// the pause would be the words' by its end, and none come after it.
    #[test]
    fn a_pause_a_turn_went_on_after_is_logged() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(1000, 600).then(1700, 600);
        let engine = withholding(vec!["Change the port"], " to 2255.");
        let mut s =
            live(engine, &room, &typed, &System::default(), &say).judging(Box::new(|_| Some(0.2)));
        s.config.language = Language::Any;
        turn_live(&mut s, Some(true)).unwrap();
        crate::keep_every_line();
        let log = Log::default();
        tracing::subscriber::with_default(log.clone(), || ticks(&mut s, 46));
        assert!(s.current.is_some(), "the turn ended in the pause");
        let lines = log.0.lock().unwrap();
        let went: Vec<_> = lines.iter().filter(|l| l.contains("went on")).collect();
        assert_eq!(went.len(), 1, "{lines:?}");
        let judged = "s into a pause heard in the audio that would have ended it at 6.0 s, its words Finished, \
                      5 of them, its voice finished at 0.20, then at 0.20, answering no agent";
        assert!(
            went[0].starts_with("a live turn went on 1.") && went[0].ends_with(judged),
            "{went:?}"
        );
        assert!(lines.iter().all(|l| !l.contains("port")), "{lines:?}");
    }

    /// A short turn that answers no agent may open a thought still being
    /// gathered: it waits as words with no mark do, however sure its
    /// voice. One after say spoke, or a longer one, is sent as before.
    #[test]
    fn a_short_turn_that_answers_no_agent_waits_for_more() {
        for (spoke, said, held, at) in [
            (false, "Okay", ".", turn::UNMARKED + live::GRACE),
            (true, "Okay", ".", turn::FINISHED),
            (false, "Change the port", " to 2255.", turn::FINISHED),
        ] {
            let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
            let system = System::default();
            let engine = withholding(vec![said], held);
            let mut s = live(engine, &room, &typed, &system, &say).judging(Box::new(|_| Some(0.9)));
            turn_live(&mut s, Some(true)).unwrap();
            if spoke {
                System::set(&system.speaking, true);
                ticks(&mut s, 5);
                System::set(&system.speaking, false);
                std::thread::sleep(live::ECHO);
            }
            room.then(1000, 600);
            ticks(&mut s, 16);
            assert!(s.current.is_some(), "no turn started");
            let took = until_typed(&mut s, &typed, 80).expect("never typed");
            let pause =
                Duration::from_millis(80) * (16 + took as u32) - Duration::from_millis(1600);
            assert!(
                pause >= at && pause < at + Duration::from_millis(800),
                "{said:?}, say spoke {spoke}: {pause:?}"
            );
        }
    }

    /// say having spoken answers only the turn after it: the next is
    /// fresh, and a short one waits.
    #[test]
    fn only_the_turn_after_say_answers_it() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        let system = System::default();
        let engine = Box::new(Turns(vec!["Yes. ", "Okay. "], false));
        let mut s = live(engine, &room, &typed, &system, &say).judging(Box::new(|_| Some(0.9)));
        turn_live(&mut s, Some(true)).unwrap();
        System::set(&system.speaking, true);
        ticks(&mut s, 5);
        System::set(&system.speaking, false);
        std::thread::sleep(live::ECHO);
        room.then(600, 400);
        until_typed(&mut s, &typed, 60).expect("never typed");
        assert_eq!(typed_now(&typed), "Yes.\n");
        room.then(600, 400);
        let took = (1..=100)
            .find(|_| {
                s.tick();
                typed_now(&typed) == "Yes.\nOkay.\n"
            })
            .expect("never typed");
        let pause = Duration::from_millis(80) * took as u32 - Duration::from_millis(1000);
        assert!(pause >= turn::UNMARKED + live::GRACE, "{pause:?}");
    }

    #[test]
    fn turns_follow_one_another() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(600, 400).then(3500, 400);
        let engine = Box::new(Turns(
            vec!["Change the port to 2255. ", "Then run the tests. "],
            false,
        ));
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 150);
        assert_eq!(
            typed_now(&typed),
            "Change the port to 2255.\nThen run the tests.\n"
        );
        assert_eq!(room.opened(), 1, "the microphone stays open");
    }

    const HERDR: &str = "/Applications/Herdr.app/Contents/MacOS/Herdr";
    const SAFARI: &str = "/Applications/Safari.app/Contents/MacOS/Safari";
    const ZED: &str = "/Applications/Zed.app/Contents/MacOS/zed";

    /// Says one turn, and ticks until it has ended, typed or not.
    fn say_a_turn(s: &mut Session, room: &OpenMic) {
        room.then(600, 400);
        assert!((0..40).any(|_| {
            s.tick();
            s.current.is_some()
        }));
        assert!((0..100).any(|_| {
            s.tick();
            s.current.is_none()
        }));
    }

    /// Live mode on in a session that hears `turns`, typing into `typed`,
    /// whose windows are `apps`, with `allowed` as dictation's apps and
    /// its history kept in `dir`.
    fn live_in(
        turns: Vec<&'static str>,
        room: &OpenMic,
        typed: &Typed,
        apps: &[(i64, &'static str)],
        allowed: &[&str],
        dir: &std::path::Path,
    ) -> Session {
        let engine = Box::new(Turns(turns, false));
        let mut s = live(engine, room, typed, &System::default(), &Say::default());
        typed.show(apps);
        s.config.apps = allowed.iter().map(|app| app.to_string()).collect();
        s.config.history = true;
        s.files.history = dir.join("history.txt");
        turn_live(&mut s, Some(true)).unwrap();
        s
    }

    /// What history keeps.
    fn kept(s: &Session) -> String {
        std::fs::read_to_string(&s.files.history).unwrap_or_default()
    }

    /// A turn is heard with the vocabulary of the project its own window
    /// works in, though another, in another project, is in front.
    #[test]
    fn a_live_turn_is_heard_with_its_own_window_s_vocabulary() {
        let (room, typed) = (OpenMic::default(), Typed::default());
        let dir = tempfile::tempdir().unwrap();
        let (app, web) = (dir.path().join("app"), dir.path().join("web"));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&web).unwrap();
        let terms = Arc::new(Mutex::new(Vec::new()));
        for allowed in [&[][..], &["Herdr"]] {
            let apps = [(1, HERDR), (2, SAFARI)];
            let mut s = live_in(vec![], &room, &typed, &apps, allowed, dir.path());
            typed.text.lock().unwrap().clear();
            s.engine = Box::new(Heard(Turns(vec!["Ask herder."], true), terms.clone()));
            s.config.builtin_vocabulary = false;
            s.files.config = dir.path().join("config.toml");
            let web_project = format!(
                "\n[projects.{:?}]\nvocabulary = [\"Harder: herder\"]\n",
                web.to_str().unwrap()
            );
            std::fs::write(&s.files.config, project(&app) + &web_project).unwrap();
            typed.apps.lock().unwrap()[0].2 = Some(app.clone());
            typed.apps.lock().unwrap()[1].2 = Some(web.clone());
            *typed.folder.lock().unwrap() = Some(web.clone());
            *typed.front.lock().unwrap() = Some(2);
            say_a_turn(&mut s, &room);
            assert_eq!(typed_now(&typed), "Ask Herta.\n");
            assert_eq!(*terms.lock().unwrap(), ["Herta", "Gülsu"]);
        }
    }

    /// Every turn goes to the window in front as live mode began, though
    /// another is in front before it is said: it is brought back for each,
    /// and the other given the front back.
    #[test]
    fn live_turns_stay_with_the_window_live_mode_began_in() {
        let (room, typed) = (OpenMic::default(), Typed::default());
        let dir = tempfile::tempdir().unwrap();
        let apps = [(1, HERDR), (2, SAFARI)];
        let turns = vec!["One. ", "Two. ", "Three. "];
        let mut s = live_in(turns, &room, &typed, &apps, &[], dir.path());
        say_a_turn(&mut s, &room);
        *typed.front.lock().unwrap() = Some(2);
        say_a_turn(&mut s, &room);
        say_a_turn(&mut s, &room);
        assert_eq!(typed_now(&typed), "One.\nTwo.\nThree.\n");
        assert_eq!(*typed.typed_in.lock().unwrap(), [Some(1); 6]);
        assert_eq!(typed.front(), Some(2));
    }

    /// Typed output whose terminals take words straight, as Herdr's or
    /// Rex's.
    fn straight(herdr: bool) -> (Typed, Straight) {
        let straight = Straight {
            herdr,
            ..Straight::default()
        };
        let typed = Typed {
            straight: Some(straight.clone()),
            ..past_held()
        };
        (typed, straight)
    }

    /// Ticks until no turn is on its way.
    fn until_sent(s: &mut Session) {
        assert!((0..500).any(|_| {
            s.tick();
            std::thread::sleep(Duration::from_millis(1));
            s.sending.is_empty()
        }));
    }

    /// A turn for a terminal that takes words goes straight there, with
    /// Return, and whatever is in front stays there.
    #[test]
    fn a_live_turn_goes_straight_to_a_terminal_that_takes_it() {
        for herdr in [true, false] {
            let (room, (typed, terminal)) = (OpenMic::default(), straight(herdr));
            let dir = tempfile::tempdir().unwrap();
            let apps = [(2, SAFARI), (1, HERDR)];
            let turns = vec!["One. ", "Two. "];
            let mut s = live_in(turns, &room, &typed, &apps, &["Herdr"], dir.path());
            say_a_turn(&mut s, &room);
            say_a_turn(&mut s, &room);
            until_sent(&mut s);
            let turn = |text: &str| (0, text.to_string(), true);
            assert_eq!(terminal.got(), [turn("One."), turn("Two.")]);
            assert_eq!(typed_now(&typed), "");
            assert!(typed.raised.lock().unwrap().is_empty(), "brought forward");
            assert_eq!(notice(&s), None);
            assert!(is_live(&s));
        }
    }

    /// One that was not sent is typed as ever, in the window it was for,
    /// and one that may have been is not, or it would be there twice.
    #[test]
    fn a_live_turn_not_sent_straight_is_typed() {
        for herdr in [true, false] {
            let (room, (typed, terminal)) = (OpenMic::default(), straight(herdr));
            let dir = tempfile::tempdir().unwrap();
            let apps = [(2, SAFARI), (1, HERDR)];
            let turns = vec!["One. ", "Two. "];
            let mut s = live_in(turns, &room, &typed, &apps, &["Herdr"], dir.path());
            *terminal.ends.lock().unwrap() = vec![Sent::No, Sent::Unsure];
            say_a_turn(&mut s, &room);
            until_sent(&mut s);
            assert_eq!(typed_now(&typed), "One.\n");
            assert_eq!(*typed.typed_in.lock().unwrap(), [Some(1); 2]);
            assert_eq!(typed.front(), Some(2));
            assert_eq!(notice(&s), None);
            say_a_turn(&mut s, &room);
            until_sent(&mut s);
            assert_eq!(typed_now(&typed), "One.\n");
            assert_eq!(notice(&s), Some(Why::Typing));
            assert!(kept(&s).contains("Two."));
        }
    }

    /// While one waits for a draft, the next is heard, and follows it once
    /// it has gone, typed or not; live mode may be off by then.
    #[test]
    fn live_turns_are_sent_straight_in_the_order_said() {
        for first in [Sent::Yes, Sent::No] {
            let (room, (typed, terminal)) = (OpenMic::default(), straight(true));
            let dir = tempfile::tempdir().unwrap();
            let apps = [(1, HERDR)];
            let turns = vec!["One. ", "Two. "];
            let mut s = live_in(turns, &room, &typed, &apps, &[], dir.path());
            *terminal.ends.lock().unwrap() = vec![first];
            terminal.draft.store(true, Ordering::SeqCst);
            say_a_turn(&mut s, &room);
            say_a_turn(&mut s, &room);
            assert_eq!(s.sending.len(), 2);
            turn_live(&mut s, Some(false)).unwrap();
            assert!(s.wait(Instant::now()) <= POLL, "nothing wakes it");
            assert!(terminal.got().is_empty());
            terminal.draft.store(false, Ordering::SeqCst);
            until_sent(&mut s);
            let got: Vec<String> = terminal.got().into_iter().map(|got| got.1).collect();
            if first == Sent::Yes {
                assert_eq!(got, ["One.", "Two."]);
            } else {
                assert_eq!(
                    (got, typed_now(&typed)),
                    (vec!["Two.".into()], "One.\n".into())
                );
            }
        }
    }

    /// Not sent, and the screen locked meanwhile: it is not typed there.
    /// Its window closed, live mode ends, as it would for one typed.
    #[test]
    fn a_turn_not_sent_straight_is_typed_only_where_it_may_be() {
        for lock in [true, false] {
            let (room, (typed, terminal)) = (OpenMic::default(), straight(true));
            let dir = tempfile::tempdir().unwrap();
            let apps = [(1, HERDR), (2, SAFARI)];
            let mut s = live_in(vec!["One. "], &room, &typed, &apps, &[], dir.path());
            *terminal.ends.lock().unwrap() = vec![Sent::No];
            terminal.draft.store(true, Ordering::SeqCst);
            say_a_turn(&mut s, &room);
            if lock {
                s.locked = Box::new(|| true);
            } else {
                typed.close(1, 2);
            }
            terminal.draft.store(false, Ordering::SeqCst);
            until_sent(&mut s);
            assert_eq!(typed_now(&typed), "");
            assert_eq!(notice(&s), Some(Why::Window));
            assert_eq!(is_live(&s), lock);
        }
    }

    /// Refused only once it had waited a while: you may be in another
    /// terminal of that window by then, so it is kept, not typed there.
    #[test]
    fn a_turn_refused_late_is_not_typed() {
        let (room, (typed, terminal)) = (OpenMic::default(), straight(true));
        let dir = tempfile::tempdir().unwrap();
        let apps = [(1, HERDR)];
        let mut s = live_in(vec!["One. "], &room, &typed, &apps, &[], dir.path());
        *terminal.ends.lock().unwrap() = vec![Sent::No];
        terminal.draft.store(true, Ordering::SeqCst);
        say_a_turn(&mut s, &room);
        s.sending[0].since -= LATE;
        terminal.draft.store(false, Ordering::SeqCst);
        until_sent(&mut s);
        assert_eq!(typed_now(&typed), "");
        assert_eq!(notice(&s), Some(Why::Window));
        assert!(kept(&s).contains("One.") && is_live(&s));
    }

    /// A password being typed: nothing is sent, as nothing is typed.
    #[test]
    fn nothing_is_sent_straight_while_secure_input_lasts() {
        for herdr in [true, false] {
            let (room, (typed, terminal)) = (OpenMic::default(), straight(herdr));
            let dir = tempfile::tempdir().unwrap();
            let apps = [(1, HERDR)];
            let mut s = live_in(vec!["One. "], &room, &typed, &apps, &[], dir.path());
            typed.password.store(true, Ordering::SeqCst);
            say_a_turn(&mut s, &room);
            until_sent(&mut s);
            assert!(terminal.got().is_empty() && typed_now(&typed).is_empty());
            assert_eq!(notice(&s), Some(Why::Secure));
        }
    }

    /// A key's dictation goes straight to Rex, with no Return, and is
    /// typed into Herdr.
    #[test]
    fn a_key_s_dictation_goes_straight_to_rex_alone() {
        for herdr in [true, false] {
            let (typed, terminal) = straight(herdr);
            typed.show(&[(1, HERDR)]);
            let mut s = session(vec!["hello "], &typed);
            press(&mut s, HOLD);
            past_the_tail(&mut s);
            if herdr {
                assert_eq!(typed_now(&typed), "hello ");
                assert!(terminal.got().is_empty());
            } else {
                assert_eq!(terminal.got(), [(0, "hello ".to_string(), false)]);
                assert_eq!(typed_now(&typed), "");
            }
        }
    }

    /// One Rex did not type is typed as ever; one it may have is not.
    #[test]
    fn a_key_s_dictation_rex_did_not_type_is_typed() {
        for (end, text, why) in [
            (Sent::No, "hello ", None),
            (Sent::Unsure, "", Some(Why::Typing)),
        ] {
            let (typed, terminal) = straight(false);
            typed.show(&[(1, HERDR)]);
            *terminal.ends.lock().unwrap() = vec![end];
            let mut s = session(vec!["hello "], &typed);
            press(&mut s, HOLD);
            past_the_tail(&mut s);
            assert_eq!(typed_now(&typed), text);
            assert_eq!(notice(&s), why);
        }
    }

    /// Where no window could be told as live mode began, the first turn
    /// that can tell one pins it; what is said with none to go to is kept,
    /// not typed into whatever comes to the front.
    #[test]
    fn live_mode_begun_in_no_window_pins_the_first_it_is_told() {
        let (room, typed) = (OpenMic::default(), Typed::default());
        let dir = tempfile::tempdir().unwrap();
        let turns = vec!["One. ", "Two. ", "Three. "];
        let mut s = live_in(turns, &room, &typed, &[], &[], dir.path());
        room.then(600, 400);
        assert!((0..40).any(|_| {
            s.tick();
            s.current.is_some()
        }));
        typed.show(&[(2, SAFARI), (1, HERDR)]);
        ticks(&mut s, 80);
        assert_eq!(typed_now(&typed), "");
        assert_eq!(notice(&s), Some(Why::Window));
        assert!(kept(&s).contains("One."));
        *typed.front.lock().unwrap() = Some(1);
        say_a_turn(&mut s, &room);
        *typed.front.lock().unwrap() = Some(2);
        say_a_turn(&mut s, &room);
        assert_eq!(typed_now(&typed), "Two.\nThree.\n");
        assert_eq!(*typed.typed_in.lock().unwrap(), [Some(1); 4]);
    }

    /// The window live mode is pinned to closed: what was said for it is
    /// kept in history, and live mode ends.
    #[test]
    fn live_mode_ends_as_its_window_closes() {
        let (room, typed) = (OpenMic::default(), Typed::default());
        let dir = tempfile::tempdir().unwrap();
        let apps = [(1, HERDR), (2, SAFARI)];
        let turns = vec!["One. ", "Two. "];
        let mut s = live_in(turns, &room, &typed, &apps, &[], dir.path());
        say_a_turn(&mut s, &room);
        assert!(is_live(&s));
        typed.close(1, 2);
        say_a_turn(&mut s, &room);
        assert_eq!(typed_now(&typed), "One.\n", "typed into Safari");
        assert!(kept(&s).contains("Two."));
        assert_eq!(notice(&s), Some(Why::Window));
        assert!(!is_live(&s) && s.current.is_none());
        assert_eq!(room.closed(), 1, "the microphone stays open");
        assert!(!s.trigger.live());
    }

    /// The window live mode is pinned to did not come back this once, or a
    /// password field has the keyboard: the turn is kept, and live mode
    /// goes on, as the window is still there.
    #[test]
    fn live_mode_outlasts_a_turn_its_window_did_not_take() {
        let (room, typed) = (OpenMic::default(), Typed::default());
        let dir = tempfile::tempdir().unwrap();
        let apps = [(1, HERDR), (2, SAFARI)];
        let turns = vec!["One. ", "Two. ", "Three. "];
        let mut s = live_in(turns, &room, &typed, &apps, &[], dir.path());
        *typed.front.lock().unwrap() = Some(2);
        typed.stays.store(true, Ordering::SeqCst);
        say_a_turn(&mut s, &room);
        assert_eq!(notice(&s), Some(Why::Window));
        typed.stays.store(false, Ordering::SeqCst);
        typed.password.store(true, Ordering::SeqCst);
        say_a_turn(&mut s, &room);
        assert_eq!(notice(&s), Some(Why::Secure));
        typed.password.store(false, Ordering::SeqCst);
        assert_eq!(typed_now(&typed), "");
        assert!(kept(&s).contains("One.") && kept(&s).contains("Two."));
        assert!(is_live(&s));
        say_a_turn(&mut s, &room);
        assert_eq!(typed_now(&typed), "Three.\n");
    }

    /// With dictation's apps, live mode begun in another app is for the topmost
    /// window of theirs behind it, stays with that while another app is in
    /// front, and follows you to another of theirs.
    #[test]
    fn live_turns_go_to_the_apps_allowed() {
        let (room, typed) = (OpenMic::default(), Typed::default());
        let dir = tempfile::tempdir().unwrap();
        let apps = [(2, SAFARI), (1, HERDR), (4, HERDR), (3, ZED)];
        let turns = vec!["One. ", "Two. ", "Three. ", "Four. "];
        let allowed = ["herdr", "Zed"];
        let mut s = live_in(turns, &room, &typed, &apps, &allowed, dir.path());
        assert_eq!(s.live.as_ref().unwrap().target, Some(1));
        say_a_turn(&mut s, &room);
        say_a_turn(&mut s, &room);
        *typed.front.lock().unwrap() = Some(3);
        say_a_turn(&mut s, &room);
        *typed.front.lock().unwrap() = Some(2);
        say_a_turn(&mut s, &room);
        assert_eq!(typed_now(&typed), "One.\nTwo.\nThree.\nFour.\n");
        let (herdr, zed) = (Some(1), Some(3));
        assert_eq!(
            *typed.typed_in.lock().unwrap(),
            [herdr, herdr, herdr, herdr, zed, zed, zed, zed]
        );
        assert_eq!(typed.front(), Some(2));
    }

    /// With dictation's apps, a window of theirs that closes gives way to the
    /// topmost other; with none open, what is said is kept, never typed
    /// into another app, and live mode waits for one to open.
    #[test]
    fn a_live_turn_with_no_app_allowed_open_is_kept() {
        let (room, typed) = (OpenMic::default(), Typed::default());
        let dir = tempfile::tempdir().unwrap();
        let apps = [(2, SAFARI), (1, HERDR), (4, HERDR)];
        let turns = vec!["One. ", "Two. ", "Three. "];
        let mut s = live_in(turns, &room, &typed, &apps, &["Herdr"], dir.path());
        typed.close(1, 2);
        say_a_turn(&mut s, &room);
        assert_eq!(typed_now(&typed), "One.\n");
        assert_eq!(*typed.typed_in.lock().unwrap(), [Some(4); 2]);
        typed.close(4, 2);
        say_a_turn(&mut s, &room);
        assert_eq!(typed_now(&typed), "One.\n", "typed into Safari");
        assert!(kept(&s).contains("Two."));
        assert_eq!(notice(&s), Some(Why::App));
        assert!(is_live(&s));
        typed.show(&[(2, SAFARI), (5, HERDR)]);
        say_a_turn(&mut s, &room);
        assert_eq!(typed_now(&typed), "One.\nThree.\n");
        assert!(typed.typed_in.lock().unwrap().ends_with(&[Some(5); 2]));
    }

    /// The same begun with none open, and where the system tells no window
    /// at all, as Wayland: nothing says it is an app allowed.
    #[test]
    fn live_mode_begun_with_no_app_allowed_open_types_nothing() {
        for apps in [&[(2, SAFARI)][..], &[]] {
            let (room, typed) = (OpenMic::default(), Typed::default());
            let dir = tempfile::tempdir().unwrap();
            let mut s = live_in(vec!["One. "], &room, &typed, apps, &["Herdr"], dir.path());
            assert_eq!(s.live.as_ref().unwrap().target, None);
            say_a_turn(&mut s, &room);
            assert_eq!(typed_now(&typed), "");
            assert!(kept(&s).contains("One."));
            assert_eq!(notice(&s), Some(Why::App));
            assert!(is_live(&s));
        }
    }

    /// A window that closes while a turn is said for it, with dictation's apps:
    /// the turn is kept, not sent to another window, and live mode goes on.
    #[test]
    fn a_live_turn_is_not_sent_to_another_window_as_its_own_closes() {
        let (room, typed) = (OpenMic::default(), Typed::default());
        let dir = tempfile::tempdir().unwrap();
        let apps = [(1, HERDR), (4, HERDR)];
        let mut s = live_in(vec!["One. "], &room, &typed, &apps, &["Herdr"], dir.path());
        room.then(600, 400);
        ticks(&mut s, 12);
        assert!(s.current.is_some(), "no turn started");
        typed.close(1, 4);
        ticks(&mut s, 80);
        assert_eq!(typed_now(&typed), "");
        assert!(kept(&s).contains("One."));
        assert!(is_live(&s));
    }

    /// A turn started with callbox's own in front, as its menu bar's menu
    /// that turned live mode on, is for the window behind it.
    #[test]
    fn a_live_turn_passes_over_callbox_s_own_window() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(600, 400);
        let engine = Box::new(Turns(vec!["Change the port. "], false));
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        *typed.front.lock().unwrap() = Some(9);
        *typed.other.lock().unwrap() = Some(1);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 12);
        assert!(s.current.is_some(), "no turn started");
        *typed.front.lock().unwrap() = Some(1);
        until_typed(&mut s, &typed, 100).expect("never typed");
        assert_eq!(typed_now(&typed), "Change the port.\n");
    }

    /// Only into the window in front as the turn started.
    #[test]
    fn a_turn_is_not_sent_into_another_window() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(600, 400);
        let engine = Box::new(Turns(vec!["Change the port. "], false));
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 12);
        assert!(s.current.is_some(), "no turn started");
        *typed.front.lock().unwrap() = Some(2);
        ticks(&mut s, 80);
        assert_eq!(typed_now(&typed), "");
        assert!(is_live(&s));
        assert_eq!(notice(&s), Some(Why::Window));
    }

    /// Another window come to the front as a turn ends, as another
    /// agent's script brings its own: the turn's is brought back, the turn
    /// typed and sent there, and the other given the front back.
    #[test]
    fn a_live_turn_brings_its_window_back_to_be_sent() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(600, 400);
        let engine = Box::new(Turns(vec!["Change the port. "], false));
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        *typed.windows.lock().unwrap() = vec![1, 2];
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 12);
        assert!(s.current.is_some(), "no turn started");
        *typed.front.lock().unwrap() = Some(2);
        until_typed(&mut s, &typed, 100).expect("never typed");
        assert_eq!(typed_now(&typed), "Change the port.\n");
        assert_eq!(*typed.typed_in.lock().unwrap(), [Some(1), Some(1)]);
        assert_eq!(*typed.raised.lock().unwrap(), [1, 2]);
        assert_eq!(typed.front(), Some(2));
    }

    /// On speakers what is heard while say speaks, and 300 ms after, is
    /// no turn: an agent is never heard as you.
    #[test]
    fn on_speakers_say_is_not_heard_as_a_turn() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(500, 1000);
        let system = System::default();
        let engine = Box::new(Turns(vec!["Agent words. "], false));
        let mut s = live(engine, &room, &typed, &system, &say);
        turn_live(&mut s, Some(true)).unwrap();
        System::set(&system.speaking, true);
        ticks(&mut s, 20);
        assert!(s.current.is_none(), "say heard as a turn");
        System::set(&system.speaking, false);
        room.then(100, 400);
        ticks(&mut s, 4);
        assert!(s.current.is_none(), "heard within 300 ms of say");
        std::thread::sleep(live::ECHO);
        room.then(200, 400);
        ticks(&mut s, 12);
        assert!(s.current.is_some(), "you, after say");
    }

    /// On speakers, the microphone's voice detection, which cancels say's
    /// echo, hears you talk over it: say is hushed and your turn starts.
    #[test]
    fn on_speakers_you_are_heard_over_say() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(500, 2000);
        let system = System::default();
        System::set(&system.speaking, true);
        let engine = Box::new(Turns(vec!["Wait, stop. "], false));
        let mut s = live(engine, &room, &typed, &system, &say);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 12);
        assert!(s.current.is_none(), "say heard as a turn");
        System::set(&system.voice, true);
        s.tick();
        assert!(s.current.is_some(), "not heard over say");
        assert_eq!((say.held(), say.hushes()), (1, 1));
    }

    /// Where the microphone has no voice detection, say is waited out.
    #[test]
    fn without_voice_detection_say_is_waited_out() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(500, 2000);
        let system = System::default();
        System::set(&system.speaking, true);
        System::set(&system.voice, true);
        let engine = Box::new(Turns(vec!["Agent words. "], false));
        let mut s = live(engine, &room, &typed, &system, &say);
        s.vad = Box::new(|| None);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 20);
        assert!(s.current.is_none(), "say heard as a turn");
    }

    /// The microphone's voice detection is on while live mode is alone.
    #[test]
    fn voice_detection_is_on_only_in_live_mode() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        let system = System::default();
        let mut s = live(Box::new(Turns(vec![], false)), &room, &typed, &system, &say);
        ticks(&mut s, 2);
        assert_eq!(system.detecting(), 0);
        turn_live(&mut s, Some(true)).unwrap();
        assert_eq!(system.detecting(), 1);
        turn_live(&mut s, Some(false)).unwrap();
        assert_eq!(system.detecting(), 0);
    }

    /// A turn shows as a dictation once it has a word: a cough or a chair
    /// never shows.
    #[test]
    fn a_turn_shows_once_it_has_a_word() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(500, 400).then(1000, 400);
        let engine = Box::new(Turns(vec!["", "Hello. "], false));
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        let dictating = |s: &Session| s.status.lock().unwrap().recording;
        turn_live(&mut s, Some(true)).unwrap();
        let shown = (0..12).any(|_| {
            s.tick();
            dictating(&s)
        });
        assert!(s.current.is_some(), "no turn started");
        assert!(!shown, "shown before a word");
        let d = s.current.as_mut().unwrap();
        d.started -= live::CONFIRM;
        d.last_speech = d.started;
        s.tick();
        assert!(s.current.is_none() && !dictating(&s));
        let shown = (0..30).any(|_| {
            s.tick();
            dictating(&s)
        });
        assert!(shown, "a turn with a word never shown");
    }

    /// In headphones nothing echoes: speech starting hushes say.
    #[test]
    fn in_headphones_speech_hushes_say() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(500, 400);
        let system = System::default();
        System::set(&system.speaking, true);
        System::set(&system.headphones, true);
        let engine = Box::new(Turns(vec!["Stop. "], false));
        let mut s = live(engine, &room, &typed, &system, &say);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 12);
        assert!(s.current.is_some());
        assert_eq!((say.held(), say.hushes()), (1, 1));
    }

    /// Speech that gives no word, a cough or a chair, is dropped.
    #[test]
    fn a_turn_with_no_word_is_dropped() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(500, 400);
        let mut s = live(
            Box::new(Turns(vec![], false)),
            &room,
            &typed,
            &System::default(),
            &say,
        );
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 12);
        assert!(s.current.is_some());
        s.tick();
        assert!(s.current.is_some(), "dropped before a word could come");
        let d = s.current.as_mut().unwrap();
        d.started -= live::CONFIRM;
        d.last_speech = d.started;
        s.tick();
        assert!(s.current.is_none() && is_live(&s));
        assert_eq!(say.held(), 0);
        assert_eq!(typed_now(&typed), "");
    }

    /// Music or chatter keeps the audio from going quiet after a finished
    /// turn: once the words have stopped as long as the recogniser takes
    /// to give a pause's last, the turn is judged, and sent.
    #[test]
    fn in_a_noisy_room_a_turn_ends_once_its_words_stop() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(600, 400).babble(8000);
        let engine = Box::new(Turns(vec!["Change the port to 2255. "], false));
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        turn_live(&mut s, Some(true)).unwrap();
        let started = (0..12).any(|_| {
            s.tick();
            s.current.is_some()
        });
        assert!(started, "no turn started");
        let took = until_typed(&mut s, &typed, 60).expect("never typed");
        assert_eq!(typed_now(&typed), "Change the port to 2255.\n");
        // Its word came on its first take; the words' pause, then the
        // tail, which the noise grows to its longest.
        let after = Duration::from_millis(80) * took as u32;
        let words = turn::heard_out(engine::step(Config::default().language));
        let at = words.max(turn::FINISHED + live::GRACE) + tail::LONGEST;
        assert!(
            after >= at && after < at + Duration::from_millis(240),
            "{after:?}"
        );
    }

    /// Chatter that started a turn with no word starts no more while it
    /// goes on; speech louder than it does.
    #[test]
    fn a_noise_that_gave_no_word_starts_no_more_turns() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(500, 0).babble(4000);
        let mut s = live(
            Box::new(Turns(vec![], false)),
            &room,
            &typed,
            &System::default(),
            &say,
        );
        turn_live(&mut s, Some(true)).unwrap();
        let started = (0..12).any(|_| {
            s.tick();
            s.current.is_some()
        });
        assert!(started, "the chatter started no turn");
        ticks(&mut s, 30);
        let d = s.current.as_mut().unwrap();
        d.started -= live::CONFIRM;
        d.last_speech = d.started;
        s.tick();
        assert!(s.current.is_none(), "a turn with no word kept");
        room.babble(4000).then(0, 400);
        while room.left() > 5 {
            s.tick();
            assert!(s.current.is_none(), "the chatter started a turn again");
        }
        ticks(&mut s, 5);
        assert!(
            s.current.is_some(),
            "speech over the chatter started no turn"
        );
    }

    /// A noise ignored is forgotten once a turn gives a word: you are
    /// speaking over it, and it may long have stopped.
    #[test]
    fn a_word_forgets_the_noise_ignored() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(500, 0).babble(4000);
        let engine = Box::new(Turns(vec!["", "Hello there, how are you? "], false));
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        turn_live(&mut s, Some(true)).unwrap();
        let started = |s: &mut Session| {
            (0..12).any(|_| {
                s.tick();
                s.current.is_some()
            })
        };
        assert!(started(&mut s), "the chatter started no turn");
        ticks(&mut s, 30);
        let d = s.current.as_mut().unwrap();
        d.started -= live::CONFIRM;
        d.last_speech = d.started;
        s.tick();
        assert!(s.current.is_none(), "a turn with no word kept");
        room.script.lock().unwrap().clear();
        room.then(0, 400);
        assert!(started(&mut s), "speech over the chatter started no turn");
        until_typed(&mut s, &typed, 60).expect("never typed");
        room.babble(1000);
        assert!(started(&mut s), "the chatter still ignored");
    }

    /// A tap sends the turn at once.
    #[test]
    fn a_tap_sends_the_turn_at_once() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(500, 2000);
        let engine = Box::new(Turns(vec!["I think we "], false));
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 15);
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.key(KeyEvent::Up, t + Duration::from_millis(80));
        assert!(s.ending(), "the tap sent nothing");
        until_typed(&mut s, &typed, 12).expect("never typed");
        assert_eq!(typed_now(&typed), "I think we\n");
        assert!(is_live(&s));
    }

    /// Hears `Turns`, and keeps the audio it was given.
    struct Kept(Turns, Arc<Mutex<Vec<f32>>>);
    impl Recognizer for Kept {
        fn name(&self) -> &'static str {
            "kept"
        }
        fn reset(&mut self) {
            self.0.reset();
        }
        fn push(&mut self, samples: &[f32]) -> Result<String> {
            self.1.lock().unwrap().extend_from_slice(samples);
            self.0.push(samples)
        }
        fn finish(&mut self) -> Result<String> {
            self.0.finish()
        }
        fn peek(&mut self) -> Result<Option<String>> {
            self.0.peek()
        }
    }

    /// Seconds of `kept` as loud as a side chat at 0 dBFS.
    fn chat_in(kept: &Arc<Mutex<Vec<f32>>>) -> f32 {
        let kept = kept.lock().unwrap();
        let loud = kept
            .chunks(crate::audio::speech::FRAME)
            .filter(|frame| crate::audio::speech::level_db(frame) > -10.0)
            .count();
        loud as f32 * 0.02
    }

    impl OpenMic {
        /// `ms` of a side chat, louder than anything said to an agent.
        fn chat(&self, ms: usize) -> &OpenMic {
            use crate::audio::speech::tests::noise;
            let audio = noise(ms, 0.0, &mut (ms as u32 + 3));
            let mut script = self.script.lock().unwrap();
            script.extend(audio.chunks(1280).map(<[f32]>::to_vec));
            self
        }
    }

    /// The key goes down and stays down past a tap, a side chat heard from
    /// then on.
    fn hold(s: &mut Session, room: &OpenMic) {
        room.script.lock().unwrap().clear();
        // Taken as the key goes down: said before it.
        room.then(80, 0).chat(1600);
        s.key(KeyEvent::Down, Instant::now());
        ticks(s, 5);
        std::thread::sleep(crate::trigger::HOLD);
        ticks(s, 10);
    }

    /// The key held in live mode pauses it: a side chat starts no turn,
    /// nor is any of it heard by the turn after, and the room's floor is
    /// as it was, so that turn starts.
    #[test]
    fn a_hold_in_live_mode_hears_nothing() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(1000, 0);
        let kept = Arc::new(Mutex::new(Vec::new()));
        let engine = Kept(Turns(vec!["Change the port. "], false), kept.clone());
        let system = System::default();
        let mut s = live(Box::new(engine), &room, &typed, &system, &say);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 10);
        hold(&mut s, &room);
        assert!(s.trigger.paused());
        room.chat(20_000);
        ticks(&mut s, 250);
        assert!(s.current.is_none(), "a side chat started a turn");
        assert_eq!(say.hushes(), 0);
        s.key(KeyEvent::Up, Instant::now());
        room.script.lock().unwrap().clear();
        assert!(is_live(&s));
        assert_eq!((room.opened(), room.closed()), (1, 0));
        ticks(&mut s, 5);
        assert!(s.current.is_none(), "the side chat started a turn after");
        room.then(80, 600);
        until_typed(&mut s, &typed, 60).expect("no turn after the hold");
        assert_eq!(typed_now(&typed), "Change the port.\n");
        assert_eq!(chat_in(&kept), 0.0, "the side chat was heard");
    }

    /// A turn being said as the key goes down is sent once the press is a
    /// hold, with nothing of what is said from the press on.
    #[test]
    fn a_hold_sends_the_turn_being_said() {
        let (room, typed, say) = (OpenMic::default(), past_held(), Say::default());
        room.then(500, 2000);
        let kept = Arc::new(Mutex::new(Vec::new()));
        let engine = Kept(Turns(vec!["I think we "], false), kept.clone());
        let system = System::default();
        let mut s = live(Box::new(engine), &room, &typed, &system, &say);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 15);
        assert!(s.current.is_some(), "no turn started");
        hold(&mut s, &room);
        assert!(s.current.is_none() && is_live(&s));
        assert_eq!(typed_now(&typed), "I think we\n");
        assert_eq!(chat_in(&kept), 0.0, "the side chat was heard");
        assert_eq!(say.held(), 0, "agents may speak in a pause");
    }

    /// The turn a hold ends goes straight to a terminal that takes it, as
    /// any other does, while live mode is paused.
    #[test]
    fn a_turn_sent_by_a_hold_goes_straight_to_its_terminal() {
        for herdr in [true, false] {
            let (room, say) = (OpenMic::default(), Say::default());
            let (typed, terminal) = straight(herdr);
            room.then(500, 2000);
            let engine = Box::new(Turns(vec!["I think we "], false));
            let mut s = live(engine, &room, &typed, &System::default(), &say);
            turn_live(&mut s, Some(true)).unwrap();
            ticks(&mut s, 15);
            assert!(s.current.is_some(), "no turn started");
            hold(&mut s, &room);
            until_sent(&mut s);
            assert!(s.trigger.paused() && is_live(&s));
            assert_eq!(terminal.got(), [(0, "I think we".to_string(), true)]);
            assert_eq!(typed_now(&typed), "");
        }
    }

    /// Where a held key would reach the typing, a hold's turn is typed, and
    /// sent, as the key comes up.
    #[test]
    fn a_turn_sent_by_a_hold_waits_for_the_key_where_it_must() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(500, 2000);
        let engine = Box::new(Turns(vec!["I think we "], false));
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 15);
        hold(&mut s, &room);
        assert_eq!(typed_now(&typed), "", "typed with the key down");
        s.key(KeyEvent::Up, Instant::now());
        assert_eq!(typed_now(&typed), "I think we\n");
        assert!(is_live(&s));
    }

    /// A press is no hold until it has lasted: what is said through a tap
    /// is in the turn it sends.
    #[test]
    fn a_turn_is_heard_through_the_tap_that_sends_it() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(500, 800);
        let kept = Arc::new(Mutex::new(Vec::new()));
        let engine = Kept(Turns(vec!["I think we "], false), kept.clone());
        let system = System::default();
        let mut s = live(Box::new(engine), &room, &typed, &system, &say);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 15);
        room.script.lock().unwrap().clear();
        room.chat(240);
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        ticks(&mut s, 2);
        s.key(KeyEvent::Up, t + Duration::from_millis(200));
        until_typed(&mut s, &typed, 12).expect("never typed");
        assert_eq!(typed_now(&typed), "I think we\n");
        assert!(chat_in(&kept) > 0.2, "{} s", chat_in(&kept));
    }

    /// The key acted on late, as a turn was being typed: what the
    /// microphone heard is cut where the key moved, not where it was acted
    /// on.
    #[test]
    fn audio_is_cut_where_the_key_moved() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        let engine = Box::new(Turns(vec![], false));
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        turn_live(&mut s, Some(true)).unwrap();
        hold(&mut s, &room);
        room.chat(400);
        let late = Duration::from_millis(40);
        s.key(KeyEvent::Up, Instant::now() - late);
        let kept = s.live.as_ref().unwrap().later.len();
        assert!((640..1280).contains(&kept), "{kept} samples kept");
    }

    /// The 5 minutes without a turn are not counted while the key is held.
    #[test]
    fn a_hold_outlasts_the_5_minutes() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        let engine = Box::new(Turns(vec![], false));
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        turn_live(&mut s, Some(true)).unwrap();
        hold(&mut s, &room);
        s.live.as_mut().unwrap().heard -= live::IDLE;
        s.tick();
        assert!(is_live(&s), "ended in a hold");
        s.key(KeyEvent::Up, Instant::now());
        s.tick();
        assert!(is_live(&s), "ended as the key came up");
    }

    /// say speaking out loud as the key comes up is not heard as you, its
    /// echo waited out as ever.
    #[test]
    fn say_s_echo_is_waited_out_after_a_hold() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(1000, 0);
        let system = System::default();
        let engine = Box::new(Turns(vec!["Agent words. "], false));
        let mut s = live(engine, &room, &typed, &system, &say);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 10);
        hold(&mut s, &room);
        System::set(&system.speaking, true);
        System::set(&system.voice, true);
        s.tick();
        assert!(s.current.is_none(), "heard over say in a hold");
        System::set(&system.speaking, false);
        s.key(KeyEvent::Up, Instant::now());
        ticks(&mut s, 1);
        assert!(s.live.as_mut().unwrap().ring.take().is_empty());
    }

    /// Esc drops the turn being said and leaves.
    #[test]
    fn esc_leaves_live_mode() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        room.then(500, 2000);
        let engine = Box::new(Turns(vec!["I think we "], false));
        let mut s = live(engine, &room, &typed, &System::default(), &say);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 15);
        s.key(KeyEvent::Escape, Instant::now());
        assert!(!is_live(&s) && s.current.is_none());
        assert_eq!((room.closed(), say.held()), (1, 0));
        ticks(&mut s, 30);
        assert_eq!(typed_now(&typed), "");
    }

    #[test]
    fn live_mode_ends_after_5_minutes_without_a_turn() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        let mut s = live(
            Box::new(Turns(vec![], false)),
            &room,
            &typed,
            &System::default(),
            &say,
        );
        turn_live(&mut s, Some(true)).unwrap();
        s.tick();
        assert!(is_live(&s));
        s.live.as_mut().unwrap().heard -= live::IDLE;
        s.tick();
        assert!(!is_live(&s));
        assert_eq!(room.closed(), 1);
    }

    #[test]
    fn live_mode_ends_as_the_screen_locks() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        let system = System::default();
        let mut s = live(Box::new(Turns(vec![], false)), &room, &typed, &system, &say);
        turn_live(&mut s, Some(true)).unwrap();
        s.tick();
        System::set(&system.locked, true);
        s.live.as_mut().unwrap().checked -= live::CHECK;
        s.tick();
        assert!(!is_live(&s));
    }

    /// A turn being said as the screen locks is dropped with live mode:
    /// nothing is heard on, and nothing typed, at a locked screen.
    #[test]
    fn a_turn_said_as_the_screen_locks_is_dropped() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        let system = System::default();
        room.then(1000, 600);
        let engine = withholding(vec!["Change the port"], " to 2255.");
        let mut s = live(engine, &room, &typed, &system, &say);
        turn_live(&mut s, Some(true)).unwrap();
        ticks(&mut s, 16);
        assert!(s.current.is_some(), "no turn started");
        System::set(&system.locked, true);
        s.live.as_mut().unwrap().checked -= live::CHECK;
        s.tick();
        assert!(!is_live(&s));
        assert!(s.current.is_none(), "the turn is heard on");
        assert_eq!(say.held(), 0);
        ticks(&mut s, 60);
        assert_eq!(typed_now(&typed), "");
    }

    /// The menu bar's switch: on, off, or flipped; not while a key or a
    /// client dictates, and no client dictates while it is on.
    #[test]
    fn live_mode_from_the_menu_bar() {
        let (room, typed, say) = (OpenMic::default(), Typed::default(), Say::default());
        let mut s = live(
            Box::new(Turns(vec![], false)),
            &room,
            &typed,
            &System::default(),
            &say,
        );
        assert_eq!(turn_live(&mut s, None), Ok(true));
        assert_eq!(turn_live(&mut s, Some(true)), Ok(true));
        assert_eq!(s.hear(Box::new(Typed::default()), 1), Err(Refusal::Busy));
        assert_eq!(turn_live(&mut s, None), Ok(false));
        assert_eq!(turn_live(&mut s, Some(false)), Ok(false));
        press(&mut s, Duration::from_millis(100));
        assert_eq!(turn_live(&mut s, Some(true)), Err(Refusal::Busy));
        assert!(!is_live(&s));
    }

    /// A client has its words as they come: at a pause, the word held
    /// too, and what follows goes on with it.
    #[test]
    fn a_pause_sends_a_client_the_word_held_and_the_rest_goes_on_with_it() {
        let mut s = session(vec!["Hello wor", "", "", "ld and "], &Typed::default());
        let client = Typed::default();
        assert_eq!(s.hear(Box::new(client.clone()), 1), Ok(()));
        s.tick();
        assert_eq!(typed_now(&client), "Hello");
        quiet_for(&mut s, english());
        s.tick();
        assert_eq!(typed_now(&client), "Hello", "a step is no pause");
        quiet_for(&mut s, english() + SETTLE);
        s.tick();
        assert_eq!(typed_now(&client), "Hello wor");
        s.tick();
        assert_eq!(typed_now(&client), "Hello world and");
        s.client_done(1);
        past_the_tail(&mut s);
        assert_eq!(typed_now(&client), "Hello world and ");
    }

    /// Any language waits out its recogniser's step, which is longer
    /// than English's where Unified hears English.
    #[test]
    fn any_language_waits_out_its_own_step() {
        let config = Config {
            sounds: false,
            history: false,
            language: Language::Any,
            ..Config::default()
        };
        let mut s = with_config(vec!["Hello world", "", ""], &Typed::default(), config);
        let client = Typed::default();
        assert_eq!(s.hear(Box::new(client.clone()), 1), Ok(()));
        s.tick();
        let any = engine::step(Language::Any);
        assert!(any >= english());
        quiet_for(&mut s, any);
        s.tick();
        assert_eq!(typed_now(&client), "Hello");
        quiet_for(&mut s, any + SETTLE);
        s.tick();
        assert_eq!(typed_now(&client), "Hello world");
    }

    /// A dictation that is typed has all its words when it is: a pause
    /// in the middle of a term of the vocabulary's splits it for a
    /// client, and not for the keyboard.
    #[test]
    fn a_pause_splits_no_term_of_a_dictation_typed() {
        let dir = tempfile::tempdir().unwrap();
        let vocabulary = dir.path().join("vocabulary.txt");
        std::fs::write(&vocabulary, "Claude Code: cloud code\n").unwrap();
        let typed = past_held();
        let mut s = session(vec!["Ask cloud", "", " code "], &typed);
        s.files.vocabulary = vocabulary;
        press(&mut s, Duration::from_millis(100));
        s.tick();
        quiet_for(&mut s, english() + SETTLE);
        s.tick();
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "Ask Claude Code ");
    }

    #[test]
    fn escape_before_the_stopping_press_is_up_drops_the_dictation() {
        let typed = Typed::default();
        let mut s = session(vec!["Hello ", "world ", "and more "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        assert!(
            s.recording.load(Ordering::SeqCst),
            "Esc is still dictation's"
        );
        s.key(KeyEvent::Escape, t);
        s.key(KeyEvent::Up, t + Duration::from_millis(50));
        assert_eq!(*typed.text.lock().unwrap(), "");
        assert!(!s.recording.load(Ordering::SeqCst));
    }

    #[test]
    fn a_dictation_is_not_typed_into_another_window() {
        let typed = Typed::default();
        *typed.front.lock().unwrap() = Some(1);
        let mut s = session(vec!["one ", "two "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        *typed.front.lock().unwrap() = Some(2);
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert!(s.current.is_none(), "still in its tail");
        assert_eq!(typed_now(&typed), "");
        assert_eq!(notice(&s), Some(Why::Window));
    }

    /// A dictation ending with another window in front, as another
    /// agent's script brings its own: its window is brought back, typed
    /// into, and the other given the front back.
    #[test]
    fn a_dictation_brings_its_window_back_and_gives_the_front_back() {
        let typed = Typed::default();
        *typed.front.lock().unwrap() = Some(1);
        *typed.windows.lock().unwrap() = vec![1, 2];
        let mut s = session(vec!["one ", "two "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        *typed.front.lock().unwrap() = Some(2);
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "one two ");
        assert_eq!(*typed.typed_in.lock().unwrap(), [Some(1)]);
        assert_eq!(*typed.raised.lock().unwrap(), [1, 2]);
        assert_eq!(typed.front(), Some(2));
        assert_eq!(notice(&s), None, "typed");
    }

    /// Its window closed meanwhile: nothing is typed, and the front is
    /// left as it is.
    #[test]
    fn a_dictation_whose_window_is_gone_is_not_typed() {
        let typed = Typed::default();
        *typed.front.lock().unwrap() = Some(1);
        *typed.windows.lock().unwrap() = vec![2];
        let mut s = session(vec!["one ", "two "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        *typed.front.lock().unwrap() = Some(2);
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "");
        assert_eq!(*typed.raised.lock().unwrap(), [1]);
        assert_eq!(typed.front(), Some(2));
        assert_eq!(notice(&s), Some(Why::Window));
    }

    /// A window that does not come to the front in time is not typed
    /// into, and the other is given the front back all the same.
    #[test]
    fn a_dictation_whose_window_stays_behind_is_not_typed() {
        let typed = Typed::default();
        *typed.front.lock().unwrap() = Some(1);
        *typed.windows.lock().unwrap() = vec![1, 2];
        typed.stays.store(true, Ordering::SeqCst);
        let mut s = session(vec!["one ", "two "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        *typed.front.lock().unwrap() = Some(2);
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "");
        assert_eq!(*typed.raised.lock().unwrap(), [1, 2]);
        assert_eq!(notice(&s), Some(Why::Window));
    }

    /// While a password is typed in another window, the dictation's is not
    /// brought back: the rest of the password would be typed into it.
    #[test]
    fn no_window_is_brought_back_over_a_password_field() {
        let typed = Typed::default();
        *typed.front.lock().unwrap() = Some(1);
        *typed.windows.lock().unwrap() = vec![1, 2];
        *typed.password_in.lock().unwrap() = Some(2);
        let mut s = session(vec!["one ", "two "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        *typed.front.lock().unwrap() = Some(2);
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "");
        assert!(typed.raised.lock().unwrap().is_empty(), "the front taken");
        assert_eq!(notice(&s), Some(Why::Secure));
    }

    /// A password field with the keyboard in the window brought back is
    /// still not typed into.
    #[test]
    fn a_password_field_in_the_window_brought_back_is_not_typed_into() {
        let typed = Typed::default();
        *typed.front.lock().unwrap() = Some(1);
        *typed.windows.lock().unwrap() = vec![1, 2];
        *typed.password_in.lock().unwrap() = Some(1);
        let mut s = session(vec!["one ", "two "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        *typed.front.lock().unwrap() = Some(2);
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "");
        assert_eq!(*typed.raised.lock().unwrap(), [1, 2]);
        assert_eq!(typed.front(), Some(2));
        assert_eq!(notice(&s), Some(Why::Secure));
        assert_eq!(s.status.lock().unwrap().notice.clone().unwrap().held, None);
    }

    /// Only the window in front as it ends counts: one left and come back
    /// to meanwhile is typed into.
    #[test]
    fn a_dictation_is_typed_into_its_window_come_back_to() {
        let typed = Typed::default();
        *typed.front.lock().unwrap() = Some(1);
        let mut s = session(vec!["one ", "two "], &typed);
        press(&mut s, Duration::from_millis(100));
        *typed.front.lock().unwrap() = Some(2);
        s.tick();
        s.tick();
        *typed.front.lock().unwrap() = Some(1);
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "one two ");
    }

    #[test]
    fn not_knowing_the_window_in_front_types_nothing() {
        let typed = Typed::default();
        *typed.front.lock().unwrap() = Some(1);
        let mut s = session(vec!["one ", "two "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        *typed.front.lock().unwrap() = None;
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert!(s.current.is_none(), "still in its tail");
        assert_eq!(typed_now(&typed), "");
        assert_eq!(notice(&s), Some(Why::Window));
    }

    /// A session that hears `script`, typing into `typed`, whose windows
    /// are `apps`, front to back, with `allowed` as dictation's apps and
    /// its history kept in `dir`.
    fn listed(
        script: Vec<&'static str>,
        typed: &Typed,
        apps: &[(i64, &'static str)],
        allowed: &[&str],
        dir: &std::path::Path,
    ) -> Session {
        typed.show(apps);
        let mut s = session(script, typed);
        s.config.apps = allowed.iter().map(|app| app.to_string()).collect();
        s.config.history = true;
        s.files.history = dir.join("history.txt");
        s
    }

    /// Tapped to start and to stop, then past its tail.
    fn tap_a_dictation(s: &mut Session) {
        press(s, Duration::from_millis(100));
        s.tick();
        s.tick();
        press(s, Duration::from_millis(50));
        past_the_tail(s);
    }

    /// With dictation's apps, a dictation started in another app, tapped
    /// or held, goes to the topmost window of theirs: brought back for it,
    /// and the front given back after.
    #[test]
    fn a_dictation_goes_to_the_apps_listed() {
        let dir = tempfile::tempdir().unwrap();
        let apps = [(2, SAFARI), (1, HERDR), (4, HERDR), (3, ZED)];
        let typed = Typed::default();
        let mut s = listed(vec!["one ", "two "], &typed, &apps, &["Herdr"], dir.path());
        tap_a_dictation(&mut s);
        assert_eq!(typed_now(&typed), "one two ");
        assert_eq!(*typed.typed_in.lock().unwrap(), [Some(1)]);
        assert_eq!(*typed.raised.lock().unwrap(), [1, 2]);
        assert_eq!(typed.front(), Some(2));
        let typed = Typed::default();
        let mut s = listed(vec!["three "], &typed, &apps, &["Zed"], dir.path());
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        ticks(&mut s, 3);
        s.key(KeyEvent::Up, t + Duration::from_secs(1));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "three ");
        assert_eq!(*typed.typed_in.lock().unwrap(), [Some(3)]);
        assert_eq!(typed.front(), Some(2));
    }

    /// One started in a window of theirs is typed there, nothing raised.
    #[test]
    fn a_dictation_in_an_app_listed_stays_there() {
        let dir = tempfile::tempdir().unwrap();
        let apps = [(4, HERDR), (2, SAFARI), (1, HERDR)];
        let typed = Typed::default();
        let mut s = listed(vec!["one ", "two "], &typed, &apps, &["Herdr"], dir.path());
        tap_a_dictation(&mut s);
        assert_eq!(typed_now(&typed), "one two ");
        assert_eq!(*typed.typed_in.lock().unwrap(), [Some(4)]);
        assert!(typed.raised.lock().unwrap().is_empty());
    }

    /// With none of them open, it is kept, and never typed into the app in
    /// front, nor where the system tells no window at all, as Wayland.
    #[test]
    fn a_dictation_with_no_app_listed_open_is_kept() {
        for apps in [&[(2, SAFARI)][..], &[]] {
            let dir = tempfile::tempdir().unwrap();
            let typed = Typed::default();
            let mut s = listed(vec!["one ", "two "], &typed, apps, &["Herdr"], dir.path());
            tap_a_dictation(&mut s);
            assert!(s.current.is_none(), "still in its tail");
            assert_eq!(typed_now(&typed), "");
            assert!(kept(&s).contains("one two"));
            let notice = s.status.lock().unwrap().notice.clone().unwrap();
            assert_eq!((notice.why, notice.kept), (Why::App, true));
        }
    }

    /// It is heard with the vocabulary of the project its window works in,
    /// though another, in another project, is in front.
    #[test]
    fn a_dictation_is_heard_with_the_vocabulary_of_the_app_listed() {
        let dir = tempfile::tempdir().unwrap();
        let (app, web) = (dir.path().join("app"), dir.path().join("web"));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&web).unwrap();
        let typed = Typed::default();
        let apps = [(2, SAFARI), (1, HERDR)];
        let mut s = listed(vec![], &typed, &apps, &["Herdr"], dir.path());
        let terms = Arc::new(Mutex::new(Vec::new()));
        s.engine = Box::new(Biased(Script(vec!["ask herder "]), terms.clone()));
        s.config.builtin_vocabulary = false;
        s.files.config = dir.path().join("config.toml");
        let web_project = format!(
            "\n[projects.{:?}]\nvocabulary = [\"Harder: herder\"]\n",
            web.to_str().unwrap()
        );
        std::fs::write(&s.files.config, project(&app) + &web_project).unwrap();
        typed.apps.lock().unwrap()[0].2 = Some(web.clone());
        typed.apps.lock().unwrap()[1].2 = Some(app.clone());
        *typed.folder.lock().unwrap() = Some(web.clone());
        tap_a_dictation(&mut s);
        assert_eq!(typed_now(&typed), "ask Herta ");
        assert_eq!(*terms.lock().unwrap(), ["Herta", "Gülsu"]);
    }

    /// Why the window says the last dictation typed nothing, if it does.
    fn notice(s: &Session) -> Option<Why> {
        s.status.lock().unwrap().notice.as_ref().map(|n| n.why)
    }

    /// A dictation that typed is no news, and nor is one that heard no
    /// speech: a tap by mistake.
    #[test]
    fn a_dictation_typed_or_unspoken_says_nothing() {
        let typed = past_held();
        let mut s = session(vec!["Hello "], &typed);
        held(&mut s);
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "Hello ");
        assert_eq!(notice(&s), None);

        let mut s = session(vec!["Okay. "], &typed);
        s.capturer = Box::new(Room);
        held(&mut s);
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "Hello ");
        assert_eq!(notice(&s), None, "the room alone");
    }

    #[test]
    fn typing_that_fails_says_so() {
        let typed = past_held();
        typed.fails.store(true, Ordering::SeqCst);
        let mut s = session(vec!["Hello "], &typed);
        held(&mut s);
        past_the_tail(&mut s);
        assert_eq!(notice(&s), Some(Why::Typing));
    }

    /// The words of a dictation not typed are kept, where history is on,
    /// and the notice says so: the menu lists them.
    #[test]
    fn a_notice_says_whether_the_words_were_kept() {
        let dir = tempfile::tempdir().unwrap();
        for history in [true, false] {
            let typed = past_held();
            typed.fails.store(true, Ordering::SeqCst);
            let mut s = session(vec!["Hello "], &typed);
            s.config.history = history;
            s.files.history = dir.path().join("history.txt");
            held(&mut s);
            past_the_tail(&mut s);
            let notice = s.status.lock().unwrap().notice.clone().unwrap();
            assert_eq!((notice.why, notice.kept), (Why::Typing, history));
        }
    }

    /// Hears what it is given, then fails as it finishes.
    struct FailsAtTheEnd(Script);
    impl Recognizer for FailsAtTheEnd {
        fn name(&self) -> &'static str {
            "fails at the end"
        }
        fn reset(&mut self) {}
        fn push(&mut self, samples: &[f32]) -> Result<String> {
            self.0.push(samples)
        }
        fn finish(&mut self) -> Result<String> {
            anyhow::bail!("the model fell over")
        }
    }

    /// A recogniser that fails as the dictation ends says so where nothing
    /// came of it; what it heard before is typed.
    #[test]
    fn a_recogniser_that_fails_at_the_end_says_so_if_nothing_came() {
        let typed = past_held();
        let mut s = session(vec![], &typed);
        s.engine = Box::new(FailsAtTheEnd(Script(vec![])));
        held(&mut s);
        past_the_tail(&mut s);
        assert_eq!(notice(&s), Some(Why::Recogniser));

        let mut s = session(vec![], &typed);
        s.engine = Box::new(FailsAtTheEnd(Script(vec!["Hello "])));
        held(&mut s);
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "Hello ");
        assert_eq!(notice(&s), None);
    }

    /// Fails as it hears.
    struct Fails;
    impl Recognizer for Fails {
        fn name(&self) -> &'static str {
            "fails"
        }
        fn reset(&mut self) {}
        fn push(&mut self, _samples: &[f32]) -> Result<String> {
            anyhow::bail!("the model fell over")
        }
        fn finish(&mut self) -> Result<String> {
            Ok(String::new())
        }
    }

    /// One that fails while you speak ends the dictation, and says why.
    #[test]
    fn a_recogniser_that_fails_while_you_speak_says_so() {
        let typed = past_held();
        let mut s = session(vec![], &typed);
        s.engine = Box::new(Fails);
        s.key(KeyEvent::Down, Instant::now());
        s.tick();
        assert!(s.current.is_none(), "it went on");
        assert_eq!(notice(&s), Some(Why::Recogniser));
    }

    /// A microphone that sends exact zeros, as a muted one does.
    struct Muted;
    impl Capturer for Muted {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            Ok(Box::new(Muted))
        }
    }
    impl Recorded for Muted {
        fn take_new(&mut self) -> Result<Vec<f32>> {
            Ok(vec![0.0; 1280])
        }
        fn stop(self: Box<Self>) -> Result<Vec<f32>> {
            Ok(vec![0.0; 1280])
        }
        fn cancel(self: Box<Self>) {}
        fn zeros(&self) -> bool {
            true
        }
    }

    /// A microphone that sent only exact zeros heard nothing, and says so,
    /// so it does not look as if callbox missed you.
    #[test]
    fn a_microphone_that_sent_only_zeros_says_so() {
        let typed = past_held();
        let mut s = session(vec![], &typed);
        s.capturer = Box::new(Muted);
        held(&mut s);
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "");
        assert_eq!(notice(&s), Some(Why::Silence));
    }

    /// Each notice is told, numbered on from the last, so the same one
    /// twice is told twice; the next dictation clears it.
    #[test]
    fn each_notice_is_told_and_numbered_and_the_next_dictation_clears_it() {
        let told = Arc::new(AtomicUsize::new(0));
        let count = told.clone();
        let typed = past_held();
        typed.fails.store(true, Ordering::SeqCst);
        let mut s = session(vec![], &typed).telling(Changed::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        s.engine = Box::new(Script(vec!["Hello "]));
        held(&mut s);
        let before = told.load(Ordering::SeqCst);
        past_the_tail(&mut s);
        assert!(told.load(Ordering::SeqCst) > before, "not told");
        let first = s.status.lock().unwrap().notice.clone().unwrap().n;
        s.engine = Box::new(Script(vec!["Hello "]));
        held(&mut s);
        past_the_tail(&mut s);
        let second = s.status.lock().unwrap().notice.clone().unwrap().n;
        assert!(second > first, "{second} after {first}");
        s.key(KeyEvent::Down, Instant::now());
        assert_eq!(notice(&s), None, "a dictation started");
    }

    /// Secure input lasting, as the watch would say, held by `app`.
    fn lasting(secure: &Secure, app: Option<&str>) {
        secure.set(Some(Held {
            app: app.map(str::to_string),
        }));
    }

    /// While secure input lasts the key starts no dictation, as Esc could
    /// not cancel it nor could it be typed, and says why; its release, and
    /// any key meanwhile, go with it. Once let go, the key starts one.
    #[test]
    fn the_key_starts_no_dictation_while_secure_input_lasts() {
        let typed = past_held();
        let secure = Secure::default();
        let mut s = session(vec!["Hello "], &typed).securing(secure.clone());
        lasting(&secure, Some("iTerm2"));
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        assert!(s.current.is_none() && !s.trigger.recording(), "it started");
        assert!(!s.recording.load(Ordering::SeqCst));
        let notice = s.status.lock().unwrap().notice.clone().unwrap();
        assert_eq!(
            (notice.why, notice.held.as_deref(), notice.kept),
            (
                Why::Blocked,
                Some("iTerm2 has Secure Keyboard Entry on"),
                false
            )
        );
        s.key(KeyEvent::Other, t);
        s.key(KeyEvent::Up, t + Duration::from_millis(100));
        s.key(KeyEvent::Down, t + Duration::from_millis(300));
        s.key(KeyEvent::Up, t + Duration::from_millis(400));
        assert!(
            s.current.is_none() && !s.trigger.recording(),
            "a tap started one"
        );
        assert!(!is_live(&s), "a double tap turned live mode on");

        secure.set(None);
        held(&mut s);
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "Hello ");
    }

    /// A dictation already running as it comes to last is the key's to
    /// stop all the same; typed under it, the notice names who holds it.
    #[test]
    fn a_dictation_under_way_as_secure_input_lasts_is_stopped_by_the_key() {
        let typed = past_held();
        let secure = Secure::default();
        let mut s = session(vec!["Hello "], &typed).securing(secure.clone());
        press(&mut s, Duration::from_millis(100));
        s.tick();
        lasting(&secure, None);
        typed.password.store(true, Ordering::SeqCst);
        press(&mut s, Duration::from_millis(80));
        assert!(stopped(&s), "the key did not stop it");
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "");
        let notice = s.status.lock().unwrap().notice.clone().unwrap();
        assert_eq!(
            (notice.why, notice.held.as_deref()),
            (Why::Secure, Some("another app has secure input on"))
        );
    }

    /// Nothing was typed, so Esc leaves nothing behind, not even the
    /// space a finished dictation ends with.
    #[test]
    fn escape_drops_the_dictation() {
        let typed = past_held();
        let mut s = session(vec!["Hello ", "world "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        s.key(KeyEvent::Escape, Instant::now());
        assert_eq!(typed_now(&typed), "");
        assert!(!s.trigger.recording());
        assert!(s.current.is_none());
        assert_eq!(notice(&s), None, "Esc says it all");
    }

    #[test]
    fn a_shortcut_types_nothing() {
        let typed = Typed::default();
        let mut s = session(vec!["oops "], &typed);
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.key(KeyEvent::Other, t);
        s.key(KeyEvent::Up, t + Duration::from_millis(100));
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "");
    }

    /// What a session does to say: how many dictations hold it, and how
    /// often it has been hushed.
    #[derive(Clone, Default)]
    struct Say {
        holding: Arc<AtomicUsize>,
        hushes: Arc<AtomicUsize>,
    }

    impl Say {
        /// How many dictations hold it now.
        fn held(&self) -> usize {
            self.holding.load(Ordering::SeqCst)
        }

        fn hushes(&self) -> usize {
            self.hushes.load(Ordering::SeqCst)
        }

        fn hush(&self) -> impl Fn() -> Box<dyn Hush> + Send + 'static {
            let say = self.clone();
            move || {
                say.holding.fetch_add(1, Ordering::SeqCst);
                Box::new(Holds(say.clone()))
            }
        }
    }

    /// One dictation's hold on say.
    struct Holds(Say);

    impl Hush for Holds {
        fn hush(&self) {
            self.0.hushes.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Drop for Holds {
        fn drop(&mut self) {
            self.0.holding.fetch_sub(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn a_tap_hushes_say_once_and_a_shortcut_not_at_all() {
        let say = Say::default();
        let typed = Typed::default();
        let mut s = session(vec![], &typed).hushing(say.hush());
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.tick();
        s.key(KeyEvent::Other, t);
        s.key(KeyEvent::Up, t + Duration::from_millis(90));
        assert_eq!(say.hushes(), 0, "a shortcut hushed say");
        press(&mut s, Duration::from_millis(100));
        std::thread::sleep(ANNOUNCE);
        s.tick();
        s.tick();
        assert_eq!(say.hushes(), 1, "a tap hushes say once");
    }

    #[test]
    fn a_shortcut_holds_say_only_until_it_is_known_to_be_one() {
        let say = Say::default();
        let mut s = session(vec![], &Typed::default()).hushing(say.hush());
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        assert_eq!(say.held(), 1, "as the key goes down");
        s.key(KeyEvent::Other, t);
        assert_eq!(say.held(), 0, "once it is a shortcut");
        s.key(KeyEvent::Up, t + Duration::from_millis(90));
        assert_eq!(say.hushes(), 0);
    }

    /// A microphone that takes `delay` to open, as the Studio Display's
    /// takes 400 ms, and notes how many dictations held say as it did.
    struct SlowMic {
        delay: Duration,
        say: Say,
        held_as_opening: Arc<Mutex<Option<usize>>>,
    }

    impl Capturer for SlowMic {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            *self.held_as_opening.lock().unwrap() = Some(self.say.held());
            std::thread::sleep(self.delay);
            Ok(Box::new(Quiet::default()))
        }
    }

    fn with_mic(mic: SlowMic, say: &Say) -> Session {
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        with_capturer(vec![], &Typed::default(), config, Box::new(mic)).hushing(say.hush())
    }

    /// Nothing an agent says while the microphone opens starts over the
    /// first word: say is held as the key goes down, before it opens.
    #[test]
    fn say_is_held_as_the_key_goes_down_before_the_microphone_opens() {
        let say = Say::default();
        let held = Arc::new(Mutex::new(None));
        let mic = SlowMic {
            delay: Duration::ZERO,
            say: say.clone(),
            held_as_opening: held.clone(),
        };
        let mut s = with_mic(mic, &say);
        s.key(KeyEvent::Down, Instant::now());
        assert_eq!(*held.lock().unwrap(), Some(1), "held as it opened");
        assert_eq!(say.hushes(), 0, "hushed before the press is a dictation");
    }

    /// The press has lasted `ANNOUNCE` by the time a slow microphone is
    /// open: say is hushed at the first tick, not `ANNOUNCE` later.
    #[test]
    fn say_is_hushed_once_the_press_has_lasted_announce_however_long_the_microphone_took() {
        let say = Say::default();
        let mic = SlowMic {
            delay: ANNOUNCE + Duration::from_millis(50),
            say: say.clone(),
            held_as_opening: Arc::default(),
        };
        let mut s = with_mic(mic, &say);
        s.key(KeyEvent::Down, Instant::now());
        s.tick();
        assert_eq!(say.hushes(), 1, "hushed at the first tick");
    }

    /// The other key of a shortcut, pressed while a slow microphone
    /// opens, waits in the queue behind the press: it is seen before the
    /// tick after the press decides whether to hush say.
    #[test]
    fn a_shortcut_pressed_while_the_microphone_opens_hushes_say_never() {
        let say = Say::default();
        let mic = SlowMic {
            delay: ANNOUNCE + Duration::from_millis(50),
            say: say.clone(),
            held_as_opening: Arc::default(),
        };
        let (tx, _thread) = running(with_mic(mic, &say));
        let t = Instant::now();
        tx.send(Event::Key(KeyEvent::Down, t)).unwrap();
        tx.send(Event::Key(KeyEvent::Other, t + Duration::from_millis(20)))
            .unwrap();
        assert!(within_10s(|| say.held() == 1), "the press never held say");
        assert!(within_10s(|| say.held() == 0), "the shortcut never let go");
        assert_eq!(say.hushes(), 0, "a shortcut hushed say");
    }

    #[test]
    fn say_waits_for_a_tapped_dictation_until_it_is_typed() {
        let say = Say::default();
        let typed = Typed::default();
        let mut s = session(vec!["Hello "], &typed).hushing(say.hush());
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.key(KeyEvent::Other, t);
        s.key(KeyEvent::Up, t + Duration::from_millis(90));
        assert_eq!(say.held(), 0, "a shortcut kept say waiting");
        press(&mut s, Duration::from_millis(100));
        s.tick();
        assert_eq!(say.held(), 1, "while it records");
        press(&mut s, Duration::from_millis(50));
        assert_eq!(say.held(), 1, "in its tail");
        past_the_tail(&mut s);
        assert_eq!(*typed.text.lock().unwrap(), "Hello ");
        assert_eq!(say.held(), 0, "once it is typed");
    }

    #[test]
    fn say_waits_for_a_held_dictation_until_its_tail_has_passed() {
        let say = Say::default();
        let typed = Typed::default();
        let mut s = session(vec!["Hello "], &typed).hushing(say.hush());
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        std::thread::sleep(ANNOUNCE);
        s.tick();
        assert_eq!(say.held(), 1, "while it records");
        s.key(KeyEvent::Up, t + Duration::from_secs(2));
        assert_eq!(say.held(), 1, "in its tail");
        past_the_tail(&mut s);
        assert_eq!(*typed.text.lock().unwrap(), "Hello ");
        assert_eq!(say.held(), 0);
    }

    #[test]
    fn say_waits_for_a_dictation_until_it_is_cancelled() {
        let say = Say::default();
        let typed = Typed::default();
        let mut s = session(vec!["Hello "], &typed).hushing(say.hush());
        press(&mut s, Duration::from_millis(100));
        s.tick();
        assert_eq!(say.held(), 1);
        s.key(KeyEvent::Escape, Instant::now());
        assert_eq!(say.held(), 0);
    }

    /// A recording that fails once it has started.
    struct Unplugged;
    impl Capturer for Unplugged {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            Ok(Box::new(Unplugged))
        }
    }
    impl Recorded for Unplugged {
        fn take_new(&mut self) -> Result<Vec<f32>> {
            anyhow::bail!("unplugged")
        }
        fn stop(self: Box<Self>) -> Result<Vec<f32>> {
            Ok(Vec::new())
        }
        fn cancel(self: Box<Self>) {}
    }

    #[test]
    fn say_waits_for_a_dictation_until_it_fails() {
        let say = Say::default();
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        let typed = Typed::default();
        let mut s = with_capturer(vec![], &typed, config, Box::new(Unplugged)).hushing(say.hush());
        press(&mut s, Duration::from_millis(100));
        assert_eq!(say.held(), 1);
        s.tick();
        assert!(!s.trigger.recording(), "it failed");
        assert_eq!(say.held(), 0);
    }

    #[test]
    fn say_waits_for_a_client_s_dictation_until_its_words_are_sent_back() {
        let say = Say::default();
        let keyboard = Typed::default();
        let s = session(vec!["Hello "], &keyboard).hushing(say.hush());
        let (tx, _thread) = running(s);
        let client = Typed::default();
        assert!(hear(&tx, &client, 1));
        assert_eq!(say.held(), 1);
        tx.send(Event::ClientDone(1)).unwrap();
        assert!(within_10s(|| say.held() == 0), "say still waits");
        assert_eq!(*client.text.lock().unwrap(), "Hello ");
    }

    /// Hears nothing, and panics at the first sound.
    struct Panics;
    impl Recognizer for Panics {
        fn name(&self) -> &'static str {
            "panics"
        }
        fn reset(&mut self) {}
        fn push(&mut self, _samples: &[f32]) -> Result<String> {
            panic!("recogniser bug")
        }
        fn finish(&mut self) -> Result<String> {
            Ok(String::new())
        }
    }

    #[test]
    fn a_session_that_panics_lets_say_go() {
        let say = Say::default();
        let mut s = session(vec![], &Typed::default()).hushing(say.hush());
        s.engine = Box::new(Panics);
        let (tx, thread) = running(s);
        let t = Instant::now();
        tx.send(Event::Key(KeyEvent::Down, t)).unwrap();
        tx.send(Event::Key(KeyEvent::Up, t + Duration::from_millis(100)))
            .unwrap();
        assert!(within_10s(|| thread.is_finished()), "it never panicked");
        assert_eq!(say.held(), 0);
    }

    /// Past a held key a stopped dictation is typed as its tail ends,
    /// whether or not the stopping press is up: Esc meanwhile is the
    /// app's, and drops nothing.
    #[test]
    fn past_a_held_key_esc_in_the_tail_is_the_apps() {
        let typed = past_held();
        let mut s = session(vec!["Hello ", "world ", "and more "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        assert_eq!(typed_now(&typed), "");
        assert!(
            !s.recording.load(Ordering::SeqCst),
            "Esc is no longer dictation's"
        );
        s.key(KeyEvent::Escape, t);
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "Hello world and more ");
    }

    #[test]
    fn a_finished_dictation_is_kept_even_if_not_typed_and_a_cancelled_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.txt");
        let typed = Typed::default();
        *typed.front.lock().unwrap() = Some(1);
        let config = Config {
            sounds: false,
            ..Config::default()
        };
        let mut s = Session::new(
            config,
            Files {
                vocabulary: PathBuf::from("/nonexistent/vocabulary.txt"),
                config: PathBuf::from("/nonexistent/config.toml"),
                history: path.clone(),
            },
            Box::new(Script(vec!["kept ", "though ", "not typed "])),
            Box::new(Silence),
            Box::new(typed.clone()),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Status::default())),
        );
        press(&mut s, Duration::from_millis(100));
        s.tick();
        *typed.front.lock().unwrap() = Some(2);
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(*typed.text.lock().unwrap(), "");
        let kept = history::load(&path);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].text, "kept though not typed");

        press(&mut s, Duration::from_millis(100));
        s.key(KeyEvent::Escape, Instant::now());
        assert_eq!(history::load(&path).len(), 1);
    }

    #[test]
    fn the_speakers_go_down_with_the_key_until_the_stop() {
        let speakers = Speakers::default();
        let mut s = lowering(&speakers, 10);
        s.key(KeyEvent::Down, Instant::now());
        assert_eq!(speakers.lowered(), Some(0.1));
        s.key(KeyEvent::Up, Instant::now());
        s.tick();
        assert_eq!(speakers.lowered(), Some(0.1), "a tap keeps dictating");
        press(&mut s, Duration::from_millis(50));
        assert_eq!(speakers.lowered(), None);
    }

    /// Music fades as the key goes down, not once the microphone is open,
    /// so the first word is not heard over it.
    #[test]
    fn the_speakers_go_down_before_the_microphone_opens() {
        let speakers = Speakers::default();
        let mut s = lowering(&speakers, 50);
        s.key(KeyEvent::Down, Instant::now());
        assert_eq!(speakers.lowered_as_recording(), Some(Some(0.5)));
    }

    #[test]
    fn esc_turns_the_speakers_back_up() {
        let speakers = Speakers::default();
        let mut s = lowering(&speakers, 0);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        assert_eq!(speakers.lowered(), Some(0.0));
        s.key(KeyEvent::Escape, Instant::now());
        assert_eq!(speakers.lowered(), None);
    }

    #[test]
    fn a_shortcut_turns_the_speakers_back_up_at_once() {
        let speakers = Speakers::default();
        let mut s = lowering(&speakers, 10);
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.key(KeyEvent::Other, t);
        assert_eq!(speakers.lowered(), None);
    }

    #[test]
    fn a_volume_of_100_leaves_the_speakers_alone() {
        let speakers = Speakers::default();
        let mut s = lowering(&speakers, 100);
        s.key(KeyEvent::Down, Instant::now());
        assert_eq!(speakers.lowered(), None);
    }

    #[test]
    fn the_session_ends_with_its_senders() {
        let typed = Typed::default();
        let s = session(vec![], &typed);
        let (tx, rx) = channel();
        drop(tx);
        s.run(rx);
    }

    /// `s` running on a thread of its own, and what reaches it.
    fn running(s: Session) -> (Sender<Event>, std::thread::JoinHandle<()>) {
        let (tx, rx) = channel();
        (tx, std::thread::spawn(move || s.run(rx)))
    }

    /// Whether `done` comes true within 10 s: soon, but a loaded machine
    /// may be slow to get there.
    pub(crate) fn within_10s(mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    /// Asks the session on `tx` to hear `client` as dictation `id`;
    /// whether it started.
    fn hear(tx: &Sender<Event>, client: &Typed, id: u64) -> bool {
        let (started, answer) = channel();
        let client = Box::new(client.clone());
        tx.send(Event::Hear {
            client,
            id,
            started,
        })
        .unwrap();
        answer.recv().unwrap().is_ok()
    }

    #[test]
    fn off_cancels_the_dictation_and_ends_the_session() {
        let typed = Typed::default();
        let s = session(vec!["kept ", "dropped "], &typed);
        let status = s.status.clone();
        let (tx, thread) = running(s);
        tx.send(Event::Key(KeyEvent::Down, Instant::now())).unwrap();
        std::thread::sleep(ANNOUNCE + Duration::from_millis(100));
        tx.send(Event::Off).unwrap();
        assert!(within_10s(|| thread.is_finished()), "the session ran on");
        assert_eq!(*typed.text.lock().unwrap(), "");
        let status = status.lock().unwrap();
        assert_eq!(status.dictations, 0, "stopped, not cancelled");
        assert!(!status.recording);
    }

    #[test]
    fn a_hear_dictation_types_into_its_client_and_not_the_keyboard() {
        let keyboard = Typed::default();
        let client = Typed::default();
        let (tx, _thread) = running(session(vec!["Hello ", "world "], &keyboard));
        assert!(hear(&tx, &client, 1));
        assert!(within_10s(|| *client.text.lock().unwrap() == "Hello world"));
        assert_eq!(*keyboard.text.lock().unwrap(), "");
        tx.send(Event::ClientDone(1)).unwrap();
        assert!(within_10s(|| client.text.lock().unwrap().ends_with(' ')));
        assert_eq!(*client.text.lock().unwrap(), "Hello world ");
        assert_eq!(*keyboard.text.lock().unwrap(), "");
        assert!(
            within_10s(|| Arc::strong_count(&client.text) == 1),
            "the client is still held"
        );
    }

    /// A client gone away: it takes nothing.
    struct Gone;
    impl Output for Gone {
        fn front(&self) -> Option<i64> {
            Some(0)
        }
        fn secure(&self) -> bool {
            false
        }
        fn type_text(&mut self, _text: &str) -> Result<()> {
            anyhow::bail!("gone")
        }
    }

    #[test]
    fn a_client_that_takes_no_more_ends_its_dictation_as_esc_does() {
        let keyboard = Typed::default();
        let s = session(vec!["Hello "], &keyboard);
        let status = s.status.clone();
        let (tx, _thread) = running(s);
        let (started, answer) = channel();
        let client = Box::new(Gone);
        tx.send(Event::Hear {
            client,
            id: 1,
            started,
        })
        .unwrap();
        assert_eq!(answer.recv().unwrap(), Ok(()));
        assert!(within_10s(|| !status.lock().unwrap().recording));
        assert_eq!(
            status.lock().unwrap().dictations,
            0,
            "stopped, not cancelled"
        );
        assert_eq!(*keyboard.text.lock().unwrap(), "");
    }

    #[test]
    fn a_hear_nobody_waits_for_is_cancelled() {
        let (tx, _thread) = running(session(vec![], &Typed::default()));
        let (started, answer) = channel();
        drop(answer);
        let client = Box::new(Typed::default());
        tx.send(Event::Hear {
            client,
            id: 1,
            started,
        })
        .unwrap();
        assert!(hear(&tx, &Typed::default(), 2), "the first still runs");
    }

    #[test]
    fn hear_is_refused_while_a_dictation_runs_and_a_stale_client_done_does_nothing() {
        let keyboard = Typed::default();
        let s = session(vec!["one ", "two "], &keyboard);
        let status = s.status.clone();
        let (tx, _thread) = running(s);
        let t = Instant::now();
        tx.send(Event::Key(KeyEvent::Down, t)).unwrap();
        assert!(!hear(&tx, &Typed::default(), 7), "heard over the key");
        tx.send(Event::ClientDone(7)).unwrap();
        // Answered after the `ClientDone`, so that was handled first.
        assert!(!hear(&tx, &Typed::default(), 8));
        assert_eq!(status.lock().unwrap().dictations, 0, "the key's stopped");
        tx.send(Event::Key(KeyEvent::Up, t + HOLD)).unwrap();
        assert!(within_10s(|| keyboard.text.lock().unwrap().ends_with(' ')));
        assert_eq!(*keyboard.text.lock().unwrap(), "one two ");
        tx.send(Event::ClientDone(7)).unwrap();
        tx.send(Event::Key(KeyEvent::Down, Instant::now())).unwrap();
        assert!(within_10s(|| status.lock().unwrap().recording));
    }

    /// Enter pressed in the client's terminal is no shortcut: it cancels
    /// nothing. The key stops the dictation as a tap would, and Esc
    /// cancels it.
    #[test]
    fn a_client_dictation_ignores_other_keys_but_the_key_and_esc() {
        let keyboard = Typed::default();
        let s = session(vec!["Hello ", "world "], &keyboard);
        let status = s.status.clone();
        let (tx, _thread) = running(s);
        let client = Typed::default();
        assert!(hear(&tx, &client, 1));
        tx.send(Event::Key(KeyEvent::Other, Instant::now()))
            .unwrap();
        assert!(within_10s(|| *client.text.lock().unwrap() == "Hello world"));
        assert!(status.lock().unwrap().recording, "cancelled by another key");

        let t = Instant::now();
        tx.send(Event::Key(KeyEvent::Down, t)).unwrap();
        tx.send(Event::Key(KeyEvent::Up, t + Duration::from_millis(50)))
            .unwrap();
        assert!(
            within_10s(|| Arc::strong_count(&client.text) == 1),
            "the key did not stop it"
        );
        assert_eq!(*client.text.lock().unwrap(), "Hello world ");
        assert_eq!(status.lock().unwrap().dictations, 1);

        let cancelled = Typed::default();
        assert!(hear(&tx, &cancelled, 2));
        tx.send(Event::Key(KeyEvent::Escape, Instant::now()))
            .unwrap();
        assert!(
            within_10s(|| Arc::strong_count(&cancelled.text) == 1),
            "Esc did not cancel it"
        );
        assert_eq!(
            status.lock().unwrap().dictations,
            1,
            "cancelled, not stopped"
        );
        assert_eq!(*keyboard.text.lock().unwrap(), "");
    }

    /// A microphone that will not open.
    pub(crate) struct Deaf;
    impl Capturer for Deaf {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            anyhow::bail!("no microphone")
        }
    }

    /// A client is told the microphone would not open, not that listen is
    /// busy; and the key it pressed is up again, so the next one is heard.
    #[test]
    fn a_hear_the_microphone_refuses_says_why() {
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        let mut s = with_capturer(vec![], &Typed::default(), config, Box::new(Deaf));
        let unrecorded = Err(Refusal::Unrecorded("cannot record: no microphone".into()));
        assert_eq!(s.hear(Box::new(Typed::default()), 1), unrecorded);
        assert_eq!(s.hear(Box::new(Typed::default()), 2), unrecorded);
        assert!(!s.trigger.key_down());
    }

    /// Records a word, then silence, and notes when its recording was
    /// stopped, or that it was cancelled.
    #[derive(Clone, Default)]
    struct Tape {
        stopped: Arc<Mutex<Option<Instant>>>,
        cancelled: Arc<AtomicBool>,
        /// This recording's word is said.
        said: bool,
    }

    impl Tape {
        fn stopped(&self) -> Option<Instant> {
            *self.stopped.lock().unwrap()
        }

        fn cancelled(&self) -> bool {
            self.cancelled.load(Ordering::SeqCst)
        }
    }

    impl Capturer for Tape {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            Ok(Box::new(self.clone()))
        }
    }

    impl Recorded for Tape {
        fn take_new(&mut self) -> Result<Vec<f32>> {
            Ok(take(&mut self.said))
        }
        fn stop(self: Box<Self>) -> Result<Vec<f32>> {
            *self.stopped.lock().unwrap() = Some(Instant::now());
            Ok(Vec::new())
        }
        fn cancel(self: Box<Self>) {
            self.cancelled.store(true, Ordering::SeqCst);
        }
    }

    fn taped(script: Vec<&'static str>, typed: &Typed, tape: &Tape) -> Session {
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        with_capturer(script, typed, config, Box::new(tape.clone()))
    }

    /// A dictation held for 2 s, heard for one tick, and let go now.
    fn held(s: &mut Session) {
        s.key(KeyEvent::Down, Instant::now() - Duration::from_secs(2));
        s.tick();
        s.key(KeyEvent::Up, Instant::now());
    }

    /// As if the tail of the dictation stopped had passed: it ends at this
    /// tick.
    fn past_the_tail(s: &mut Session) {
        if let Some(stopped) = s.current.as_mut().and_then(|d| d.stopped.as_mut()) {
            *stopped -= tail::BASE;
        }
        s.tick();
    }

    fn typed_now(typed: &Typed) -> String {
        typed.text.lock().unwrap().clone()
    }

    #[test]
    fn a_dictation_records_on_for_the_tail_after_the_key_comes_up() {
        let tape = Tape::default();
        let typed = Typed::default();
        let mut s = taped(vec!["Hello ", "world ", "again "], &typed, &tape);
        held(&mut s);
        assert_eq!(tape.stopped(), None, "stopped at the key");
        s.tick();
        assert_eq!(typed_now(&typed), "", "typed in its tail");
        past_the_tail(&mut s);
        assert!(tape.stopped().is_some(), "the tail never ended");
        assert_eq!(typed_now(&typed), "Hello world again ");
        assert_eq!(s.status.lock().unwrap().dictations, 1);
    }

    /// The session ends the tail on its own, once it has passed, with no
    /// event to wake it, and never before. How soon after is held by the
    /// next test, without a clock: a loaded machine wakes a thread late.
    #[test]
    fn the_tail_ends_on_time_without_another_event() {
        let tape = Tape::default();
        let typed = Typed::default();
        let (tx, _thread) = running(taped(vec!["Hello "], &typed, &tape));
        let up = Instant::now();
        tx.send(Event::Key(KeyEvent::Down, up - HOLD)).unwrap();
        tx.send(Event::Key(KeyEvent::Up, up)).unwrap();
        assert!(
            within_10s(|| tape.stopped().is_some()),
            "the tail never ended"
        );
        let after = tape.stopped().unwrap() - up;
        assert!(after >= tail::BASE, "stopped {after:?} after the key");
        assert!(within_10s(|| typed_now(&typed) == "Hello "));
    }

    /// The session waits a poll at most for its next tick, and in a tail
    /// only until the base tail has passed, so the tail ends then, not at
    /// the poll after.
    #[test]
    fn a_tail_is_waited_for_to_its_end() {
        let mut s = taped(vec![], &Typed::default(), &Tape::default());
        assert_eq!(s.wait(Instant::now()), Duration::MAX, "nothing records");
        held(&mut s);
        let stopped = s.current.as_ref().and_then(|d| d.stopped).unwrap();
        assert_eq!(s.wait(stopped), POLL, "more than a poll to go");
        let left = POLL / 2;
        assert_eq!(s.wait(stopped + tail::BASE - left), left);
        // Speech may run into its end and hold the tail open.
        assert_eq!(s.wait(stopped + tail::BASE), POLL, "past the base");
    }

    /// Idle, nothing wakes the session but an event: no clock, but for
    /// the one that lets the last dictation go. Live mode polls its
    /// microphone.
    #[test]
    fn an_idle_session_waits_for_an_event() {
        let mut s = taped(vec!["Hello "], &Typed::default(), &Tape::default());
        assert_eq!(s.wait(Instant::now()), Duration::MAX);
        let ended = Instant::now();
        s.last = Some(Last {
            text: String::new(),
            front: None,
            touches: 0,
            ended,
        });
        let wait = s.wait(ended);
        assert!(wait > JOINS && wait <= JOINS + POLL, "{wait:?}");
        s.last = None;
        s.begin_live(Box::new(live::Relay::default()));
        assert_eq!(s.wait(Instant::now()), POLL);
    }

    #[test]
    fn a_cancel_has_no_tail() {
        let tape = Tape::default();
        let mut s = taped(vec![], &Typed::default(), &tape);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.key(KeyEvent::Escape, Instant::now());
        assert!(tape.cancelled() && s.current.is_none(), "Esc");

        let tape = Tape::default();
        let mut s = taped(vec![], &Typed::default(), &tape);
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.key(KeyEvent::Other, t);
        assert!(tape.cancelled() && s.current.is_none(), "a shortcut");
    }

    #[test]
    fn a_client_s_dictation_records_on_for_the_tail_too() {
        let tape = Tape::default();
        let keyboard = Typed::default();
        let mut s = taped(vec!["Hello ", "world "], &keyboard, &tape);
        let client = Typed::default();
        assert_eq!(s.hear(Box::new(client.clone()), 1), Ok(()));
        s.tick();
        s.client_done(1);
        assert_eq!(tape.stopped(), None, "stopped at once");
        assert_eq!(typed_now(&client), "Hello");
        let another = s.hear(Box::new(Typed::default()), 2);
        assert_eq!(another, Err(Refusal::Busy), "heard over the tail");
        past_the_tail(&mut s);
        assert!(tape.stopped().is_some());
        assert_eq!(typed_now(&client), "Hello world ");
        assert_eq!(typed_now(&keyboard), "");
    }

    /// A press during the tail ends that dictation there and then, and
    /// starts the next.
    #[test]
    fn a_press_in_the_tail_ends_that_dictation_and_starts_the_next() {
        let typed = past_held();
        let tape = Tape::default();
        let mut s = taped(vec!["Hello ", "world "], &typed, &tape);
        held(&mut s);
        s.key(KeyEvent::Down, Instant::now());
        assert!(tape.stopped().is_some(), "the first still records");
        assert_eq!(typed_now(&typed), "Hello world ");
        assert!(s.trigger.recording());
        assert!(s.current.as_ref().is_some_and(|d| d.stopped.is_none()));
    }

    /// Where the key reaches the typing, the dictation a press ended in its
    /// tail waits for the key to come up, and is typed before the next.
    #[test]
    fn a_press_in_the_tail_types_that_dictation_at_its_release_before_the_next() {
        let typed = Typed::default();
        let mut s = session(vec!["Hello ", "world "], &typed);
        held(&mut s);
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        assert_eq!(typed_now(&typed), "", "typed with the key down");
        assert!(s.recording.load(Ordering::SeqCst));
        s.engine = Box::new(Script(vec!["Next "]));
        s.tick();
        s.key(KeyEvent::Up, t + Duration::from_millis(100));
        assert_eq!(typed_now(&typed), "Hello world ");
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "Hello world Next ");
    }

    /// Turning listen off in the tail ends the dictation there, typed, as
    /// it would have been at the key.
    #[test]
    fn off_in_the_tail_ends_the_dictation_typed() {
        let typed = Typed::default();
        let s = session(vec!["Hello ", "world "], &typed);
        let status = s.status.clone();
        let (tx, thread) = running(s);
        let up = Instant::now();
        tx.send(Event::Key(KeyEvent::Down, up - HOLD)).unwrap();
        tx.send(Event::Key(KeyEvent::Up, up)).unwrap();
        tx.send(Event::Off).unwrap();
        assert!(within_10s(|| thread.is_finished()), "the session ran on");
        assert_eq!(typed_now(&typed), "Hello world ");
        assert_eq!(status.lock().unwrap().dictations, 1);
    }

    /// Records the room for its first take, then speech for as long as
    /// it is taken, and notes when it was stopped.
    #[derive(Clone, Default)]
    struct Talker {
        takes: Arc<AtomicUsize>,
        stopped: Arc<Mutex<Option<Instant>>>,
    }

    impl Capturer for Talker {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            Ok(Box::new(self.clone()))
        }
    }

    impl Recorded for Talker {
        fn take_new(&mut self) -> Result<Vec<f32>> {
            let mut seed = self.takes.fetch_add(1, Ordering::SeqCst) as u32 + 1;
            Ok(match seed {
                1 => crate::audio::speech::tests::noise(1000, -60.0, &mut seed),
                _ => crate::audio::speech::tests::noise(80, -20.0, &mut seed),
            })
        }
        fn stop(self: Box<Self>) -> Result<Vec<f32>> {
            *self.stopped.lock().unwrap() = Some(Instant::now());
            Ok(Vec::new())
        }
        fn cancel(self: Box<Self>) {}
    }

    /// Still talking as the key comes up: the dictation records on past
    /// its base tail, until speech stops or the longest tail.
    #[test]
    fn speech_going_on_at_the_key_records_on_past_the_base_tail() {
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        let talker = Talker::default();
        let mut s = with_capturer(
            vec!["Hello "],
            &Typed::default(),
            config,
            Box::new(talker.clone()),
        );
        held(&mut s);
        s.tick();
        past_the_tail(&mut s);
        assert!(talker.stopped.lock().unwrap().is_none(), "at the base tail");
        if let Some(stopped) = s.current.as_mut().and_then(|d| d.stopped.as_mut()) {
            *stopped -= tail::LONGEST;
        }
        s.tick();
        assert!(talker.stopped.lock().unwrap().is_some(), "past the longest");
    }

    /// Hears nothing, and counts the samples it was given.
    #[derive(Clone, Default)]
    struct Counted(Arc<AtomicUsize>);

    impl Recognizer for Counted {
        fn name(&self) -> &'static str {
            "counted"
        }
        fn reset(&mut self) {}
        fn push(&mut self, samples: &[f32]) -> Result<String> {
            self.0.fetch_add(samples.len(), Ordering::SeqCst);
            Ok(String::new())
        }
        fn finish(&mut self) -> Result<String> {
            Ok(String::new())
        }
    }

    /// Gives these takes, then nothing.
    struct Takes(Mutex<Vec<Vec<f32>>>);

    impl Capturer for Takes {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            let takes = std::mem::take(&mut *self.0.lock().unwrap());
            Ok(Box::new(Takes(Mutex::new(takes))))
        }
    }

    impl Recorded for Takes {
        fn take_new(&mut self) -> Result<Vec<f32>> {
            let takes = self.0.get_mut().unwrap();
            Ok(if takes.is_empty() {
                Vec::new()
            } else {
                takes.remove(0)
            })
        }
        fn stop(self: Box<Self>) -> Result<Vec<f32>> {
            Ok(Vec::new())
        }
        fn cancel(self: Box<Self>) {}
    }

    /// A pause of 6 s reaches the recogniser as its first 2.5 s and last
    /// 0.3 s.
    #[test]
    fn the_recogniser_hears_a_long_pause_cut_short() {
        use crate::audio::speech::tests::noise;
        let mut seed = 1;
        let mut first = noise(500, -60.0, &mut seed);
        first.extend(noise(1000, -20.0, &mut seed));
        first.extend(noise(6000, -60.0, &mut seed));
        let mut second = noise(1000, -20.0, &mut seed);
        second.extend(noise(500, -60.0, &mut seed));
        let capturer = Takes(Mutex::new(vec![first, second]));
        let heard = Counted::default();
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        let mut s = Session::new(
            config,
            Files {
                vocabulary: PathBuf::from("/nonexistent/vocabulary.txt"),
                config: PathBuf::from("/nonexistent/config.toml"),
                history: PathBuf::from("/nonexistent/history.txt"),
            },
            Box::new(heard.clone()),
            Box::new(capturer),
            Box::new(Typed::default()),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Status::default())),
        );
        s.key(KeyEvent::Down, Instant::now() - Duration::from_secs(9));
        s.tick();
        s.tick();
        s.key(KeyEvent::Up, Instant::now());
        past_the_tail(&mut s);
        assert!(s.current.is_none(), "still in its tail");
        let seconds = heard.0.load(Ordering::SeqCst) as f32 / 16_000.0;
        assert!((seconds - 5.8).abs() < 0.01, "{seconds} s heard");
    }

    /// Records a word, then silence, for so many takes, then fails.
    struct UnpluggedAfter(usize, bool);
    impl Capturer for UnpluggedAfter {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            Ok(Box::new(UnpluggedAfter(self.0, false)))
        }
    }
    impl Recorded for UnpluggedAfter {
        fn take_new(&mut self) -> Result<Vec<f32>> {
            anyhow::ensure!(self.0 > 0, "unplugged");
            self.0 -= 1;
            Ok(take(&mut self.1))
        }
        fn stop(self: Box<Self>) -> Result<Vec<f32>> {
            Ok(Vec::new())
        }
        fn cancel(self: Box<Self>) {}
    }

    /// A dictation was stopped, not cancelled: a recording that fails in
    /// its tail ends it there, with what was heard.
    #[test]
    fn a_recording_that_fails_in_the_tail_ends_the_dictation_with_what_was_heard() {
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        let typed = past_held();
        let mut s = with_capturer(
            vec!["Hello ", "world "],
            &typed,
            config,
            Box::new(UnpluggedAfter(1, false)),
        );
        held(&mut s);
        s.tick();
        assert_eq!(typed_now(&typed), "Hello world ");
        assert_eq!(s.status.lock().unwrap().dictations, 1, "cancelled");
    }

    /// Hears a script as it streams, and `again` when the dictation is
    /// heard again whole; counts how often it is.
    struct Twice {
        script: Script,
        again: Option<String>,
        asked: Arc<AtomicUsize>,
        /// What it hears of the dictation before and of this one, as one
        /// stretch, and how often it is asked to, and to forget.
        as_one: Option<(String, String)>,
        joins: Joins,
    }

    /// How often a recogniser heard two dictations as one stretch, and
    /// was told to forget them.
    #[derive(Clone, Default)]
    struct Joins {
        asked: Arc<AtomicUsize>,
        forgot: Arc<AtomicUsize>,
    }

    impl Joins {
        fn asked(&self) -> usize {
            self.asked.load(Ordering::SeqCst)
        }
    }

    impl Recognizer for Twice {
        fn name(&self) -> &'static str {
            "twice"
        }
        fn reset(&mut self) {}
        fn push(&mut self, samples: &[f32]) -> Result<String> {
            self.script.push(samples)
        }
        fn finish(&mut self) -> Result<String> {
            self.script.finish()
        }
        fn reread(&mut self) -> Result<Option<String>> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            Ok(self.again.clone())
        }
        fn rejoin(&mut self) -> Result<Option<(String, String)>> {
            self.joins.asked.fetch_add(1, Ordering::SeqCst);
            Ok(self.as_one.clone())
        }
        fn forget(&mut self) {
            self.joins.forgot.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A session hearing `script` as it streams and `again` whole, typing
    /// into `typed`, its key watched by `touched`, with `config`.
    fn twice_with(
        script: Vec<&'static str>,
        again: &str,
        typed: &Typed,
        config: Config,
    ) -> (Session, Arc<AtomicU64>, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        let engine = Twice {
            script: Script(script),
            again: Some(again.to_string()),
            asked: asked.clone(),
            as_one: None,
            joins: Joins::default(),
        };
        let touched = Arc::new(AtomicU64::new(0));
        let s = Session::new(
            config,
            Files {
                vocabulary: PathBuf::from("/nonexistent/vocabulary.txt"),
                config: PathBuf::from("/nonexistent/config.toml"),
                history: PathBuf::from("/nonexistent/history.txt"),
            },
            Box::new(engine),
            Box::new(Silence),
            Box::new(typed.clone()),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Status::default())),
        )
        .watching(touched.clone());
        (s, touched, asked)
    }

    fn twice(
        script: Vec<&'static str>,
        again: &str,
        typed: &Typed,
    ) -> (Session, Arc<AtomicU64>, Arc<AtomicUsize>) {
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        twice_with(script, again, typed, config)
    }

    fn erased(typed: &Typed) -> usize {
        typed.erased.load(Ordering::SeqCst)
    }

    /// Records the room alone, at -65 dBFS.
    struct Room;
    impl Capturer for Room {
        fn start(&self) -> Result<Box<dyn Recorded>> {
            Ok(Box::new(Takes(Mutex::new(
                (1..=40)
                    .map(|mut seed| crate::audio::speech::tests::noise(80, -65.0, &mut seed))
                    .collect(),
            ))))
        }
    }

    /// On the room alone the recogniser may hear a word, as Unified hears
    /// "Okay." or "Yeah.": nothing of it is typed, kept or heard again.
    #[test]
    fn a_dictation_that_heard_no_speech_types_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let typed = past_held();
        let config = Config {
            sounds: false,
            ..Config::default()
        };
        let (mut s, _, asked) =
            twice_with(vec!["Okay. ", "Yeah. "], " Okay. Yeah.", &typed, config);
        s.capturer = Box::new(Room);
        s.files.history = dir.path().join("history.txt");
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert!(s.current.is_none(), "still in its tail");
        assert_eq!(typed_now(&typed), "");
        assert_eq!(asked.load(Ordering::SeqCst), 0, "heard again");
        assert!(history::load(&s.files.history).is_empty(), "kept");
    }

    /// The words `words` holds last, and whether their dictation ended.
    fn noted(words: &Words) -> (String, bool) {
        let heard = words.after(None).unwrap();
        (heard.text, heard.ended)
    }

    /// While a client listens, a dictation's words are noted as they
    /// come, with the word the filter holds, and as it ends, as typed.
    #[test]
    fn a_dictation_s_words_are_noted_as_they_come_and_as_typed_as_it_ends() {
        let typed = past_held();
        let (s, _, _) = twice(vec!["The ", "dem", "on "], " The daemon", &typed);
        let words = Words::default();
        let mut s = s.showing(words.clone());
        let _listening = words.listen();
        press(&mut s, Duration::from_millis(100));
        s.tick();
        assert_eq!(noted(&words), ("The".into(), false));
        s.tick();
        assert_eq!(noted(&words), ("The dem".into(), false), "held");
        s.tick();
        assert_eq!(noted(&words), ("The demon".into(), false));
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "The daemon ");
        assert_eq!(noted(&words), ("The daemon".into(), true), "as typed");
    }

    /// With no client, nothing of a dictation is noted.
    #[test]
    fn a_dictation_s_words_are_noted_for_nobody() {
        let typed = past_held();
        let words = Words::default();
        let mut s = session(vec!["Hello ", "world "], &typed).showing(words.clone());
        press(&mut s, Duration::from_millis(100));
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "Hello world ");
        assert_eq!(words.after(None), Some(Default::default()));
    }

    /// A cancelled dictation ends with no words, and one with no speech
    /// shows none before it does.
    #[test]
    fn a_cancelled_dictation_or_one_with_no_speech_ends_with_no_words() {
        let words = Words::default();
        let _listening = words.listen();
        let mut s = session(vec!["Hello ", "world "], &past_held()).showing(words.clone());
        press(&mut s, Duration::from_millis(100));
        s.tick();
        assert_eq!(noted(&words), ("Hello".into(), false));
        s.key(KeyEvent::Escape, Instant::now());
        assert_eq!(noted(&words), (String::new(), true), "cancelled");

        let n = words.after(None).unwrap().n;
        s.capturer = Box::new(Room);
        s.engine = Box::new(Script(vec!["Okay. ", "Yeah. "]));
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        assert_eq!(words.after(Some(n)), None, "nothing shown of the room");
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(noted(&words), (String::new(), true), "no speech");
        assert!(words.after(Some(n)).is_some(), "an end told");
    }

    /// A dictation heard again whole, as Parakeet Ultra hears it, is typed
    /// as heard again, its stops and capitals too.
    #[test]
    fn a_dictation_heard_again_is_typed_as_heard_again() {
        let typed = past_held();
        let (mut s, _, asked) = twice(
            vec!["We split the demon ", "in two. One half speaks. "],
            " We split the daemon in two, one half speaks",
            &typed,
        );
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert_eq!(
            typed_now(&typed),
            "We split the daemon in two, one half speaks "
        );
        assert_eq!(erased(&typed), 0);
    }

    /// Speech the stream gave no words for, as a word said too short or
    /// too quietly for it, is typed as the second hearing has it.
    #[test]
    fn speech_streamed_as_nothing_is_typed_as_heard_again() {
        let typed = past_held();
        let (mut s, _, asked) = twice(vec![], " Yes.", &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert_eq!(typed_now(&typed), "Yes. ");
    }

    /// Heard as nothing either way, nothing is typed, kept or shown.
    #[test]
    fn speech_heard_as_nothing_twice_types_nothing() {
        let typed = past_held();
        let (mut s, _, _) = twice(vec![], " ", &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "");
        assert!(s.last.is_none(), "kept for a join");
    }

    /// Hears a script as it streams while its words are wanted as they
    /// come, and nothing while they are not, as Parakeet Ultra skips its
    /// stream then; `again` heard whole, which is typed. Keeps, at each
    /// push, whether they were wanted, if it was told.
    struct Previewed {
        script: Script,
        again: &'static str,
        on: Option<bool>,
        pushes: Arc<Mutex<Vec<Option<bool>>>>,
    }

    impl Recognizer for Previewed {
        fn name(&self) -> &'static str {
            "previewed"
        }
        fn reset(&mut self) {}
        fn preview(&mut self, on: bool) {
            self.on = Some(on);
        }
        fn push(&mut self, samples: &[f32]) -> Result<String> {
            self.pushes.lock().unwrap().push(self.on);
            match self.on {
                Some(false) => Ok(String::new()),
                _ => self.script.push(samples),
            }
        }
        fn finish(&mut self) -> Result<String> {
            match self.on {
                Some(false) => Ok(String::new()),
                _ => self.script.finish(),
            }
        }
        fn reread(&mut self) -> Result<Option<String>> {
            Ok(Some(self.again.to_string()))
        }
    }

    /// A session hearing through `Previewed`, typing into `typed`, and
    /// whether the words were wanted at each push.
    fn previewed(
        script: Vec<&'static str>,
        again: &'static str,
        typed: &Typed,
    ) -> (Session, Arc<Mutex<Vec<Option<bool>>>>) {
        let pushes = Arc::new(Mutex::new(Vec::new()));
        let mut s = session(vec![], typed);
        s.engine = Box::new(Pauses::new(Box::new(Previewed {
            script: Script(script),
            again,
            on: None,
            pushes: pushes.clone(),
        })));
        (s, pushes)
    }

    fn always(pushes: &[Option<bool>], on: bool) -> bool {
        !pushes.is_empty() && pushes.iter().all(|&was| was == Some(on))
    }

    /// A held dictation nobody watches is heard only as it ends: its
    /// words are not wanted as they come, and what is typed is the second
    /// hearing, though the stream gave none.
    #[test]
    fn a_held_dictation_nobody_watches_is_heard_only_as_it_ends() {
        let typed = past_held();
        let (mut s, pushes) =
            previewed(vec!["We split the demon "], " We split the daemon", &typed);
        held(&mut s);
        past_the_tail(&mut s);
        let pushes = pushes.lock().unwrap().clone();
        assert!(always(&pushes, false), "{pushes:?}");
        assert_eq!(typed_now(&typed), "We split the daemon ");
    }

    /// While a client of its words listens, a dictation's words are
    /// wanted as they come, to the end of its tail.
    #[test]
    fn a_dictation_is_heard_as_it_comes_while_a_client_of_its_words_listens() {
        let typed = past_held();
        let (s, pushes) = previewed(
            vec!["We split ", "the demon "],
            " We split the daemon",
            &typed,
        );
        let words = Words::default();
        let mut s = s.showing(words.clone());
        let _listening = words.listen();
        held(&mut s);
        assert_eq!(noted(&words), ("We split".into(), false));
        past_the_tail(&mut s);
        let pushes = pushes.lock().unwrap().clone();
        assert!(always(&pushes, true), "{pushes:?}");
        assert_eq!(typed_now(&typed), "We split the daemon ");
        assert_eq!(noted(&words), ("We split the daemon".into(), true));
    }

    /// A client has a dictation's words as they come, to the end of its
    /// tail.
    #[test]
    fn a_client_s_dictation_is_heard_as_it_comes() {
        let (mut s, pushes) = previewed(vec!["Hello ", "world "], " Hello world", &past_held());
        let client = Typed::default();
        assert_eq!(s.hear(Box::new(client.clone()), 1), Ok(()));
        s.tick();
        assert_eq!(typed_now(&client), "Hello");
        s.client_done(1);
        past_the_tail(&mut s);
        let pushes = pushes.lock().unwrap().clone();
        assert!(always(&pushes, true), "{pushes:?}");
        assert_eq!(typed_now(&client), "Hello world ");
    }

    /// A tapped dictation stops once no words have come for a while, so
    /// they are wanted as they come while it records with the key up; not
    /// while the key is down, before the press is known to be a tap, nor
    /// in its tail.
    #[test]
    fn a_tapped_dictation_is_heard_as_it_comes_until_it_stops() {
        let typed = past_held();
        let (mut s, pushes) = previewed(vec!["Hello "], " Hello", &typed);
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.tick();
        s.key(KeyEvent::Up, t + Duration::from_millis(100));
        s.tick();
        assert_eq!(s.current.as_ref().unwrap().said, "Hello", "no words came");
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        let pushes = pushes.lock().unwrap().clone();
        assert_eq!(pushes[..2], [Some(false), Some(true)]);
        assert!(always(&pushes[2..], false), "{pushes:?}");
        assert_eq!(typed_now(&typed), "Hello ");
    }

    /// A dictation is heard again once its tail is over, not before.
    #[test]
    fn a_dictation_is_heard_again_once_its_tail_is_over() {
        let typed = past_held();
        let (mut s, _, asked) = twice(
            vec!["The demon ", "crashes "],
            " The daemon crashes when it closes",
            &typed,
        );
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        press(&mut s, Duration::from_millis(50));
        assert_eq!(asked.load(Ordering::SeqCst), 0, "heard again in its tail");
        past_the_tail(&mut s);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert_eq!(typed_now(&typed), "The daemon crashes when it closes ");
        assert_eq!(erased(&typed), 0);
    }

    /// The text filter's rules hold for the second hearing too: fillers
    /// dropped and the capital moved on.
    #[test]
    fn the_second_hearing_is_filtered_as_the_first() {
        let typed = past_held();
        let (mut s, _, _) = twice(vec!["Uh, so we ", "start "], " Uh, so we begin", &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "So we begin ");
    }

    /// A key or a click while it records moves no text of it, as none is
    /// typed yet: it is heard again all the same.
    #[test]
    fn a_click_during_the_dictation_does_not_keep_it_from_being_heard_again() {
        let typed = past_held();
        let (mut s, touched, _) = twice(vec!["The demon "], " The daemon", &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        touched.fetch_add(1, Ordering::SeqCst);
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "The daemon ");
    }

    /// Nothing heard the second time, the dictation is typed as it
    /// streamed.
    #[test]
    fn a_dictation_heard_as_nothing_again_is_typed_as_it_streamed() {
        let typed = past_held();
        let (mut s, _, asked) = twice(vec!["The demon "], " ", &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert_eq!(typed_now(&typed), "The demon ");
    }

    /// Hears a script, and fails to hear it again.
    struct Once(Script);
    impl Recognizer for Once {
        fn name(&self) -> &'static str {
            "once"
        }
        fn reset(&mut self) {}
        fn push(&mut self, samples: &[f32]) -> Result<String> {
            self.0.push(samples)
        }
        fn finish(&mut self) -> Result<String> {
            self.0.finish()
        }
        fn reread(&mut self) -> Result<Option<String>> {
            anyhow::bail!("the offline encoder failed")
        }
    }

    #[test]
    fn a_dictation_that_cannot_be_heard_again_is_typed_as_it_streamed() {
        let typed = past_held();
        let mut s = session(vec![], &typed);
        s.engine = Box::new(Once(Script(vec!["The demon "])));
        press(&mut s, Duration::from_millis(100));
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "The demon ");
    }

    /// A client's words were sent back as heard: it is not heard again.
    #[test]
    fn a_client_s_dictation_is_not_heard_again() {
        let keyboard = past_held();
        let (mut s, _, asked) = twice(vec!["The demon "], " The daemon", &keyboard);
        let client = Typed::default();
        assert_eq!(s.hear(Box::new(client.clone()), 1), Ok(()));
        s.tick();
        s.client_done(1);
        past_the_tail(&mut s);
        assert_eq!(typed_now(&client), "The demon ");
        assert_eq!(asked.load(Ordering::SeqCst), 0);
        assert_eq!(typed_now(&keyboard), "");
    }

    /// The second hearing needs no key watched: only the join does.
    #[test]
    fn without_the_key_watched_a_dictation_is_still_heard_again() {
        let typed = past_held();
        let mut s = session(vec![], &typed);
        s.engine = Box::new(Twice {
            script: Script(vec!["The demon "]),
            again: Some(" The daemon".into()),
            asked: Arc::default(),
            as_one: None,
            joins: Joins::default(),
        });
        press(&mut s, Duration::from_millis(100));
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "The daemon ");
    }

    /// History keeps the dictation as typed.
    #[test]
    fn history_keeps_the_text_as_heard_again() {
        let dir = tempfile::tempdir().unwrap();
        let typed = past_held();
        let config = Config {
            sounds: false,
            ..Config::default()
        };
        let (mut s, _, _) = twice_with(vec!["The demon "], " The daemon", &typed, config);
        s.files.history = dir.path().join("history.txt");
        press(&mut s, Duration::from_millis(100));
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "The daemon ");
        let kept = history::load(&s.files.history);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].text, "The daemon");
    }

    /// One more dictation in `s`: `script` as it streams, heard again
    /// whole the same, and with the dictation before it `as_one`.
    fn dictate(s: &mut Session, script: &'static str, as_one: (&str, &str)) -> Joins {
        dictate_again(s, script, &format!(" {script}"), as_one)
    }

    /// As `dictate`, heard `again` whole.
    fn dictate_again(
        s: &mut Session,
        script: &'static str,
        again: &str,
        as_one: (&str, &str),
    ) -> Joins {
        let joins = Joins::default();
        s.engine = Box::new(Twice {
            script: Script(vec![script]),
            again: Some(again.to_string()),
            asked: Arc::default(),
            as_one: Some((as_one.0.to_string(), as_one.1.to_string())),
            joins: joins.clone(),
        });
        press(s, Duration::from_millis(100));
        s.tick();
        press(s, Duration::from_millis(50));
        past_the_tail(s);
        joins
    }

    /// A session whose key is watched, typing into `typed`.
    fn watched(typed: &Typed) -> (Session, Arc<AtomicU64>) {
        let (s, touched, _) = twice(vec![], "", typed);
        (s, touched)
    }

    /// A sentence said over two presses: heard as one stretch before the
    /// second is typed, the full stop that ended the first is taken back,
    /// and the second typed without its capital.
    #[test]
    fn a_sentence_said_over_two_dictations_is_joined() {
        let typed = past_held();
        let (mut s, _) = watched(&typed);
        let first = dictate(&mut s, "Pay the installment. ", ("", ""));
        assert_eq!(first.asked(), 0, "nothing before the first");
        assert_eq!(typed_now(&typed), "Pay the installment. ");
        let second = dictate(
            &mut s,
            "But actually it waits. ",
            (" Pay the installment", " but actually it waits."),
        );
        assert_eq!(second.asked(), 1);
        assert_eq!(
            typed_now(&typed),
            "Pay the installment but actually it waits. "
        );
        assert_eq!(erased(&typed), ". ".len(), "only the first's ending");
    }

    /// So in Rex, whose terminal takes the full stop back itself.
    #[test]
    fn a_sentence_said_over_two_dictations_is_joined_in_rex() {
        let (typed, terminal) = straight(false);
        typed.show(&[(1, HERDR)]);
        let (mut s, _) = watched(&typed);
        dictate(&mut s, "Pay the installment. ", ("", ""));
        dictate(
            &mut s,
            "But actually it waits. ",
            (" Pay the installment", " but actually it waits."),
        );
        let got = terminal.got();
        assert_eq!(got[0], (0, "Pay the installment. ".to_string(), false));
        assert_eq!(got[1].0, ". ".len());
        assert_eq!(got[1].1, " but actually it waits. ");
        assert_eq!(typed_now(&typed), "");
    }

    /// Heard as one stretch, two sentences stay two.
    #[test]
    fn two_sentences_over_two_dictations_stand_as_typed() {
        let typed = past_held();
        let (mut s, _) = watched(&typed);
        dictate(&mut s, "Run the tests. ", ("", ""));
        let second = dictate(
            &mut s,
            "Then tell me. ",
            (" Run the tests.", " Then tell me."),
        );
        assert_eq!(second.asked(), 1);
        assert_eq!(typed_now(&typed), "Run the tests. Then tell me. ");
        assert_eq!(erased(&typed), 0);
    }

    /// The second is typed as heard again, as any dictation is, and it
    /// is joined.
    #[test]
    fn the_second_dictation_is_typed_as_heard_again_and_joined() {
        let typed = past_held();
        let (mut s, _) = watched(&typed);
        dictate(&mut s, "Pay the installment. ", ("", ""));
        dictate_again(
            &mut s,
            "But actually it weights. ",
            " But actually it waits.",
            (" Pay the installment", " but actually it waits."),
        );
        assert_eq!(
            typed_now(&typed),
            "Pay the installment but actually it waits. "
        );
        assert_eq!(erased(&typed), ". ".len());
    }

    /// A third goes on from the second as it stands, joined or not.
    #[test]
    fn a_sentence_said_over_three_dictations_is_joined_twice() {
        let typed = past_held();
        let (mut s, _) = watched(&typed);
        dictate(&mut s, "We ship. ", ("", ""));
        dictate(&mut s, "On Monday. ", (" We ship", " on Monday."));
        dictate(&mut s, "If it passes. ", (" on Monday", " if it passes."));
        assert_eq!(typed_now(&typed), "We ship on Monday if it passes. ");
    }

    /// A key or a click since the first was typed may have moved the
    /// cursor from its end: they are not heard together.
    #[test]
    fn a_key_between_two_dictations_leaves_them_as_typed() {
        let typed = past_held();
        let (mut s, touched) = watched(&typed);
        dictate(&mut s, "Pay the installment. ", ("", ""));
        touched.fetch_add(1, Ordering::SeqCst);
        let second = dictate(
            &mut s,
            "But actually. ",
            (" Pay the installment", " but actually."),
        );
        assert_eq!(second.asked(), 0);
        assert_eq!(typed_now(&typed), "Pay the installment. But actually. ");
    }

    /// Nor are two typed into different windows.
    #[test]
    fn another_window_between_two_dictations_leaves_them_as_typed() {
        let typed = past_held();
        *typed.front.lock().unwrap() = Some(1);
        let (mut s, _) = watched(&typed);
        dictate(&mut s, "Pay the installment. ", ("", ""));
        *typed.front.lock().unwrap() = Some(2);
        let second = dictate(
            &mut s,
            "But actually. ",
            (" Pay the installment", " but actually."),
        );
        assert_eq!(second.asked(), 0);
        assert_eq!(typed_now(&typed), "Pay the installment. But actually. ");
    }

    /// Nor is one that starts more than `JOINS` after the last ended.
    #[test]
    fn a_dictation_long_after_the_last_is_not_joined() {
        let typed = past_held();
        let (mut s, _) = watched(&typed);
        dictate(&mut s, "Pay the installment. ", ("", ""));
        s.last.as_mut().unwrap().ended -= JOINS + Duration::from_millis(1);
        let second = dictate(
            &mut s,
            "But actually. ",
            (" Pay the installment", " but actually."),
        );
        assert_eq!(second.asked(), 0);
        assert_eq!(typed_now(&typed), "Pay the installment. But actually. ");
    }

    /// One that starts just within it is.
    #[test]
    fn a_dictation_soon_after_the_last_is_joined() {
        let typed = past_held();
        let (mut s, _) = watched(&typed);
        dictate(&mut s, "Pay the installment. ", ("", ""));
        s.last.as_mut().unwrap().ended -= JOINS - Duration::from_secs(1);
        dictate(
            &mut s,
            "But actually. ",
            (" Pay the installment", " but actually."),
        );
        assert_eq!(typed_now(&typed), "Pay the installment but actually. ");
    }

    /// The last dictation's words and audio are kept only that long.
    #[test]
    fn the_last_dictation_is_forgotten_once_none_can_join_it() {
        let typed = past_held();
        let (mut s, _) = watched(&typed);
        let first = dictate(&mut s, "Pay the installment. ", ("", ""));
        s.tick();
        assert!(s.last.is_some(), "kept for the next");
        assert_eq!(first.forgot.load(Ordering::SeqCst), 0);
        s.last.as_mut().unwrap().ended -= JOINS + Duration::from_millis(1);
        s.tick();
        assert!(s.last.is_none());
        assert_eq!(first.forgot.load(Ordering::SeqCst), 1);
    }

    /// A dictation cancelled between the two ends the sentence's run.
    #[test]
    fn a_cancelled_dictation_between_two_leaves_them_as_typed() {
        let typed = past_held();
        let (mut s, _) = watched(&typed);
        dictate(&mut s, "Pay the installment. ", ("", ""));
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.key(KeyEvent::Escape, t);
        s.key(KeyEvent::Up, t + Duration::from_millis(50));
        assert!(s.last.is_none());
        let second = dictate(
            &mut s,
            "But actually. ",
            (" Pay the installment", " but actually."),
        );
        assert_eq!(second.asked(), 0);
        assert_eq!(typed_now(&typed), "Pay the installment. But actually. ");
    }

    /// A click while the first records is before it is typed, at the
    /// cursor wherever that is by then: the second still joins it.
    #[test]
    fn a_click_during_the_first_dictation_does_not_keep_the_second_from_joining() {
        let typed = past_held();
        let (mut s, touched) = watched(&typed);
        s.engine = Box::new(Script(vec!["Pay the installment. "]));
        press(&mut s, Duration::from_millis(100));
        s.tick();
        touched.fetch_add(1, Ordering::SeqCst);
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        dictate(
            &mut s,
            "But actually. ",
            (" Pay the installment", " but actually."),
        );
        assert_eq!(typed_now(&typed), "Pay the installment but actually. ");
    }

    /// However long the second is: it is typed once, joined.
    #[test]
    fn a_long_second_dictation_is_joined_too() {
        let typed = past_held();
        let (mut s, _) = watched(&typed);
        dictate(&mut s, "Pay the installment. ", ("", ""));
        let long: &'static str =
            Box::leak(format!("But {}", "and on ".repeat(29)).into_boxed_str());
        let then = format!(" but {}", "and on ".repeat(29));
        dictate(&mut s, long, (" Pay the installment", &then));
        assert_eq!(
            typed_now(&typed),
            format!("Pay the installment but {}", "and on ".repeat(29))
        );
        assert_eq!(erased(&typed), ". ".len());
    }

    /// A client's dictation is typed nowhere, and joins nothing.
    #[test]
    fn a_client_s_dictation_is_not_joined() {
        let keyboard = past_held();
        let (mut s, _) = watched(&keyboard);
        dictate(&mut s, "Pay the installment. ", ("", ""));
        let joins = Joins::default();
        s.engine = Box::new(Twice {
            script: Script(vec!["But actually. "]),
            again: None,
            asked: Arc::default(),
            as_one: Some((" Pay the installment".into(), " but actually.".into())),
            joins: joins.clone(),
        });
        let client = Typed::default();
        assert_eq!(s.hear(Box::new(client.clone()), 1), Ok(()));
        s.tick();
        s.client_done(1);
        past_the_tail(&mut s);
        assert_eq!(joins.asked(), 0);
        assert_eq!(typed_now(&client), "But actually. ");
        assert_eq!(typed_now(&keyboard), "Pay the installment. ");
        assert!(s.last.is_none());
    }
}
