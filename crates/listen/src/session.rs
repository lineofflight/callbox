//! One thread that runs dictations: key events in, audio pulled from the
//! recording, heard by the recogniser, filtered, and typed. A dictation
//! can also be started for a client, which takes its words instead of
//! the keyboard.
//!
//! A stopped dictation records on for a moment, its tail, longer while
//! speech goes on, so a word still being said as the key comes up is
//! heard whole (see `tail`); a cancelled one ends at once.
//!
//! Text is typed as it comes, held or tapped, once the press is known to
//! be no shortcut. Where a held modifier would reach the typed keys and
//! make shortcuts of them (all but macOS, which types without modifiers),
//! text waits for the key to come up. Typing stops for good if another
//! app comes to the front or a password field takes the keyboard.
//!
//! Nothing is typed until speech has been heard (`Tail::spoken`), and a
//! dictation that heard none types nothing: on the room alone, under a
//! second of it, Unified often hears "Okay." or "Yeah.".
//!
//! Once it is all typed, a dictation the recogniser can hear again whole
//! is, and what it typed is fixed where the second hearing differs
//! (`fix`), if nothing may have moved it meanwhile. One that starts soon
//! after the last, in the same window with no key or click between, is
//! also heard after it as one stretch, and where a sentence runs on
//! from the one into the other, the full stop and the capital between
//! them go (`join`).

use crate::audio::cue::{self, Cue, sound};
use crate::audio::{Capturer, Lowered, Recorded};
use crate::config::Config;
use crate::engine::{self, Recognizer};
use crate::fix;
use crate::history;
use crate::keys::KeyEvent;
use crate::output::Output;
use crate::pauses::Pauses;
use crate::tail::{self, Tail};
use crate::text::TextFilter;
use crate::trigger::{Action, Input, Trigger};
use crate::vocabulary::Vocabulary;
use common::{Changed, Os};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the recording is read while dictating.
const POLL: Duration = Duration::from_millis(80);
/// A tapped dictation stops after this long without speech.
const QUIET: Duration = Duration::from_secs(15);
/// Any dictation stops after this long.
pub const LONGEST: Duration = Duration::from_secs(600);
/// A press is a dictation, not the start of a shortcut, once it has lasted
/// this long with no other key: then say is hushed. say is held from the
/// press, so nothing it is told meanwhile starts; recording and the start
/// sound begin with the press too, so no word is lost and none waits.
const ANNOUNCE: Duration = Duration::from_millis(250);
/// A dictation has paused once its recogniser has given no text for one of
/// its steps and this long more: then what the filter holds back is typed,
/// not left for the next word or the release. Speech gives text every step
/// (`engine::step`); the margin covers a poll and a step's work, under 60
/// ms. A shorter wait would type each step's last word on its own, and
/// split the vocabulary's names of two words.
const SETTLE: Duration = Duration::from_millis(250);

/// A dictation that starts this soon after the last one ended may go on
/// with its sentence, and the two are heard as one stretch (`join`). A
/// sentence said over several presses picks up within a breath or a
/// thought, a few seconds; after 10 the next is far likelier a new one,
/// and the last one's words and audio, kept in memory until then, are
/// let go. What is heard decides, not the clock: at 0.7 s between them
/// and at 6.8 s the same pairs were heard as one sentence.
const JOINS: Duration = Duration::from_secs(10);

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

/// What `voice status` reports.
#[derive(Debug, Clone, Default)]
pub struct Status {
    pub engine: String,
    pub key: String,
    pub recording: bool,
    pub dictations: u64,
    pub last_error: Option<String>,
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
    /// Cancel any dictation, as Esc does, and end.
    Off,
}

/// Why a dictation for a client did not start.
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
    waiting: Option<(String, Option<i64>)>,
    /// The dictation has typed as it went, into this app: one cancelled
    /// by Esc then still owes the space a finished one ends with.
    live: Option<Option<i64>>,
    /// Holds say as a press begins: what it is told next waits for as
    /// long as what this returns is held, and that is hushed once the
    /// press is a dictation.
    hush: Option<Box<dyn Fn() -> Box<dyn Hush> + Send>>,
    /// Counts the keys pressed and clicks made, but the dictation key,
    /// as the key watcher sees them: a dictation is fixed only while it
    /// has not moved. Without it, none is.
    touched: Option<Arc<AtomicU64>>,
    /// The last dictation, while the next may go on with its sentence.
    last: Option<Last>,
    play: Player,
    /// The start sound plays before the microphone opens, not after.
    sound_first: bool,
    /// Told as `recording` changes.
    changed: Changed,
}

/// A dictation typed, kept for `JOINS` in case the next goes on with its
/// sentence.
struct Last {
    /// What stands where it was typed, as far back as is known.
    text: String,
    /// The app it was typed into.
    front: Option<i64>,
    /// The keys and clicks counted as it started.
    touches: u64,
    /// When its key came up.
    ended: Instant,
}

struct Dictation {
    recording: Box<dyn Recorded>,
    filter: TextFilter,
    /// The app in front when it started.
    front: Option<i64>,
    /// Filtered, not yet typed.
    held: String,
    /// Everything filtered, typed or not.
    said: String,
    started: Instant,
    /// When words last came: a tapped dictation stops once none have for
    /// a while.
    last_speech: Instant,
    /// Typing stopped: the app in front changed, or a password field.
    halted: bool,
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
    /// Exactly what it has typed, while that is known: a failure to type
    /// loses it, and with it any fix.
    typed: Option<String>,
    /// The vocabulary it is heard with, which its second hearing is
    /// filtered with too.
    vocabulary: Vocabulary,
    /// The keys and clicks counted as it started (`Session::touched`).
    touches: u64,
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
            live: None,
            hush: None,
            touched: None,
            last: None,
            play: Arc::new(sound),
            sound_first: sound_first(Os::HERE),
            changed: Changed::default(),
        }
    }

    /// Count on `touched` for the keys pressed and clicks made, but the
    /// dictation key, so a dictation that ends with none since it began
    /// is heard again whole and fixed (`fix`).
    pub fn watching(mut self, touched: Arc<AtomicU64>) -> Session {
        self.touched = Some(touched);
        self
    }

    /// Tell `changed` each time a dictation starts recording or stops.
    pub fn telling(mut self, changed: Changed) -> Session {
        self.changed = changed;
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
            match events.recv_timeout(self.wait()) {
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
            self.publish(self.holds_esc());
        }
    }

    /// How long to wait for an event before the next tick: a poll, or
    /// until a dictation's base tail has passed, if sooner.
    fn wait(&self) -> Duration {
        let base = self
            .current
            .as_ref()
            .and_then(|d| d.stopped)
            .map(|at| (at + tail::BASE).saturating_duration_since(Instant::now()));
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
            || self.trigger.key_down();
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
        let input = match event {
            KeyEvent::Down => Input::Down(at),
            KeyEvent::Up => Input::Up(at),
            KeyEvent::Other => Input::Other,
            KeyEvent::Escape => Input::Escape,
        };
        let action = self.trigger.on(input);
        self.act_on(action, event == KeyEvent::Escape);
    }

    /// Act on what the trigger decided; a cancel here is for a failure or
    /// a timeout, and ends like one by Esc.
    fn act(&mut self, action: Action) {
        self.act_on(action, true);
    }

    fn act_on(&mut self, action: Action, escape: bool) {
        // Before the slow part, so the key watcher knows at once whether
        // Esc is dictation's: while recording, and while a stopped
        // dictation's text waits for the key to come up.
        let stopping = action == Action::Stop && !self.may_type();
        self.publish(self.holds_esc() || stopping);
        match action {
            Action::None => {}
            Action::Start => self.start(),
            Action::Latch => {
                self.announce();
                self.type_held();
            }
            Action::Stop => self.stop(),
            Action::Cancel => self.cancel(escape),
        }
        if self.may_type()
            && let Some((text, front)) = self.waiting.take()
        {
            self.type_final(&text, front);
            self.live = None;
        }
        self.publish(self.holds_esc());
    }

    /// Esc is dictation's: while it records, and while what a stopped one
    /// has yet to type would wait for the key to come up, in its tail or
    /// after.
    fn holds_esc(&self) -> bool {
        self.trigger.recording() || self.waiting.is_some() || (self.ending() && !self.may_type())
    }

    /// Text may be typed now: the key is up, or doesn't reach the typing,
    /// as it never reaches a client's.
    fn may_type(&self) -> bool {
        !self.trigger.key_down()
            || self.output.ignores_held_keys()
            || self.current.as_ref().is_some_and(|d| d.client.is_some())
    }

    /// Whether a dictation holds Esc, and so records, as `voice status`
    /// and `voice now` read it; a change is told.
    fn publish(&self, recording: bool) {
        let was = self.recording.swap(recording, Ordering::SeqCst);
        self.status.lock().unwrap().recording = recording;
        if was != recording {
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
        self.live = None;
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
        let opening = Instant::now();
        let recording = match self.capturer.start() {
            Ok(r) => r,
            Err(e) => {
                self.fail(format!("cannot record: {e:#}"));
                self.trigger.on(Input::Escape);
                return;
            }
        };
        let opened = opening.elapsed();
        if self.config.sounds && !self.sound_first {
            (self.play)(Cue::Start);
        }
        self.engine.reset();
        let vocabulary = Vocabulary::load(&self.files.vocabulary);
        self.engine.bias(&vocabulary);
        let now = Instant::now();
        // From the press, which the recording began with: a microphone
        // slow to open eats into `ANNOUNCE`, rather than adding to it.
        let started = self.trigger.pressed().unwrap_or(now);
        let touches = self.touches();
        self.current = Some(Dictation {
            recording,
            filter: TextFilter::new(&vocabulary),
            front: self.output.front(),
            held: String::new(),
            said: String::new(),
            started,
            last_speech: now,
            halted: false,
            announced: false,
            lowered,
            client: None,
            say,
            stopped: None,
            tail: Tail::default(),
            taken: now,
            typed: Some(String::new()),
            vocabulary,
            touches,
        });
        tracing::info!(
            "dictation started, the microphone open in {} ms",
            opened.as_millis()
        );
    }

    fn tick(&mut self) {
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
        d.taken = now;
        d.tail.push(&samples);
        let heard = match self.engine.push(&samples) {
            Ok(h) => h,
            Err(e) => {
                self.fail(format!("recogniser failed: {e:#}"));
                self.failed();
                return;
            }
        };
        // Words, not sound: music or a fan keeps no dictation going.
        if !heard.trim().is_empty() {
            d.last_speech = now;
        }
        let mut text = d.filter.push(&heard);
        if now.duration_since(d.last_speech) >= engine::step(self.config.language) + SETTLE {
            text.push_str(&d.filter.flush());
        }
        d.held.push_str(&text);
        d.said.push_str(&text);
        let due = !d.announced && now.duration_since(d.started) >= ANNOUNCE;
        if due {
            self.announce();
        }
        if self.may_type() {
            self.type_held();
        }
        let Some(d) = self.current.as_ref() else {
            return;
        };
        // A stopped one only waits out its tail.
        if let Some(at) = d.stopped {
            if d.tail.over(at.elapsed()) {
                self.finish();
                self.publish(self.holds_esc());
            }
            return;
        }
        let quiet = !self.trigger.key_down() && now.duration_since(d.last_speech) > QUIET;
        if quiet || now.duration_since(d.started) > LONGEST {
            tracing::info!("dictation timed out");
            let action = self.trigger.on(Input::Timeout);
            self.act(action);
        }
    }

    /// The recording or the recogniser failed: a dictation in its tail
    /// ends with what it heard, as it was stopped, and any other as Esc
    /// would end it.
    fn failed(&mut self) {
        if self.ending() {
            self.finish();
            self.publish(self.holds_esc());
        } else {
            let action = self.trigger.on(Input::Escape);
            self.act(action);
        }
    }

    /// Stop the dictation at the key: the speakers come back up and the
    /// stop sound plays now, and what waited for the key is typed, but it
    /// records on for its tail before it finishes.
    fn stop(&mut self) {
        let Some(d) = self.current.as_mut() else {
            return;
        };
        turn_up(
            d.lowered.take(),
            self.config.sounds.then(|| self.play.clone()),
        );
        let now = Instant::now();
        d.stopped = Some(now);
        d.tail.stop(now.saturating_duration_since(d.taken));
        if self.may_type() {
            self.type_held();
        }
    }

    /// End the stopped dictation: the rest of its recording heard, and
    /// what it has yet to type typed, sent to its client, or left for the
    /// key to come up; then, typed, heard again and fixed if need be.
    fn finish(&mut self) {
        let Some(mut d) = self.current.take() else {
            return;
        };
        let before = self.last.take();
        let elapsed = d
            .stopped
            .unwrap_or_else(Instant::now)
            .saturating_duration_since(d.started);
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
                String::new()
            });
        let rest = d.filter.push(&heard) + &d.filter.finish();
        d.said.push_str(&rest);
        let mut text = std::mem::take(&mut d.held);
        text.push_str(&rest);
        // Whatever the recogniser made of a dictation with no speech in
        // it, the room's noise or a sound, was never said.
        if !d.tail.spoken() {
            if !text.is_empty() {
                tracing::info!("no speech heard: {} characters not typed", text.len());
            }
            text.clear();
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
            text.len()
        );
        if d.halted {
        } else if let Some((_, client)) = d.client.as_mut() {
            if !text.is_empty()
                && let Err(e) = client.type_text(&text)
            {
                tracing::info!("the client took no more: {e:#}");
            }
        } else if self.may_type() {
            let whole = self.type_final(&text, d.front);
            self.live = None;
            match d.typed.as_mut() {
                Some(typed) if whole => typed.push_str(&text),
                _ => d.typed = None,
            }
            if let Some(mut stands) = d.typed.take().filter(|typed| !typed.trim().is_empty()) {
                if let Some((fixed, change)) = self.fix(&stands, &d.vocabulary, d.touches, d.front)
                {
                    d.said = fixed;
                    stands = change.apply(&stands);
                }
                if let Some(before) = before
                    && let Some(joined) =
                        self.join(&before, &stands, d.started, d.front, &d.vocabulary)
                {
                    stands = joined;
                }
                self.last = Some(Last {
                    text: stands,
                    front: d.front,
                    touches: d.touches,
                    ended: d.stopped.unwrap_or_else(Instant::now),
                });
            }
        } else {
            self.waiting = Some((text, d.front));
        }
        // Nothing the next could go on from: its audio is let go too.
        if self.last.is_none() {
            self.engine.forget();
        }
        self.remember(&d.said);
    }

    /// Let go of the last dictation's words and audio.
    fn forget(&mut self) {
        self.last = None;
        self.engine.forget();
    }

    /// Hear the dictation that `typed` into `front` again whole and fix
    /// it: taken back to the first word heard otherwise, and the rest
    /// typed as heard the second time, through a filter of its own with
    /// `vocabulary`. Only while the text must still be where it was typed:
    /// no key or click since `touches` were counted as it began, the same
    /// window in front and no password field, and at most `fix::MOST`
    /// characters back. The text as heard again, for history, and what
    /// was done to what was typed, if anything was.
    fn fix(
        &mut self,
        typed: &str,
        vocabulary: &Vocabulary,
        touches: u64,
        front: Option<i64>,
    ) -> Option<(String, fix::Correction)> {
        if !self.output.erases() {
            return None;
        }
        if !self.untouched(touches)? {
            tracing::info!("not heard again: a key was pressed or a click made");
            return None;
        }
        let started = Instant::now();
        let heard = match self.engine.reread() {
            Ok(heard) => heard?,
            Err(e) => {
                tracing::warn!("hearing the dictation again failed: {e:#}");
                return None;
            }
        };
        let mut filter = TextFilter::new(vocabulary);
        let fixed = filter.push(&heard) + &filter.finish();
        let took = started.elapsed().as_millis();
        let Some(change) = fix::correction(typed, &fixed) else {
            tracing::info!("heard again in {took} ms: nothing to fix");
            return None;
        };
        match self.put(&change, touches, front) {
            Ok(()) => {
                tracing::info!(
                    "heard again in {took} ms and fixed: {} characters typed over with {}, {} after them kept",
                    change.erase,
                    change.text.chars().count(),
                    change.back
                );
                Some((fixed, change))
            }
            Err(why) => {
                tracing::info!("heard again in {took} ms, not fixed: {why}");
                None
            }
        }
    }

    /// Hear the dictation that `started` then and `stands` in `front`,
    /// typed and fixed, after the one `before` it as one stretch, its
    /// words filtered with `vocabulary`, and where a sentence runs on
    /// from the one into the other, take the full stop off the first and
    /// the capital off the second (`fix::join`). Only if it started
    /// within `JOINS` of the first's end, in the same window, and no key
    /// was pressed or click made since the first began; and under the
    /// limits of any fix. Both as they then stand, if they were joined.
    fn join(
        &mut self,
        before: &Last,
        stands: &str,
        started: Instant,
        front: Option<i64>,
        vocabulary: &Vocabulary,
    ) -> Option<String> {
        let soon = started.saturating_duration_since(before.ended) <= JOINS;
        if !soon || !self.output.erases() || before.front != front {
            return None;
        }
        if !self.untouched(before.touches)? {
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
        let took = started.elapsed().as_millis();
        let Some(change) = fix::join(&before.text, stands, &heard, &then) else {
            tracing::info!("heard after the dictation before in {took} ms: nothing to join");
            return None;
        };
        match self.put(&change, before.touches, front) {
            Ok(()) => {
                tracing::info!(
                    "heard after the dictation before in {took} ms and joined: {} characters typed over with {}, {} after them kept",
                    change.erase,
                    change.text.chars().count(),
                    change.back
                );
                Some(change.apply(&format!("{}{stands}", before.text)))
            }
            Err(why) => {
                tracing::info!("heard after the dictation before in {took} ms, not joined: {why}");
                None
            }
        }
    }

    /// Whether no key was pressed and no click made since `touches` were
    /// counted; `None` where none are counted.
    fn untouched(&self, touches: u64) -> Option<bool> {
        let touched = self.touched.as_ref()?;
        Some(touched.load(Ordering::SeqCst) == touches)
    }

    /// Make `change` to the text typed into `front`, which ends at the
    /// cursor; or why not: it reaches back over `fix::MOST` characters,
    /// a key or click since `touches` were counted may have moved the
    /// text, or the window is no longer in front.
    fn put(
        &mut self,
        change: &fix::Correction,
        touches: u64,
        front: Option<i64>,
    ) -> Result<(), String> {
        let reach = change.back + change.erase;
        if reach > fix::MOST {
            return Err(format!("it would reach back too far ({reach} characters)"));
        }
        if self.untouched(touches) != Some(true) {
            return Err("a key was pressed or a click made".into());
        }
        guard(self.output.as_ref(), front)?;
        let output = &mut self.output;
        let put = output.left(change.back).and_then(|()| {
            let put = output
                .erase(change.erase)
                .and_then(|()| output.type_text(&change.text));
            // Back at the end, where the next dictation types.
            output.right(change.back).and(put)
        });
        put.map_err(|e| format!("typing failed: {e:#}"))
    }

    /// Drop what has not been typed. Cancelled by Esc after typing as it
    /// went, the dictation still types its closing space, so the next one
    /// does not run on; cancelled by another key, the user's own typing
    /// already follows.
    fn cancel(&mut self, escape: bool) {
        // One in its tail was stopped: only Esc before the key that stopped
        // it comes up, where what it types would wait for that, drops it.
        if self.ending() && self.may_type() {
            return;
        }
        let recording = self.current.as_ref().is_some_and(|d| d.stopped.is_none());
        if let Some(mut d) = self.current.take() {
            d.recording.cancel();
            self.engine.reset();
            // Played at the key already, for one stopped.
            let cue = self.config.sounds && d.announced && d.stopped.is_none();
            turn_up(d.lowered.take(), cue.then(|| self.play.clone()));
            tracing::info!("dictation cancelled");
            // Whatever it typed, the next goes on from no sentence.
            self.forget();
        }
        // The one a press ended in its tail was stopped, not cancelled:
        // what it left waiting goes as this key comes up.
        if !recording {
            self.waiting = None;
        }
        if let Some(front) = self.live.take()
            && escape
        {
            self.type_final(" ", front);
        }
    }

    /// Type what the current dictation holds, unless it must not: a press
    /// not yet known to be no shortcut types nothing. A client that takes
    /// no more ends the dictation, as Esc does.
    fn type_held(&mut self) {
        let Some(d) = self.current.as_mut() else {
            return;
        };
        // What a dictation ended in its tail left waiting goes first; what
        // was heard before any speech waits for it.
        if d.held.is_empty()
            || d.halted
            || !d.announced
            || !d.tail.spoken()
            || self.waiting.is_some()
        {
            return;
        }
        if let Some((_, client)) = d.client.as_mut() {
            let text = std::mem::take(&mut d.held);
            if let Err(e) = client.type_text(&text) {
                tracing::info!("the client took no more: {e:#}");
                let action = self.trigger.on(Input::Escape);
                self.act(action);
            }
            return;
        }
        match guard(self.output.as_ref(), d.front) {
            Ok(()) => {
                let text = std::mem::take(&mut d.held);
                self.live = Some(d.front);
                match self.output.type_text(&text) {
                    Ok(()) => {
                        if let Some(typed) = d.typed.as_mut() {
                            typed.push_str(&text);
                        }
                    }
                    Err(e) => {
                        tracing::warn!("typing failed: {e:#}");
                        d.typed = None;
                    }
                }
            }
            Err(why) => {
                tracing::info!("typing stopped: {why}");
                d.halted = true;
                d.held.clear();
            }
        }
    }

    /// Type `text` where the dictation began; whether it was, all of it.
    fn type_final(&mut self, text: &str, front: Option<i64>) -> bool {
        if text.is_empty() {
            return true;
        }
        match guard(self.output.as_ref(), front) {
            Ok(()) => match self.output.type_text(text) {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!("typing failed: {e:#}");
                    false
                }
            },
            Err(why) => {
                tracing::info!("not typing: {why}");
                false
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
}

/// Why nothing may be typed now, if anything.
fn guard(output: &dyn Output, front: Option<i64>) -> Result<(), &'static str> {
    if output.secure() {
        return Err("a password field has the keyboard");
    }
    // Where the system never says what is in front (Wayland), there is
    // nothing to compare; where it did at the start and cannot now, stop.
    match (front, output.front()) {
        (Some(then), Some(now)) if then != now => Err("another window came to the front"),
        (Some(_), None) => Err("the window in front cannot be told"),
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
    use crate::trigger::HOLD;
    use anyhow::Context;
    use anyhow::Result;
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
        /// Types past a held key, as macOS does.
        past_held: bool,
        /// Characters taken back.
        erased: Arc<AtomicUsize>,
        /// Characters the cursor stands back from the end.
        at: Arc<AtomicUsize>,
    }
    impl Typed {
        /// Where the cursor is in `text`, as a byte offset.
        fn cursor(&self, text: &str) -> usize {
            before(text, text.len(), self.at.load(Ordering::SeqCst)).unwrap_or(0)
        }
    }

    /// The byte offset `chars` characters before `end` in `text`.
    fn before(text: &str, end: usize, chars: usize) -> Option<usize> {
        match chars {
            0 => Some(end),
            _ => text[..end]
                .char_indices()
                .rev()
                .nth(chars - 1)
                .map(|(i, _)| i),
        }
    }
    impl Output for Typed {
        fn front(&self) -> Option<i64> {
            *self.front.lock().unwrap()
        }
        fn secure(&self) -> bool {
            false
        }
        fn type_text(&mut self, text: &str) -> Result<()> {
            let mut typed = self.text.lock().unwrap();
            let at = self.cursor(&typed);
            typed.insert_str(at, text);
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
            let end = self.cursor(&text);
            let start = before(&text, end, chars).context("nothing to erase")?;
            text.replace_range(start..end, "");
            self.erased.fetch_add(chars, Ordering::SeqCst);
            Ok(())
        }
        fn left(&mut self, chars: usize) -> Result<()> {
            let len = self.text.lock().unwrap().chars().count();
            let at = self.at.load(Ordering::SeqCst) + chars;
            anyhow::ensure!(at <= len, "stepped past the start");
            self.at.store(at, Ordering::SeqCst);
            Ok(())
        }
        fn right(&mut self, chars: usize) -> Result<()> {
            let at = self.at.load(Ordering::SeqCst);
            anyhow::ensure!(chars <= at, "stepped past the end");
            self.at.store(at - chars, Ordering::SeqCst);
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

    #[test]
    fn held_text_is_typed_as_it_comes() {
        let typed = past_held();
        let mut s = session(vec!["Hello ", "world "], &typed);
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "", "maybe a shortcut yet");
        std::thread::sleep(ANNOUNCE);
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "Hello world");
        s.key(KeyEvent::Up, t + Duration::from_secs(2));
        past_the_tail(&mut s);
        assert_eq!(*typed.text.lock().unwrap(), "Hello world ");
    }

    /// As if the recogniser last gave text `gap` ago.
    fn quiet_for(s: &mut Session, gap: Duration) {
        s.current.as_mut().unwrap().last_speech = Instant::now() - gap;
    }

    fn english() -> Duration {
        engine::step(Language::English)
    }

    #[test]
    fn a_pause_types_the_word_held_and_the_rest_goes_on_with_it() {
        let typed = Typed::default();
        let mut s = session(vec!["Hello wor", "", "", "ld and "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "Hello");
        quiet_for(&mut s, english());
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "Hello", "a step is no pause");
        quiet_for(&mut s, english() + SETTLE);
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "Hello wor");
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "Hello world and");
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(*typed.text.lock().unwrap(), "Hello world and ");
    }

    #[test]
    fn any_language_waits_out_its_longer_step() {
        let typed = Typed::default();
        let config = Config {
            sounds: false,
            history: false,
            language: Language::Any,
            ..Config::default()
        };
        let mut s = with_config(vec!["Hello world", "", ""], &typed, config);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        quiet_for(&mut s, english() + SETTLE);
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "Hello");
        quiet_for(&mut s, engine::step(Language::Any) + SETTLE);
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "Hello world");
    }

    #[test]
    fn a_pause_types_nothing_while_the_key_would_reach_the_typing() {
        let typed = Typed::default();
        let mut s = session(vec!["Hello wor"], &typed);
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        std::thread::sleep(ANNOUNCE);
        s.tick();
        quiet_for(&mut s, english() + SETTLE);
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "", "nothing typed while held");
        s.key(KeyEvent::Up, t + Duration::from_secs(2));
        past_the_tail(&mut s);
        assert_eq!(*typed.text.lock().unwrap(), "Hello wor ");
    }

    #[test]
    fn tapped_text_is_typed_as_it_comes() {
        let typed = Typed::default();
        let mut s = session(vec!["Hello ", "world "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "Hello");
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "Hello world");
        // The press that stops it: the rest waits for the key to come up.
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        assert_eq!(*typed.text.lock().unwrap(), "Hello world");
        s.key(KeyEvent::Up, t + Duration::from_millis(80));
        past_the_tail(&mut s);
        assert_eq!(*typed.text.lock().unwrap(), "Hello world ");
    }

    #[test]
    fn held_text_waits_for_the_release_where_the_key_would_reach_it() {
        let typed = Typed::default();
        let mut s = session(vec!["Hello ", "world "], &typed);
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        std::thread::sleep(ANNOUNCE);
        s.tick();
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "", "nothing typed while held");
        s.key(KeyEvent::Up, t + Duration::from_secs(2));
        assert_eq!(*typed.text.lock().unwrap(), "Hello world", "at the release");
        past_the_tail(&mut s);
        assert_eq!(*typed.text.lock().unwrap(), "Hello world ");
    }

    #[test]
    fn escape_before_the_stopping_press_is_up_drops_the_rest() {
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
        assert_eq!(*typed.text.lock().unwrap(), "Hello world ");
        assert!(!s.recording.load(Ordering::SeqCst));
    }

    #[test]
    fn another_app_in_front_stops_typing() {
        let typed = Typed::default();
        *typed.front.lock().unwrap() = Some(1);
        let mut s = session(vec!["one ", "two ", "three "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "one");
        *typed.front.lock().unwrap() = Some(2);
        s.tick();
        s.tick();
        press(&mut s, Duration::from_millis(50));
        assert_eq!(*typed.text.lock().unwrap(), "one");
    }

    #[test]
    fn not_knowing_the_window_in_front_stops_typing() {
        let typed = Typed::default();
        *typed.front.lock().unwrap() = Some(1);
        let mut s = session(vec!["one ", "two "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        *typed.front.lock().unwrap() = None;
        s.tick();
        assert_eq!(*typed.text.lock().unwrap(), "one");
    }

    #[test]
    fn escape_drops_the_rest() {
        let typed = Typed::default();
        let mut s = session(vec!["kept ", "dropped "], &typed);
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        s.tick();
        s.key(KeyEvent::Escape, t);
        s.key(KeyEvent::Up, t + Duration::from_secs(1));
        assert_eq!(*typed.text.lock().unwrap(), "");
        assert!(!s.trigger.recording());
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
        assert!(within_2s(|| say.held() == 1), "the press never held say");
        assert!(within_2s(|| say.held() == 0), "the shortcut never let go");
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
        assert!(within_2s(|| say.held() == 0), "say still waits");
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
        assert!(within_2s(|| thread.is_finished()), "it never panicked");
        assert_eq!(say.held(), 0);
    }

    #[test]
    fn escape_after_typing_live_still_ends_with_a_space() {
        let typed = Typed::default();
        let mut s = session(vec!["Hello ", "world "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        s.key(KeyEvent::Escape, Instant::now());
        assert_eq!(*typed.text.lock().unwrap(), "Hello world ");
    }

    /// Past a held key the rest is typed as the stopping press goes down,
    /// and its tail as it ends: Esc meanwhile is the app's, and drops
    /// nothing.
    #[test]
    fn past_a_held_key_the_stopping_press_types_the_rest_and_esc_is_the_apps() {
        let typed = past_held();
        let mut s = session(vec!["Hello ", "world ", "and more "], &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        let t = Instant::now();
        s.key(KeyEvent::Down, t);
        assert_eq!(*typed.text.lock().unwrap(), "Hello world");
        assert!(
            !s.recording.load(Ordering::SeqCst),
            "Esc is no longer dictation's"
        );
        s.key(KeyEvent::Escape, t);
        s.key(KeyEvent::Up, t + Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(*typed.text.lock().unwrap(), "Hello world and more ");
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
        assert_eq!(*typed.text.lock().unwrap(), "kept");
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

    /// Whether `done` comes true within 2 s.
    pub(crate) fn within_2s(done: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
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
        assert!(within_2s(|| thread.is_finished()), "the session ran on");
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
        assert!(within_2s(|| *client.text.lock().unwrap() == "Hello world"));
        assert_eq!(*keyboard.text.lock().unwrap(), "");
        tx.send(Event::ClientDone(1)).unwrap();
        assert!(within_2s(|| client.text.lock().unwrap().ends_with(' ')));
        assert_eq!(*client.text.lock().unwrap(), "Hello world ");
        assert_eq!(*keyboard.text.lock().unwrap(), "");
        assert!(
            within_2s(|| Arc::strong_count(&client.text) == 1),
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
        assert!(within_2s(|| !status.lock().unwrap().recording));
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
        assert!(within_2s(|| keyboard.text.lock().unwrap().ends_with(' ')));
        assert_eq!(*keyboard.text.lock().unwrap(), "one two ");
        tx.send(Event::ClientDone(7)).unwrap();
        tx.send(Event::Key(KeyEvent::Down, Instant::now())).unwrap();
        assert!(within_2s(|| status.lock().unwrap().recording));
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
        assert!(within_2s(|| *client.text.lock().unwrap() == "Hello world"));
        assert!(status.lock().unwrap().recording, "cancelled by another key");

        let t = Instant::now();
        tx.send(Event::Key(KeyEvent::Down, t)).unwrap();
        tx.send(Event::Key(KeyEvent::Up, t + Duration::from_millis(50)))
            .unwrap();
        assert!(
            within_2s(|| Arc::strong_count(&client.text) == 1),
            "the key did not stop it"
        );
        assert_eq!(*client.text.lock().unwrap(), "Hello world ");
        assert_eq!(status.lock().unwrap().dictations, 1);

        let cancelled = Typed::default();
        assert!(hear(&tx, &cancelled, 2));
        tx.send(Event::Key(KeyEvent::Escape, Instant::now()))
            .unwrap();
        assert!(
            within_2s(|| Arc::strong_count(&cancelled.text) == 1),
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
        assert_eq!(typed_now(&typed), "Hello", "the release types what waited");
        s.tick();
        assert_eq!(typed_now(&typed), "Hello world", "heard in the tail");
        past_the_tail(&mut s);
        assert!(tape.stopped().is_some(), "the tail never ended");
        assert_eq!(typed_now(&typed), "Hello world again ");
        assert_eq!(s.status.lock().unwrap().dictations, 1);
    }

    /// The session ends the tail on its own, once it has passed, with no
    /// event to wake it.
    #[test]
    fn the_tail_ends_on_time_without_another_event() {
        let tape = Tape::default();
        let typed = Typed::default();
        let (tx, _thread) = running(taped(vec!["Hello "], &typed, &tape));
        let up = Instant::now();
        tx.send(Event::Key(KeyEvent::Down, up - HOLD)).unwrap();
        tx.send(Event::Key(KeyEvent::Up, up)).unwrap();
        assert!(
            within_2s(|| tape.stopped().is_some()),
            "the tail never ended"
        );
        let after = tape.stopped().unwrap() - up;
        assert!(after >= tail::BASE, "stopped {after:?} after the key");
        assert!(after < tail::BASE + POLL, "stopped {after:?} after the key");
        assert!(within_2s(|| typed_now(&typed) == "Hello "));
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
        assert_eq!(typed_now(&typed), "Hello", "typed with the key down");
        assert!(s.recording.load(Ordering::SeqCst));
        s.engine = Box::new(Script(vec!["Next "]));
        s.tick();
        s.key(KeyEvent::Up, t + Duration::from_millis(100));
        s.tick();
        assert_eq!(typed_now(&typed), "Hello world Next");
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
        assert!(within_2s(|| thread.is_finished()), "the session ran on");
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
    /// "Okay." or "Yeah.": nothing of it is typed, live or at the end, kept
    /// or heard again.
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
        assert_eq!(typed_now(&typed), "", "typed live");
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert!(s.current.is_none(), "still in its tail");
        assert_eq!(typed_now(&typed), "");
        assert_eq!(asked.load(Ordering::SeqCst), 0, "heard again");
        assert!(history::load(&s.files.history).is_empty(), "kept");
    }

    /// The words after the one heard otherwise stay as typed: only it is
    /// taken back, and the cursor ends where it began, at the end.
    #[test]
    fn a_word_heard_otherwise_is_put_right_in_place() {
        let typed = past_held();
        let (mut s, _, _) = twice(
            vec!["The demon ", "crashes when it closes "],
            " The daemon crashes when it closes",
            &typed,
        );
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "The daemon crashes when it closes ");
        assert_eq!(erased(&typed), "demon ".len());
        assert_eq!(typed.at.load(Ordering::SeqCst), 0, "back at the end");
    }

    /// Heard again whole, the dictation is taken back to the first word
    /// heard otherwise, and the rest typed as heard the second time.
    #[test]
    fn a_dictation_heard_otherwise_again_is_fixed_from_the_first_word_that_differs() {
        let typed = past_held();
        let (mut s, _, _) = twice(
            vec!["The demon ", "crashes "],
            " The daemon crashes when it closes",
            &typed,
        );
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        assert_eq!(typed_now(&typed), "The demon crashes");
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "The daemon crashes when it closes ");
        assert_eq!(erased(&typed), "demon crashes ".len());
    }

    /// The text filter's rules hold for the second hearing too: fillers
    /// dropped and the capital moved on, so only a real difference is
    /// fixed.
    #[test]
    fn heard_the_same_again_nothing_is_taken_back() {
        let typed = past_held();
        let (mut s, _, asked) = twice(vec!["Um, so we ", "start "], " Um, so we start", &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(asked.load(Ordering::SeqCst), 1, "heard again");
        assert_eq!(typed_now(&typed), "So we start ");
        assert_eq!(erased(&typed), 0);
    }

    /// A key typed or a click made after the release may have moved the
    /// text: it stands as typed.
    #[test]
    fn a_key_after_the_release_leaves_the_text_as_typed() {
        let typed = past_held();
        let (mut s, touched, _) = twice(vec!["The demon "], " The daemon", &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        press(&mut s, Duration::from_millis(50));
        touched.fetch_add(1, Ordering::SeqCst);
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "The demon ");
        assert_eq!(erased(&typed), 0);
    }

    /// A click while a tapped dictation runs, which moves the cursor but
    /// cancels nothing, leaves it as typed too, and it is never heard
    /// again.
    #[test]
    fn a_click_during_the_dictation_leaves_the_text_as_typed() {
        let typed = past_held();
        let (mut s, touched, asked) = twice(vec!["The demon "], " The daemon", &typed);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        touched.fetch_add(1, Ordering::SeqCst);
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "The demon ");
        assert_eq!(asked.load(Ordering::SeqCst), 0);
    }

    /// Typing that stopped, as another window came to the front, is
    /// never fixed.
    #[test]
    fn a_dictation_that_stopped_typing_is_not_fixed() {
        let typed = past_held();
        *typed.front.lock().unwrap() = Some(1);
        let (mut s, _, asked) = twice(
            vec!["The demon ", "crashes "],
            " The daemon crashes",
            &typed,
        );
        press(&mut s, Duration::from_millis(100));
        s.tick();
        *typed.front.lock().unwrap() = Some(2);
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "The demon");
        assert_eq!(asked.load(Ordering::SeqCst), 0);
    }

    /// More than 200 characters back, the text stands.
    #[test]
    fn a_fix_that_would_take_back_over_200_characters_is_not_made() {
        let typed = past_held();
        let long: &'static str = Box::leak("and on ".repeat(30).into_boxed_str());
        let (mut s, _, asked) = twice(
            vec!["The demon ", long],
            &format!(" The daemon {long}"),
            &typed,
        );
        press(&mut s, Duration::from_millis(100));
        s.tick();
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert_eq!(typed_now(&typed), format!("The demon {long}"));
        assert_eq!(erased(&typed), 0);
    }

    /// A client's words were sent back as heard: nothing is fixed.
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

    /// Where no key watcher counts keys and clicks, nothing is fixed.
    #[test]
    fn without_the_key_watched_nothing_is_fixed() {
        let typed = past_held();
        let config = Config {
            sounds: false,
            history: false,
            ..Config::default()
        };
        let asked = Arc::new(AtomicUsize::new(0));
        let engine = Twice {
            script: Script(vec!["The demon "]),
            again: Some(" The daemon".into()),
            asked: asked.clone(),
            as_one: None,
            joins: Joins::default(),
        };
        let mut s = with_config(vec![], &typed, config);
        s.engine = Box::new(engine);
        press(&mut s, Duration::from_millis(100));
        s.tick();
        press(&mut s, Duration::from_millis(50));
        past_the_tail(&mut s);
        assert_eq!(typed_now(&typed), "The demon ");
        assert_eq!(asked.load(Ordering::SeqCst), 0);
    }

    /// History keeps the dictation as fixed.
    #[test]
    fn history_keeps_the_fixed_text() {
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
        dictate_fixed(s, script, &format!(" {script}"), as_one)
    }

    /// As `dictate`, heard `again` whole.
    fn dictate_fixed(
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

    /// A sentence said over two presses: heard as one stretch, the full
    /// stop that ended the first goes, and the capital of the second.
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
        assert_eq!(erased(&typed), ". B".len());
        assert_eq!(typed.at.load(Ordering::SeqCst), 0, "back at the end");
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

    /// The second is fixed as any dictation is, and then the join.
    #[test]
    fn the_second_dictation_is_fixed_and_then_joined() {
        let typed = past_held();
        let (mut s, _) = watched(&typed);
        dictate(&mut s, "Pay the installment. ", ("", ""));
        dictate_fixed(
            &mut s,
            "But actually it weights. ",
            " But actually it waits.",
            (" Pay the installment", " but actually it waits."),
        );
        assert_eq!(
            typed_now(&typed),
            "Pay the installment but actually it waits. "
        );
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

    /// A key or a click between the two may have moved the text: they
    /// are not heard together.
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

    /// The join counts against the 200 characters a fix may reach back.
    #[test]
    fn a_join_over_200_characters_back_is_not_made() {
        let typed = past_held();
        let (mut s, _) = watched(&typed);
        dictate(&mut s, "Pay the installment. ", ("", ""));
        let long: &'static str =
            Box::leak(format!("But {}", "and on ".repeat(29)).into_boxed_str());
        let then = format!(" but {}", "and on ".repeat(29));
        let second = dictate(&mut s, long, (" Pay the installment", &then));
        assert_eq!(second.asked(), 1);
        assert_eq!(typed_now(&typed), format!("Pay the installment. {long}"));
        assert_eq!(erased(&typed), 0);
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
