//! The speak flow: validate, queue, return.
//! Two worker threads drain the queue in order: one synthesises, one plays.
//! An utterance is synthesised a sentence at a time (see `tts::sentences`),
//! so its first sentence plays while the next is made, each queued to
//! follow the one before it after a short pause, as one reply rather than
//! stitched clips; another agent's reply straight after waits a longer
//! one, so a new speaker is heard as one. Each utterance carries its
//! language and the voice of the agent that asked for it; every language
//! is spoken in that voice. They wait in line, so the first in it is the
//! one being said, and its agent the one speaking.

use crate::agents::{Id, Pid};
use crate::config::Settings;
use crate::engine::{Output, Pcm, Tts};
use crate::language::Language;
use crate::mute::{Mute, Window};
use crate::store::{self, Recorder, ReplyKey};
use crate::tts::pocket::text::respell;
use crate::tts::sentences::pieces;
use crate::vocabulary::Respelling;
use crate::voices::Voice;
use anyhow::{Result, anyhow, bail};
use common::Changed;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

/// The request itself was malformed, as opposed to speech failing at run
/// time. Callers can tell the two apart with `downcast_ref`.
#[derive(Debug)]
pub struct InvalidText(pub String);

impl std::fmt::Display for InvalidText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InvalidText {}

/// Who says an utterance: the agent's process, and its name, the
/// directory of its project entry, if any, its working folder, and the
/// label it gives itself, if any, as `/health` lists them.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Speaker {
    pub pid: Pid,
    pub name: String,
    pub project: Option<String>,
    /// Where the agent works, for a card to name it by when `project` is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl Speaker {
    pub fn id(&self) -> Id {
        Id {
            pid: self.pid,
            label: self.label.clone(),
        }
    }
}

/// A queued utterance. `since` is the output generation when it was
/// accepted; any interrupt after that discards it. `done` is its place in
/// line, given up when the utterance is dropped, however that happens.
struct Utterance {
    text: String,
    language: Language,
    settings: Settings,
    since: u64,
    done: Claim,
    /// The reply this utterance was queued as, for `store`; `None` for
    /// `/say`, which is the user's own preview and is never recorded.
    reply: Option<ReplyKey>,
    /// Who says it: the agent, `None` for `/say`.
    speaker: Option<Id>,
}

/// What the synthesiser hands the player, in order.
enum Synthesised {
    /// A piece of an utterance, ready to follow the one before it.
    Piece {
        pcm: Pcm,
        /// The user's volume, for the output to play it at.
        gain: f32,
        since: u64,
        speaker: Option<Id>,
    },
    /// The end of an utterance, which counts as speaking until all of it
    /// has played.
    End {
        since: u64,
        done: Claim,
        reply: Option<ReplyKey>,
        speaker: Option<Id>,
    },
}

pub struct Speech {
    /// Utterances queued or playing, in the order they are said.
    line: Arc<Line>,
    output: Arc<dyn Output>,
    queue: Sender<Utterance>,
    max_chars: usize,
    /// Whether agents' `say` is muted; `/say` ignores it.
    mute: Mute,
    /// Agents' `say` muted as well, apart from `mute`, while a `Held`
    /// lasts: for a recording, which leaves the user's own mute as it was.
    held: Arc<Mute>,
    /// Closed while a `Deferred` lasts: the player waits at it.
    gate: Arc<Gate>,
    /// Where a queued reply's row goes, shared with the synth and play
    /// threads.
    recorder: Arc<dyn Recorder>,
    /// Where every agent reply is also written out, if anywhere.
    log: Option<Transcript>,
    /// Told when the line or the gate changes, or whether speech is muted.
    changed: Changed,
    /// Whether it was muted when `changed` was last told of that.
    told_muted: AtomicBool,
}

/// Agents' speech kept muted by `Speech::hold`: dropped, it speaks again.
pub struct Held(Arc<Mute>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.clear();
    }
}

/// What agents say kept waiting by `Speech::defer`: dropped, it plays.
pub struct Deferred {
    gate: Arc<Gate>,
    until: Instant,
    changed: Changed,
}

impl Drop for Deferred {
    fn drop(&mut self) {
        self.gate.open(self.until);
        self.changed.tell();
    }
}

/// Every agent reply, appended to a file as a line of JSON with its agent,
/// text and language, for an eval to see what was said: the file `woofer
/// run say --serve-only --speak-log FILE` names.
pub struct Transcript(std::sync::Mutex<std::fs::File>);

impl Transcript {
    /// Appends to the file at `path`, created if missing.
    pub fn open(path: &std::path::Path) -> Result<Self> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| anyhow!("cannot open {}: {e}", path.display()))?;
        Ok(Self(std::sync::Mutex::new(file)))
    }

    fn write(&self, agent: &str, text: &str, language: Language) {
        use std::io::Write;
        let line = serde_json::json!({ "agent": agent, "text": text, "language": language.code() });
        let mut file = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = writeln!(file, "{line}") {
            tracing::warn!("speech log: {e}");
        }
    }
}

impl Speech {
    /// `fallback` speaks an utterance whose own voice cannot be readied:
    /// the user's voice. Replies are queued and spoken but never
    /// recorded; see `recording`.
    pub fn new(
        tts: Arc<dyn Tts>,
        output: Arc<dyn Output>,
        max_chars: usize,
        fallback: &'static Voice,
    ) -> Self {
        let silent = Arc::new(store::Silent);
        Self::recording(tts, output, max_chars, fallback, silent)
    }

    /// As `new`, but records every agent reply through `recorder`, off
    /// the caller's thread, once it is known how long it played.
    pub fn recording(
        tts: Arc<dyn Tts>,
        output: Arc<dyn Output>,
        max_chars: usize,
        fallback: &'static Voice,
        recorder: Arc<dyn Recorder>,
    ) -> Self {
        let (queue, utterances) = mpsc::channel();
        // A rendezvous: synthesis runs ahead of playback no further than the
        // player takes pieces, which is all of an utterance for an output
        // that queues and one piece for one that plays each whole.
        let (ready, synthesised) = mpsc::sync_channel(0);
        let (out, rec) = (output.clone(), recorder.clone());
        spawn("say-synth", move || {
            synthesise(utterances, tts, fallback, out, ready, rec)
        });
        let (out, rec) = (output.clone(), recorder.clone());
        let gate = Arc::new(Gate::default());
        let waiting = gate.clone();
        spawn("say-play", move || play(synthesised, out, rec, &waiting));
        Self {
            line: Arc::default(),
            output,
            queue,
            max_chars,
            mute: Mute::default(),
            held: Arc::default(),
            gate,
            recorder,
            log: None,
            changed: Changed::default(),
            told_muted: AtomicBool::new(false),
        }
    }

    /// As it was, and writing every agent reply to `log` as well.
    pub fn logging(self, log: Transcript) -> Self {
        Self {
            log: Some(log),
            ..self
        }
    }

    /// As it was, telling `changed` each time a place in line is taken
    /// or given up, and as the gate closes and opens: what `speaking` and
    /// `speaker` answer may then differ. Before anything is said.
    pub fn telling(self, changed: Changed) -> Self {
        let line = Arc::new(Line {
            changed: changed.clone(),
            ..Line::default()
        });
        Self {
            line,
            changed,
            ..self
        }
    }

    /// As it was, muted as `file` keeps the user's mute, and keeping it
    /// there from now on, so woofer restarting leaves it as it was.
    pub fn keeping_mute(self, file: PathBuf) -> Self {
        Self {
            mute: Mute::kept(file),
            ..self
        }
    }

    /// Validates text: trims and checks length. Returns the trimmed text or an error.
    fn checked(&self, text: &str) -> Result<String> {
        let text = text.trim().to_string();
        let chars = text.chars().count();
        if chars == 0 || chars > self.max_chars {
            return Err(InvalidText(format!(
                "speech must contain 1 to {} characters",
                self.max_chars
            ))
            .into());
        }
        Ok(text)
    }

    /// Enqueues a validated utterance, recorded as `agent`'s reply when
    /// given one, each of `said`'s terms spoken as its respelling.
    fn enqueue(
        &self,
        text: String,
        language: Language,
        settings: Settings,
        agent: Option<String>,
        speaker: Option<Speaker>,
        said: &[Respelling],
    ) -> Result<()> {
        // Refused with the reason, where it would be queued and never
        // heard.
        self.output.check()?;
        // Captured before it counts as speaking, so an interrupt at any
        // point from here on discards this utterance.
        let since = self.output.generation();
        let reply = agent.map(|agent| {
            let key = store::next_reply_key();
            let characters = text.chars().count() as u32;
            self.recorder.queue_reply(
                key,
                store::Reply {
                    at: crate::db::now(),
                    agent,
                    voice: settings.voice.id.to_string(),
                    language: language.code().to_string(),
                    characters,
                },
            );
            key
        });
        // Counted as written, spoken as the agent's project says it.
        let text = respell(&text, said);
        // In line and queued in one step, so the line keeps the queue's
        // order when two agents speak at once.
        let id = speaker.as_ref().map(Speaker::id);
        let refused = {
            let mut places = self.line.places();
            let done = Claim::new(&self.line, &mut places, speaker);
            let utterance = Utterance {
                text,
                language,
                settings,
                since,
                done,
                reply,
                speaker: id,
            };
            // Fails only once the workers are gone. The utterance comes
            // back with the error, dropped once the line is let go, and
            // no longer counts as speaking.
            self.queue.send(utterance).err()
        };
        self.changed.tell();
        if refused.is_some() {
            bail!("speech worker stopped");
        }
        Ok(())
    }

    /// Whether anything is queued or playing.
    pub fn speaking(&self) -> bool {
        !self.line.places().is_empty()
    }

    /// Whether speech is on its way: queued or playing, and not kept
    /// waiting for a dictation by a `Deferred`.
    pub fn sounding(&self) -> bool {
        self.speaking() && !self.gate.closed()
    }

    /// Whose reply is being synthesised or played. `None` when nothing
    /// is, for `/say`, and while a `Deferred` keeps what is said waiting
    /// for a dictation, when it is not heard.
    pub fn speaker(&self) -> Option<Speaker> {
        if self.gate.closed() {
            return None;
        }
        let places = self.line.places();
        places.front().and_then(|place| place.speaker.clone())
    }

    /// Queues `text`, written in `language`, to be spoken with
    /// `settings`, and returns without waiting for any audio. Never
    /// recorded: for `/say`, the user's own preview.
    pub fn speak(&self, text: &str, language: Language, settings: Settings) -> Result<()> {
        let text = self.checked(text)?;
        self.enqueue(text, language, settings, None, None, &[])
    }

    /// Queues `text` as `agent`'s reply, to be spoken with `settings`,
    /// recorded once it is known how long it played, and logged first if
    /// there is a log. `speaker` is the agent, whose process and label
    /// tell two of one name apart, so a reply that follows another's waits
    /// a beat longer, with what `speaker()` names it by.
    pub fn speak_for(
        &self,
        agent: &str,
        speaker: Option<Speaker>,
        text: &str,
        language: Language,
        settings: Settings,
    ) -> Result<()> {
        self.speak_for_with(agent, speaker, text, language, settings, &[])
    }

    /// As `speak_for`, each of `said`'s terms spoken as its respelling:
    /// the vocabulary of the agent's project, which goes before the
    /// user's. The reply is logged and counted as written.
    pub fn speak_for_with(
        &self,
        agent: &str,
        speaker: Option<Speaker>,
        text: &str,
        language: Language,
        settings: Settings,
        said: &[Respelling],
    ) -> Result<()> {
        let text = self.checked(text)?;
        if let Some(log) = &self.log {
            log.write(agent, &text, language);
        }
        let agent = Some(agent.to_string());
        self.enqueue(text, language, settings, agent, speaker, said)
    }

    /// Speaks `text` in place of whatever is playing or queued. Text that
    /// is refused interrupts nothing. Never recorded: for `/say`, the
    /// user's own preview.
    pub fn cut_in(&self, text: &str, language: Language, settings: Settings) -> Result<()> {
        let text = self.checked(text)?;
        self.interrupt();
        self.enqueue(text, language, settings, None, None, &[])
    }

    /// Stops what is playing and drops what is queued. Nothing is muted:
    /// what is said next plays.
    pub fn hush(&self) {
        self.interrupt();
    }

    /// Mutes agent speech until `unmute`, or for `span`: stops what is
    /// playing and drops what is queued. Muting again replaces the span.
    pub fn mute(&self, span: Option<Duration>) {
        self.mute.set(span);
        self.interrupt();
        self.tell_muted();
    }

    /// Mutes agent speech as `mute` does until `end`, a time of day the
    /// user named.
    pub fn mute_until(&self, end: SystemTime) {
        self.mute.set_until(end);
        self.interrupt();
        self.tell_muted();
    }

    /// Unmutes agent speech. Idempotent.
    pub fn unmute(&self) {
        self.mute.clear();
        self.tell_muted();
    }

    /// Sets the quiet hours, in which agent speech is muted every day,
    /// or none. As they begin, stops what is playing and drops what is
    /// queued, as `mute` does. `unmute` in them lets agents speak until
    /// the next begin. Called every second, so it also tells of a mute
    /// or a hold that ended by itself.
    pub fn quiet_hours(&self, window: Option<Window>) {
        if self.mute.quiet_hours(window) {
            self.interrupt();
        }
        self.tell_muted();
    }

    /// Tells `changed` if whether speech is muted differs from what it
    /// was last told.
    fn tell_muted(&self) {
        let muted = self.muted();
        if self.told_muted.swap(muted, Ordering::SeqCst) != muted {
            self.changed.tell();
        }
    }

    /// Mutes agent speech as `mute` does until the `Held` is dropped, or
    /// for `span` at most, should it never be; the user's own mute, and
    /// `unmute`, leave it alone.
    pub fn hold(&self, span: Duration) -> Held {
        self.held.set(Some(span));
        self.interrupt();
        Held(self.held.clone())
    }

    /// Keeps what is said next waiting until the `Deferred` is dropped,
    /// or for `span` at most, should it never be: then it plays, in
    /// order. What is playing plays on. For the key going down, which may
    /// be a shortcut; once the press is a dictation, which is not to be
    /// talked over, `hush` stops what is playing and drops what waits,
    /// and the `Deferred` holds. Nothing is muted.
    pub fn defer(&self, span: Duration) -> Deferred {
        let until = self.gate.close(span);
        self.changed.tell();
        Deferred {
            gate: self.gate.clone(),
            until,
            changed: self.changed.clone(),
        }
    }

    /// Whether agent speech is muted, by the user, quiet hours or a
    /// `Held`.
    pub fn muted(&self) -> bool {
        self.mute.is_on() || self.held.is_on()
    }

    /// Whether quiet hours are what mutes agent speech, rather than a
    /// mute of the user's that outlasts them.
    pub fn quiet(&self) -> bool {
        self.mute.quiet()
    }

    /// How long a timed mute, or quiet hours, have left.
    pub fn unmute_in(&self) -> Option<Duration> {
        self.mute.left()
    }

    /// When a mute until a time of day, or quiet hours, end.
    pub fn unmute_at(&self) -> Option<SystemTime> {
        self.mute.until()
    }

    /// When a timed mute, or quiet hours, end, however they were set.
    pub fn mute_ends(&self) -> Option<SystemTime> {
        self.mute.ends()
    }

    /// Interrupts the output, and wakes the player should it wait at the
    /// gate, so what it holds is dropped at once.
    fn interrupt(&self) {
        self.output.interrupt();
        self.gate.wake();
    }
}

/// Synthesises queued utterances in order, a piece at a time, and hands
/// each piece to the player, stopping at an interrupt. An utterance whose
/// voice cannot be readied, say because its download failed, is spoken in
/// `fallback` in its own language. A piece that fails
/// is left out.
fn synthesise(
    utterances: Receiver<Utterance>,
    tts: Arc<dyn Tts>,
    fallback: &'static Voice,
    output: Arc<dyn Output>,
    ready: SyncSender<Synthesised>,
    recorder: Arc<dyn Recorder>,
) {
    for Utterance {
        text,
        language,
        settings,
        since,
        done,
        reply,
        speaker,
    } in utterances
    {
        if output.generation() != since {
            // Dropped before anything played: 0 ms, resolved here since
            // nothing about this utterance reaches the player.
            if let Some(key) = reply {
                recorder.reply_played(key, 0);
            }
            continue;
        }
        let voice = match guarded(|| tts.prepare(settings.voice)) {
            Ok(()) => settings.voice,
            Err(e) => {
                tracing::warn!(
                    "voice {}: {e:#}; speaking with {}",
                    settings.voice.id,
                    fallback.id
                );
                fallback
            }
        };
        for piece in pieces(&text) {
            if output.generation() != since {
                break;
            }
            let spoken = guarded(|| tts.synthesize_in(piece.text, language, voice));
            // An interrupt during synthesis: nothing more reaches the speaker.
            if output.generation() != since {
                break;
            }
            let pcm = match spoken {
                Ok(pcm) => pcm,
                Err(e) => {
                    tracing::warn!("speech synthesis: {e:#}");
                    continue;
                }
            };
            let pause = if piece.ends_sentence {
                SENTENCE_PAUSE
            } else {
                CLAUSE_PAUSE
            };
            let pcm = shaped(pcm, pause);
            let piece = Synthesised::Piece {
                pcm,
                gain: settings.volume as f32,
                since,
                speaker: speaker.clone(),
            };
            if ready.send(piece).is_err() {
                return;
            }
        }
        let end = Synthesised::End {
            since,
            done,
            reply,
            speaker,
        };
        if ready.send(end).is_err() {
            return;
        }
    }
}

/// Queues each piece to follow the one before it, and at the end of an
/// utterance waits for it to play. An interrupt ends the wait at once.
/// A piece waits at `gate` while it is closed, the synthesiser free to
/// make the next meanwhile, so it plays at once as the gate opens. An
/// utterance that follows another speaker's opens with what `turn` says.
/// Timed in wall-clock milliseconds from the first piece's sound to the
/// end of the wait, which is 0 for an utterance that never queued a
/// piece and less than the whole utterance for one cut off partway;
/// recorded through `recorder` for whichever reply this utterance was.
fn play(
    synthesised: Receiver<Synthesised>,
    output: Arc<dyn Output>,
    recorder: Arc<dyn Recorder>,
    gate: &Gate,
) {
    let mut started: Option<Instant> = None;
    let mut last: Option<Ended> = None;
    for item in synthesised {
        let played = match item {
            Synthesised::Piece {
                mut pcm,
                gain,
                since,
                speaker,
            } => {
                gate.wait(|| output.generation() != since);
                if started.is_none() {
                    let pause = turn(last.as_ref(), since, speaker.as_ref());
                    // Before the piece, in one run, so it waits as long
                    // on any output and an interrupt drops it with it.
                    let lead = silence(pause, pcm.rate);
                    pcm.samples.splice(..0, std::iter::repeat_n(0.0, lead));
                    started = Some(Instant::now() + pause);
                }
                guarded(|| output.queue_since(since, &pcm.samples, pcm.rate, gain))
            }
            Synthesised::End {
                since,
                done,
                reply,
                speaker,
            } => {
                let played = guarded(|| output.drain_since(since));
                // Stopped for every utterance, so that one that is no
                // reply, a preview, adds nothing to the reply after it.
                let start = started.take();
                let ms = start.map_or(0, |s| s.elapsed().as_millis() as u64);
                if let Some(key) = reply {
                    recorder.reply_played(key, ms);
                }
                if output.generation() != since {
                    last = None;
                } else if start.is_some() {
                    last = Some(Ended {
                        speaker,
                        since,
                        at: Instant::now(),
                    });
                }
                drop(done);
                played
            }
        };
        if let Err(e) = played {
            tracing::warn!("speech playback: {e:#}");
        }
    }
}

/// Silence after a sentence: about what a voice leaves
/// between two sentences it speaks in one go.
pub const SENTENCE_PAUSE: Duration = Duration::from_millis(400);
/// Silence after a clause of a sentence spoken in pieces.
pub const CLAUSE_PAUSE: Duration = Duration::from_millis(150);
/// Silence between one agent's reply and another's that follows it: a
/// beat longer than `SENTENCE_PAUSE`, so a new speaker is heard as one,
/// even in the same voice.
const SPEAKER_PAUSE: Duration = Duration::from_millis(800);
/// Quieter than this, a window at a piece's edge is silence: -60 dBFS.
const SILENCE_RMS: f32 = 0.001;
/// The windows a piece's edges are judged in.
const WINDOW: Duration = Duration::from_millis(10);
/// Windows of sound in a row that begin or end a piece's sound, so a click
/// alone is not its start: Pocket opens a piece with one, then up to half
/// a second of silence before it speaks.
const RUN: usize = 3;
/// Kept either side of a piece's sound when its silence is trimmed.
const MARGIN: Duration = Duration::from_millis(10);
/// The ramp at either end of a piece, so no edge clicks.
const FADE: Duration = Duration::from_millis(5);
/// What a piece plays at, at volume 1.0: Pocket peaks near full scale,
/// as loud as mastered music, and speech belongs under it.
const LEVEL: f64 = 0.5;

/// Samples in `pause` at `rate`.
fn silence(pause: Duration, rate: u32) -> usize {
    (pause.as_secs_f64() * f64::from(rate)).round() as usize
}

/// `pcm` ready to follow the piece before it: the silence the engine
/// leaves around its speech trimmed, its ends faded, scaled to `LEVEL`, and
/// `pause` of silence after it, so every piece is spaced alike. The user's
/// volume is the output's to apply. Public for the round trips, which hear
/// what say plays.
pub fn shaped(pcm: Pcm, pause: Duration) -> Pcm {
    let Pcm { samples, rate } = pcm;
    let window = silence(WINDOW, rate).max(1);
    let margin = silence(MARGIN, rate);
    let loud: Vec<bool> = samples
        .chunks(window)
        .map(|w| crate::engine::rms(w) >= SILENCE_RMS)
        .collect();
    let sounding = |run: &[bool]| run.iter().all(|&l| l);
    // A sound too short for a run is judged by its loud windows alone.
    let first = loud
        .windows(RUN)
        .position(sounding)
        .or_else(|| loud.iter().position(|&l| l));
    let last = loud
        .windows(RUN)
        .rposition(sounding)
        .map(|i| i + RUN - 1)
        .or_else(|| loud.iter().rposition(|&l| l));
    let (start, end) = match (first, last) {
        (Some(first), Some(last)) => (
            (first * window).saturating_sub(margin),
            ((last + 1) * window + margin).min(samples.len()),
        ),
        _ => (0, 0),
    };
    let mut out: Vec<f32> = samples[start..end]
        .iter()
        .map(|s| s * LEVEL as f32)
        .collect();
    let fade = silence(FADE, rate).min(out.len() / 2);
    let n = out.len();
    for i in 0..fade {
        let gain = i as f32 / fade as f32;
        out[i] *= gain;
        out[n - 1 - i] *= gain;
    }
    out.resize(n + silence(pause, rate), 0.0);
    Pcm { samples: out, rate }
}

/// The utterance that last played to its end.
struct Ended {
    speaker: Option<Id>,
    /// The output generation it was queued in.
    since: u64,
    at: Instant,
}

/// The silence to open an utterance by `speaker`, queued in generation
/// `since`, after `last`: what makes the gap from another speaker's
/// `SPEAKER_PAUSE`, counting the `SENTENCE_PAUSE` that ends every
/// utterance and the time since it ended. None after the same speaker,
/// after an interrupt or when nothing played before it, and none once
/// that gap has passed in silence.
fn turn(last: Option<&Ended>, since: u64, speaker: Option<&Id>) -> Duration {
    match last {
        Some(last) if last.since == since && last.speaker.as_ref() != speaker => {
            SPEAKER_PAUSE.saturating_sub(SENTENCE_PAUSE + last.at.elapsed())
        }
        _ => Duration::ZERO,
    }
}

/// Runs engine work, turning a panic into an error so the worker lives on.
fn guarded<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(anyhow!("engine panicked")))
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .expect("spawn speech worker");
}

/// Where the player waits while a dictation lasts: closed while a
/// `Deferred` is held and its span has yet to pass.
#[derive(Default)]
struct Gate {
    /// When each `Deferred` held lets go by itself.
    until: Mutex<Vec<Instant>>,
    changed: Condvar,
}

impl Gate {
    /// Closes it for `span` at most; returns when that ends, for `open`.
    fn close(&self, span: Duration) -> Instant {
        let until = Instant::now() + span;
        self.until().push(until);
        until
    }

    /// Whether a `Deferred` holds it closed.
    fn closed(&self) -> bool {
        let now = Instant::now();
        self.until().iter().any(|&until| until > now)
    }

    /// Lets go of the `close` that returned `until`.
    fn open(&self, until: Instant) {
        let mut held = self.until();
        if let Some(i) = held.iter().position(|&t| t == until) {
            held.swap_remove(i);
        }
        self.changed.notify_all();
    }

    /// Wakes a wait, so it looks again at whether it was `interrupted`.
    /// Locked first: a wait between its look and its sleep is not missed.
    fn wake(&self) {
        let _held = self.until();
        self.changed.notify_all();
    }

    /// Returns once the gate is open, or as soon as `interrupted`.
    fn wait(&self, interrupted: impl Fn() -> bool) {
        let mut held = self.until();
        loop {
            let left = held
                .iter()
                .max()
                .and_then(|until| until.checked_duration_since(Instant::now()));
            let Some(left) = left.filter(|left| !left.is_zero()) else {
                return;
            };
            if interrupted() {
                return;
            }
            held = self
                .changed
                .wait_timeout(held, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn until(&self) -> MutexGuard<'_, Vec<Instant>> {
        self.until.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Utterances queued or playing, each by its `Claim`, in the order they
/// are said: the first is the one being synthesised or played.
#[derive(Default)]
struct Line {
    places: Mutex<VecDeque<Place>>,
    next: AtomicU64,
    /// Told once a place is given up; one taken, `enqueue` tells.
    changed: Changed,
}

impl Line {
    fn places(&self) -> MutexGuard<'_, VecDeque<Place>> {
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// An utterance's place in line: which it is and who says it.
struct Place {
    id: u64,
    speaker: Option<Speaker>,
}

/// One utterance's place in line, given up when dropped.
struct Claim {
    line: Arc<Line>,
    id: u64,
}

impl Claim {
    /// The last place in `line`, whose `places` the caller holds, for
    /// what `speaker` says.
    fn new(line: &Arc<Line>, places: &mut VecDeque<Place>, speaker: Option<Speaker>) -> Self {
        let id = line.next.fetch_add(1, Ordering::Relaxed);
        places.push_back(Place { id, speaker });
        Self {
            line: line.clone(),
            id,
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut places = self.line.places();
        if let Some(i) = places.iter().position(|place| place.id == self.id) {
            places.remove(i);
        }
        drop(places);
        self.line.changed.tell();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{RecordingTts, ToneTts};
    use crate::voices::{default_voice, find};
    use std::sync::Mutex;
    use std::sync::atomic::AtomicU64;
    use std::time::Instant;

    /// 20 ms of tone per character at 24 kHz.
    const PER_CHAR: usize = 480;

    /// What a sentence of `chars` characters queues: its tone, then the
    /// pause after it.
    fn sentence(chars: usize) -> usize {
        chars * PER_CHAR + silence(SENTENCE_PAUSE, 24_000)
    }

    const ENGLISH: Language = Language::English;

    /// Logs the length of each utterance it starts and takes `delay` to play
    /// it, stopping early on an interrupt, as the real player does.
    #[derive(Default)]
    struct FakeSpeaker {
        delay: Duration,
        generation: AtomicU64,
        played: Mutex<Vec<usize>>,
    }

    impl FakeSpeaker {
        fn played(&self) -> Vec<usize> {
            self.played.lock().unwrap().clone()
        }
    }

    impl Output for FakeSpeaker {
        fn play_since(&self, since: u64, samples: &[f32], _rate: u32) -> Result<bool> {
            if self.generation() != since {
                return Ok(true);
            }
            self.played.lock().unwrap().push(samples.len());
            let deadline = Instant::now() + self.delay;
            while Instant::now() < deadline {
                if self.generation() != since {
                    return Ok(true);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(false)
        }

        fn interrupt(&self) {
            self.generation.fetch_add(1, Ordering::SeqCst);
        }

        fn generation(&self) -> u64 {
            self.generation.load(Ordering::SeqCst)
        }
    }

    fn speech_with(tts: Arc<dyn Tts>, delay: Duration) -> (Speech, Arc<FakeSpeaker>) {
        let output = Arc::new(FakeSpeaker {
            delay,
            ..FakeSpeaker::default()
        });
        (
            Speech::new(tts, output.clone(), 600, default_voice()),
            output,
        )
    }

    fn speech(delay: Duration) -> (Speech, Arc<FakeSpeaker>) {
        speech_with(Arc::new(ToneTts), delay)
    }

    /// Speaks English with the default settings.
    fn say(speech: &Speech, text: &str) -> Result<()> {
        speech.speak(text, ENGLISH, Settings::default())
    }

    #[test]
    fn a_piece_is_shaped_to_half_of_full_scale() {
        let tone = Pcm {
            samples: vec![0.8; 4_800],
            rate: 24_000,
        };
        let shaped = shaped(tone, Duration::ZERO);
        let peak = shaped.samples.iter().fold(0f32, |m, s| m.max(s.abs()));
        // Pocket peaks near full scale; at 1.0 a piece plays at half of it.
        assert!((peak - 0.4).abs() < 1e-6, "{peak}");
    }

    fn settings(voice: &str) -> Settings {
        Settings {
            voice: find(voice).unwrap(),
            ..Settings::default()
        }
    }

    /// Waits until `done`, 10 s at most: soon, but a loaded machine may be
    /// slow to get there.
    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn speak_returns_before_playback() {
        let (s, output) = speech(Duration::from_millis(300));
        let started = Instant::now();
        say(&s, "hello").unwrap();
        assert!(started.elapsed() < Duration::from_millis(100));
        assert!(s.speaking(), "queued speech counts as speaking");
        wait_until("playback", || !output.played().is_empty());
        assert!(s.speaking(), "still playing");
        wait_until("the queue to drain", || !s.speaking());
    }

    #[test]
    fn consecutive_calls_play_in_order() {
        let (s, output) = speech(Duration::from_millis(20));
        for text in ["a", "bb", "ccc"] {
            say(&s, text).unwrap();
        }
        wait_until("the queue to drain", || !s.speaking());
        let played = [1, 2, 3].map(sentence);
        assert_eq!(output.played(), played);
    }

    #[test]
    fn enforces_length_after_trimming() {
        let (s, _) = speech(Duration::ZERO);
        for bad in ["   ".to_string(), "x".repeat(601)] {
            let err = say(&s, &bad).unwrap_err();
            assert!(err.downcast_ref::<InvalidText>().is_some(), "{err}");
        }
        assert!(!s.speaking(), "invalid text is never queued");
        assert!(say(&s, &format!(" {} ", "x".repeat(600))).is_ok());
    }

    /// An output with no device: nothing it is given would be heard.
    struct NoDevice;

    impl Output for NoDevice {
        fn play_since(&self, _since: u64, _samples: &[f32], _rate: u32) -> Result<bool> {
            bail!("no default output device")
        }

        fn interrupt(&self) {}

        fn generation(&self) -> u64 {
            0
        }

        fn check(&self) -> Result<()> {
            bail!("speech has nothing to speak through: no default output device")
        }
    }

    #[test]
    fn speech_with_nothing_to_play_it_is_refused_with_the_reason_and_never_queued() {
        let tts = Arc::new(RecordingTts::default());
        let s = Speech::new(tts.clone(), Arc::new(NoDevice), 600, default_voice());
        let err = say(&s, "hello").unwrap_err();
        assert_eq!(
            err.to_string(),
            "speech has nothing to speak through: no default output device"
        );
        assert!(err.downcast_ref::<InvalidText>().is_none(), "not the text");
        assert!(!s.speaking(), "never queued");
        assert!(tts.calls().is_empty(), "nor synthesised");
        let err = say(&s, "   ").unwrap_err();
        assert!(err.downcast_ref::<InvalidText>().is_some(), "text first");
    }

    #[test]
    fn interrupt_stops_playback_and_clears_the_queue() {
        let (s, output) = speech(Duration::from_millis(500));
        for text in ["a", "bb", "ccc"] {
            say(&s, text).unwrap();
        }
        wait_until("the first utterance", || !output.played().is_empty());
        output.interrupt();
        wait_until("the queue to clear", || !s.speaking());
        assert_eq!(output.played(), vec![sentence(1)]);

        say(&s, "dddd").unwrap();
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(
            output.played(),
            vec![sentence(1), sentence(4)],
            "speech after the interrupt plays"
        );
    }

    #[test]
    fn hush_stops_playback_and_clears_the_queue_but_mutes_nothing() {
        let (s, output) = speech(Duration::from_millis(500));
        for text in ["a", "bb", "ccc"] {
            say(&s, text).unwrap();
        }
        wait_until("the first utterance", || !output.played().is_empty());
        s.hush();
        wait_until("the queue to clear", || !s.speaking());
        assert_eq!(output.played(), vec![sentence(1)]);
        assert!(!s.muted());

        say(&s, "dddd").unwrap();
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(
            output.played(),
            vec![sentence(1), sentence(4)],
            "what is said next plays"
        );
    }

    #[test]
    fn mute_stops_playback_and_clears_the_queue() {
        let (s, output) = speech(Duration::from_millis(500));
        assert!(!s.muted());
        for text in ["a", "bb", "ccc"] {
            say(&s, text).unwrap();
        }
        wait_until("the first utterance", || !output.played().is_empty());
        s.mute(None);
        assert!(s.muted());
        wait_until("the queue to clear", || !s.speaking());
        let first = vec![sentence(1)];
        assert_eq!(output.played(), first, "the rest never played");
    }

    #[test]
    fn quiet_hours_mute_as_they_begin_and_unmute_lets_agents_speak() {
        let (s, output) = speech(Duration::from_millis(500));
        s.quiet_hours(None);
        assert!(!s.muted());
        for text in ["a", "bb", "ccc"] {
            say(&s, text).unwrap();
        }
        wait_until("the first utterance", || !output.played().is_empty());
        let hours = crate::mute::hours_around(SystemTime::now());
        s.quiet_hours(Some(hours));
        assert!(s.muted() && s.quiet());
        assert!(s.unmute_at().is_some(), "their end is a time of day");
        wait_until("the queue to clear", || !s.speaking());
        assert_eq!(output.played(), vec![sentence(1)], "cut off as a mute cuts");

        s.unmute();
        assert!(!s.muted() && !s.quiet());
        s.quiet_hours(Some(hours));
        assert!(!s.muted(), "unmuted until the next begin");

        s.mute(None);
        assert!(
            s.muted() && !s.quiet(),
            "the user's mute, which outlasts them"
        );
        s.unmute();
        s.quiet_hours(None);
        assert!(!s.muted());
    }

    #[test]
    fn unmute_restores_speaking() {
        let (s, output) = speech(Duration::ZERO);
        s.mute(None);
        s.unmute();
        assert!(!s.muted());
        say(&s, "ccc").unwrap();
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(output.played(), vec![sentence(3)]);
    }

    #[test]
    fn mute_and_unmute_are_idempotent() {
        let (s, _output) = speech(Duration::ZERO);
        s.mute(None);
        s.mute(None);
        assert!(s.muted());
        s.unmute();
        s.unmute();
        assert!(!s.muted());
    }

    #[test]
    fn a_hold_mutes_until_it_is_dropped_and_leaves_the_user_s_mute_alone() {
        let (s, output) = speech(Duration::from_millis(500));
        say(&s, "a").unwrap();
        wait_until("the first utterance", || !output.played().is_empty());
        let held = s.hold(Duration::from_secs(60));
        assert!(s.muted());
        wait_until("the queue to clear", || !s.speaking());
        drop(held);
        assert!(!s.muted());

        s.mute(Some(Duration::from_secs(3600)));
        drop(s.hold(Duration::from_secs(60)));
        assert!(s.muted(), "the user's own mute");
        assert!(s.unmute_in().unwrap() > Duration::from_secs(3500));
        s.unmute();
        let _held = s.hold(Duration::from_secs(60));
        assert!(s.muted(), "unmuting leaves a hold");
    }

    #[test]
    fn a_mute_until_a_time_stops_playback_and_says_when_it_ends() {
        let (s, output) = speech(Duration::from_millis(500));
        say(&s, "a").unwrap();
        wait_until("the first utterance", || !output.played().is_empty());
        let end = SystemTime::now() + Duration::from_secs(3600);
        s.mute_until(end);
        assert!(s.muted());
        assert_eq!(s.unmute_at(), Some(end));
        assert!(s.unmute_in().unwrap() > Duration::from_secs(3500));
        wait_until("the queue to clear", || !s.speaking());
        s.mute(Some(Duration::from_secs(60)));
        assert_eq!(s.unmute_at(), None, "a span names no time");
        s.unmute();
        assert!(!s.muted());
    }

    #[test]
    fn a_kept_mute_outlasts_the_speech_that_set_it_and_a_hold_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mute.json");
        let kept = || speech(Duration::ZERO).0.keeping_mute(file.clone());
        let end = SystemTime::now() + Duration::from_secs(3600);
        kept().mute_until(end);
        let s = kept();
        assert!(s.muted());
        assert_eq!(s.unmute_at(), Some(end));
        s.unmute();
        assert!(!kept().muted());

        let s = kept();
        let _held = s.hold(Duration::from_secs(60));
        assert!(!kept().muted(), "a hold lives in memory alone");
    }

    #[test]
    fn a_hold_ends_by_itself_after_its_span() {
        let (s, _output) = speech(Duration::ZERO);
        let _held = s.hold(Duration::from_millis(50));
        assert!(s.muted());
        std::thread::sleep(Duration::from_millis(80));
        assert!(!s.muted());
    }

    /// The key going down may be a shortcut: what plays is let finish,
    /// and the rest held, until the press is known to be a dictation.
    #[test]
    fn deferring_lets_what_is_playing_finish_and_holds_the_rest() {
        let (s, output) = speech(Duration::from_millis(200));
        for text in ["a", "bb", "ccc"] {
            say(&s, text).unwrap();
        }
        wait_until("the first utterance", || !output.played().is_empty());
        let deferred = s.defer(Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(output.played(), vec![sentence(1)], "the rest waits");
        assert!(s.speaking(), "waiting counts as speaking");
        drop(deferred);
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(output.played(), [1, 2, 3].map(sentence));
    }

    #[test]
    fn a_hush_while_deferred_stops_what_is_playing_and_drops_what_is_queued() {
        let (s, output) = speech(Duration::from_millis(500));
        for text in ["a", "bb", "ccc"] {
            say(&s, text).unwrap();
        }
        wait_until("the first utterance", || !output.played().is_empty());
        let _deferred = s.defer(Duration::from_secs(60));
        s.hush();
        wait_until("the queue to clear", || !s.speaking());
        assert_eq!(output.played(), vec![sentence(1)]);
    }

    #[test]
    fn what_is_said_while_deferred_plays_in_order_once_it_ends() {
        let (s, output) = speech(Duration::ZERO);
        let deferred = s.defer(Duration::from_secs(60));
        for text in ["a", "bb", "ccc"] {
            say(&s, text).unwrap();
        }
        assert!(!s.muted(), "it is queued, not refused");
        std::thread::sleep(Duration::from_millis(200));
        assert!(output.played().is_empty(), "played while deferred");
        assert!(s.speaking(), "waiting counts as speaking");
        drop(deferred);
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(output.played(), [1, 2, 3].map(sentence));
    }

    #[test]
    fn the_first_sentence_is_ready_to_play_as_a_deferral_ends() {
        let per_char = Duration::from_millis(2);
        let output = Arc::new(Clock::default());
        let tts = Slow::new(per_char);
        let s = Speech::new(tts.clone(), output.clone(), 600, default_voice());
        let deferred = s.defer(Duration::from_secs(60));
        say(&s, REPLY).unwrap();
        wait_until("the first sentence", || !tts.finished().is_empty());
        std::thread::sleep(Duration::from_millis(100));
        assert!(output.arrived().is_empty(), "played while deferred");
        let ended = Instant::now();
        drop(deferred);
        wait_until("the reply to start", || !output.arrived().is_empty());
        let first = output.arrived()[0].0 - ended;
        let synthesis = per_char * FIRST.chars().count() as u32;
        assert!(first < synthesis, "first audio {first:?} after the end");
        wait_until("the reply to play", || !s.speaking());
        assert_eq!(output.arrived().len(), 2, "all of it");
    }

    #[test]
    fn a_deferral_ends_by_itself_after_its_span() {
        let (s, output) = speech(Duration::ZERO);
        let started = Instant::now();
        let _deferred = s.defer(Duration::from_millis(200));
        say(&s, "a").unwrap();
        wait_until("the queue to drain", || !s.speaking());
        assert!(started.elapsed() >= Duration::from_millis(200));
        assert_eq!(output.played(), [sentence(1)]);
    }

    #[test]
    fn hush_drops_what_waits_for_a_deferral_which_still_holds() {
        let (s, output) = speech(Duration::ZERO);
        let deferred = s.defer(Duration::from_secs(60));
        for text in ["a", "bb"] {
            say(&s, text).unwrap();
        }
        s.hush();
        wait_until("the queue to clear", || !s.speaking());
        say(&s, "ccc").unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(output.played().is_empty(), "played while deferred");
        drop(deferred);
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(output.played(), [sentence(3)]);
    }

    #[test]
    fn a_deferral_lasts_until_every_one_taken_is_dropped() {
        let (s, output) = speech(Duration::ZERO);
        let first = s.defer(Duration::from_secs(60));
        let second = s.defer(Duration::from_secs(60));
        say(&s, "a").unwrap();
        drop(first);
        std::thread::sleep(Duration::from_millis(100));
        assert!(output.played().is_empty(), "played while deferred");
        drop(second);
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(output.played(), [sentence(1)]);
    }

    /// An interrupt that comes while the engine is still synthesising.
    struct InterruptedDuringSynthesis(Arc<FakeSpeaker>);
    impl Tts for InterruptedDuringSynthesis {
        fn synthesize(&self, text: &str, voice: &Voice) -> Result<Pcm> {
            self.0.interrupt();
            ToneTts.synthesize(text, voice)
        }
    }

    #[test]
    fn interrupt_during_synthesis_skips_playback() {
        let output = Arc::new(FakeSpeaker::default());
        let tts = Arc::new(InterruptedDuringSynthesis(output.clone()));
        let s = Speech::new(tts, output.clone(), 600, default_voice());
        say(&s, "hello").unwrap();
        wait_until("the queue to clear", || !s.speaking());
        assert!(
            output.played().is_empty(),
            "nothing played over the recording"
        );
    }

    /// Fails on "fail", panics on "boom", and speaks anything else.
    struct FlakyTts;
    impl Tts for FlakyTts {
        fn synthesize(&self, text: &str, voice: &Voice) -> Result<Pcm> {
            match text {
                "fail" => bail!("engine error"),
                "boom" => panic!("engine bug"),
                _ => ToneTts.synthesize(text, voice),
            }
        }
    }

    #[test]
    fn a_panicking_synthesis_still_clears_speaking() {
        let (s, output) = speech_with(Arc::new(FlakyTts), Duration::ZERO);
        say(&s, "boom").unwrap();
        wait_until("the queue to clear", || !s.speaking());
        say(&s, "ok").unwrap();
        wait_until("the queue to drain", || !s.speaking());
        let ok = vec![sentence(2)];
        assert_eq!(output.played(), ok, "the worker survived");
    }

    #[test]
    fn synthesis_errors_are_logged_not_returned() {
        let (s, output) = speech_with(Arc::new(FlakyTts), Duration::ZERO);
        for text in ["fail", "ok"] {
            say(&s, text).unwrap();
        }
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(output.played(), vec![sentence(2)]);
    }

    struct BrokenSpeaker;
    impl Output for BrokenSpeaker {
        fn play_since(&self, _since: u64, _samples: &[f32], _rate: u32) -> Result<bool> {
            bail!("output stream failed")
        }
        fn interrupt(&self) {}
        fn generation(&self) -> u64 {
            0
        }
    }

    #[test]
    fn playback_errors_are_logged_not_returned() {
        let s = Speech::new(
            Arc::new(ToneTts),
            Arc::new(BrokenSpeaker),
            600,
            default_voice(),
        );
        for text in ["one", "two"] {
            say(&s, text).unwrap();
        }
        wait_until("the queue to drain", || !s.speaking());
    }

    #[test]
    fn each_utterance_is_spoken_with_its_own_voice() {
        let tts = Arc::new(RecordingTts::default());
        let (s, output) = speech_with(tts.clone(), Duration::ZERO);
        let eve = settings("eve");
        let paul = settings("paul");
        for (text, settings) in [("one", eve), ("two", paul), ("three", eve)] {
            s.speak(text, ENGLISH, settings).unwrap();
        }
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(tts.calls(), ["eve", "paul", "eve"]);
        assert_eq!(output.played().len(), 3);
    }

    #[test]
    fn a_voice_that_cannot_be_readied_falls_back_to_the_user_voice() {
        let tts = Arc::new(RecordingTts::missing(&["mary"]));
        let (s, output) = speech_with(tts.clone(), Duration::ZERO);
        s.speak("one", ENGLISH, settings("mary")).unwrap();
        s.speak("two", ENGLISH, settings("eve")).unwrap();
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(
            tts.calls(),
            ["charles", "eve"],
            "the fallback for that utterance alone"
        );
        assert_eq!(output.played(), [sentence(3), sentence(3)]);
    }

    #[test]
    fn english_is_spoken_in_the_agents_voice_whatever_its_language() {
        let tts = Arc::new(RecordingTts::default());
        let (s, _) = speech_with(tts.clone(), Duration::ZERO);
        for id in ["estelle", "lola", "marius"] {
            s.speak("hello", ENGLISH, settings(id)).unwrap();
        }
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(tts.calls(), ["estelle", "lola", "marius"]);
        assert_eq!(tts.languages(), [ENGLISH; 3]);
    }

    #[test]
    fn every_language_is_spoken_in_the_agents_own_voice() {
        let tts = Arc::new(RecordingTts::default());
        let (s, output) = speech_with(tts.clone(), Duration::ZERO);
        for (text, language, voice) in [
            ("uno", Language::Spanish, "giovanni"),
            ("dos", Language::Spanish, "charles"),
            ("tres", Language::Portuguese, "lola"),
            ("quatre", Language::French, "estelle"),
            ("cinque", Language::Italian, "eve"),
        ] {
            s.speak(text, language, settings(voice)).unwrap();
        }
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(
            tts.calls(),
            ["giovanni", "charles", "lola", "estelle", "eve",],
            "no voice is swapped for another"
        );
        assert_eq!(
            tts.languages(),
            [
                Language::Spanish,
                Language::Spanish,
                Language::Portuguese,
                Language::French,
                Language::Italian,
            ]
        );
        assert_eq!(output.played().len(), 5);
    }

    #[test]
    fn a_missing_voice_falls_back_to_the_daemon_voice_in_any_language() {
        let tts = Arc::new(RecordingTts::missing(&["javert"]));
        let (s, _) = speech_with(tts.clone(), Duration::ZERO);
        s.speak("hallo", Language::German, settings("javert"))
            .unwrap();
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(tts.calls(), ["charles"]);
        assert_eq!(tts.languages(), [Language::German]);
    }

    /// Takes `per_char` per character to synthesise, as Pocket takes longer
    /// over longer text, speaks like `ToneTts`, and notes when each
    /// synthesis finished.
    struct Slow {
        per_char: Duration,
        finished: Mutex<Vec<Instant>>,
    }

    impl Slow {
        fn new(per_char: Duration) -> Arc<Self> {
            Arc::new(Self {
                per_char,
                finished: Mutex::default(),
            })
        }

        fn finished(&self) -> Vec<Instant> {
            self.finished.lock().unwrap().clone()
        }
    }

    impl Tts for Slow {
        fn synthesize(&self, text: &str, voice: &Voice) -> Result<Pcm> {
            std::thread::sleep(self.per_char * text.chars().count() as u32);
            self.finished.lock().unwrap().push(Instant::now());
            ToneTts.synthesize(text, voice)
        }
    }

    /// Plays like a speaker `PACE` times faster than real time, noting
    /// when each run of samples arrives and how many it holds. Streaming,
    /// it queues each run after the last, as the real player does, and
    /// notes each wait in silence for one to arrive; otherwise it plays
    /// each whole before taking the next.
    #[derive(Default)]
    struct Clock {
        streams: bool,
        generation: AtomicU64,
        arrived: Mutex<Vec<(Instant, usize)>>,
        /// When what has been queued will have played.
        until: Mutex<Option<Instant>>,
        gaps: Mutex<Vec<Duration>>,
    }

    const PACE: f64 = 4.0;

    impl Clock {
        fn streaming() -> Self {
            Self {
                streams: true,
                ..Self::default()
            }
        }

        fn arrived(&self) -> Vec<(Instant, usize)> {
            self.arrived.lock().unwrap().clone()
        }

        fn gaps(&self) -> Vec<Duration> {
            self.gaps.lock().unwrap().clone()
        }

        fn lasts(samples: &[f32], rate: u32) -> Duration {
            Duration::from_secs_f64(samples.len() as f64 / f64::from(rate) / PACE)
        }

        /// Waits until `deadline`, or an interrupt after `since`.
        fn wait(&self, since: u64, deadline: Instant) -> bool {
            while Instant::now() < deadline {
                if self.generation() != since {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            self.generation() != since
        }
    }

    impl Output for Clock {
        fn play_since(&self, since: u64, samples: &[f32], rate: u32) -> Result<bool> {
            if self.generation() != since {
                return Ok(true);
            }
            let now = Instant::now();
            self.arrived.lock().unwrap().push((now, samples.len()));
            Ok(self.wait(since, now + Self::lasts(samples, rate)))
        }

        fn queue_since(&self, since: u64, samples: &[f32], rate: u32, _gain: f32) -> Result<bool> {
            if !self.streams {
                return self.play_since(since, samples, rate);
            }
            if self.generation() != since {
                return Ok(true);
            }
            let now = Instant::now();
            self.arrived.lock().unwrap().push((now, samples.len()));
            let mut until = self.until.lock().unwrap();
            let start = match *until {
                Some(until) if until < now => {
                    self.gaps.lock().unwrap().push(now - until);
                    now
                }
                Some(until) => until,
                None => now,
            };
            *until = Some(start + Self::lasts(samples, rate));
            Ok(false)
        }

        fn drain_since(&self, since: u64) -> Result<bool> {
            let until = *self.until.lock().unwrap();
            Ok(self.wait(since, until.unwrap_or_else(Instant::now)))
        }

        fn interrupt(&self) {
            self.generation.fetch_add(1, Ordering::SeqCst);
        }

        fn generation(&self) -> u64 {
            self.generation.load(Ordering::SeqCst)
        }
    }

    const FIRST: &str = "Right, all three tests pass now.";
    const SECOND: &str = "I have also tidied up the fixtures they share, so the next \
                          change should be quicker.";
    const REPLY: &str = "Right, all three tests pass now. I have also tidied up the \
                         fixtures they share, so the next change should be quicker.";

    #[test]
    fn the_first_sentence_plays_while_the_rest_is_synthesised() {
        let per_char = Duration::from_millis(2);
        let output = Arc::new(Clock::default());
        let tts = Slow::new(per_char);
        let s = Speech::new(tts.clone(), output.clone(), 600, default_voice());
        let started = Instant::now();
        say(&s, REPLY).unwrap();
        wait_until("the reply to play", || !s.speaking());
        let first = output.arrived()[0].0;
        let whole = per_char * REPLY.chars().count() as u32;
        let sentence = per_char * FIRST.chars().count() as u32;
        eprintln!(
            "first audio after {:?}: the first sentence takes {sentence:?} to \
             synthesise, the whole reply {whole:?}",
            first - started
        );
        let finished = tts.finished();
        assert_eq!(finished.len(), 2, "synthesised whole");
        assert!(first >= finished[0] && first < finished[1]);
    }

    fn stream(tts: Arc<dyn Tts>) -> (Speech, Arc<Clock>) {
        let output = Arc::new(Clock::streaming());
        let s = Speech::new(tts, output.clone(), 600, default_voice());
        (s, output)
    }

    #[test]
    fn each_sentence_is_queued_before_the_one_before_it_has_played() {
        let (s, output) = stream(Slow::new(Duration::from_millis(1)));
        say(&s, REPLY).unwrap();
        wait_until("the reply to play", || !s.speaking());
        let lengths: Vec<usize> = output.arrived().iter().map(|&(_, n)| n).collect();
        let sentences = [FIRST, SECOND].map(|t| sentence(t.chars().count()));
        assert_eq!(lengths, sentences);
        assert!(
            output.gaps().is_empty(),
            "silence between: {:?}",
            output.gaps()
        );
    }

    #[test]
    fn a_sentence_that_is_not_ready_in_time_is_waited_for() {
        let (s, output) = stream(Slow::new(Duration::from_millis(60)));
        say(&s, "One. Two.").unwrap();
        wait_until("the reply to play", || !s.speaking());
        let lengths: Vec<usize> = output.arrived().iter().map(|&(_, n)| n).collect();
        assert_eq!(lengths, [sentence(4); 2], "all of it, in order");
        assert_eq!(output.gaps().len(), 1, "one wait, in silence");
    }

    #[test]
    fn a_reply_is_spoken_a_sentence_at_a_time_in_its_voice_and_language() {
        let tts = Arc::new(RecordingTts::default());
        let (s, output) = speech_with(tts.clone(), Duration::ZERO);
        let lola = settings("lola");
        let said = s.speak("¿Listo? Sí. Hecho.", Language::Spanish, lola);
        said.unwrap();
        wait_until("the reply to play", || !s.speaking());
        assert_eq!(tts.texts(), ["¿Listo?", "Sí.", "Hecho."]);
        assert_eq!(tts.calls(), ["lola"; 3]);
        assert_eq!(tts.languages(), [Language::Spanish; 3]);
        let played = [7, 3, 6].map(sentence);
        assert_eq!(output.played(), played, "each followed by a pause");
    }

    #[test]
    fn a_clause_of_a_long_sentence_is_followed_by_a_shorter_pause() {
        let tts = Arc::new(RecordingTts::default());
        let (s, output) = speech_with(tts.clone(), Duration::ZERO);
        let clause = "the quick brown fox jumps over the lazy dog again";
        say(&s, &format!("{clause}, {clause}, {clause}, {clause}.")).unwrap();
        wait_until("the reply to play", || !s.speaking());
        let half = format!("{clause}, {clause}").chars().count() + 1;
        assert_eq!(tts.texts().len(), 2);
        let clause_pause = silence(CLAUSE_PAUSE, 24_000);
        assert_eq!(
            output.played(),
            [half * PER_CHAR + clause_pause, sentence(half)]
        );
    }

    /// Speaks like `ToneTts` inside 250 ms of silence before and 650 ms
    /// after, as an engine may.
    struct Padded;
    impl Tts for Padded {
        fn synthesize(&self, text: &str, voice: &Voice) -> Result<Pcm> {
            let tone = ToneTts.synthesize(text, voice)?;
            let mut samples = vec![0.0; 6_000];
            samples.extend(tone.samples);
            samples.extend([0.0; 15_600]);
            Ok(Pcm { samples, ..tone })
        }
    }

    /// Keeps each run of samples it is given, and when, and plays none of
    /// it.
    #[derive(Default)]
    struct Kept {
        generation: AtomicU64,
        runs: Mutex<Vec<Vec<f32>>>,
        gains: Mutex<Vec<f32>>,
        given: Mutex<Vec<Instant>>,
    }

    impl Output for Kept {
        fn play_since(&self, since: u64, samples: &[f32], rate: u32) -> Result<bool> {
            self.queue_since(since, samples, rate, 1.0)
        }
        fn queue_since(&self, _: u64, samples: &[f32], _: u32, gain: f32) -> Result<bool> {
            self.gains.lock().unwrap().push(gain);
            self.runs.lock().unwrap().push(samples.to_vec());
            self.given.lock().unwrap().push(Instant::now());
            Ok(false)
        }
        fn interrupt(&self) {
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
        fn generation(&self) -> u64 {
            self.generation.load(Ordering::SeqCst)
        }
    }

    #[test]
    fn silence_around_a_sentence_is_trimmed_so_it_starts_at_once() {
        let output = Arc::new(Kept::default());
        let tts = Arc::new(Padded);
        let s = Speech::new(tts, output.clone(), 600, default_voice());
        say(&s, "Hello.").unwrap();
        wait_until("the reply to play", || !s.speaking());
        let runs = output.runs.lock().unwrap().clone();
        let run = &runs[0];
        let margin = silence(MARGIN, 24_000);
        let window = silence(WINDOW, 24_000);
        let sound = run.iter().position(|s| s.abs() > 0.01).unwrap();
        assert!(sound < margin + window, "sound starts {sound} samples in");
        let tone = 6 * PER_CHAR;
        let pause = silence(SENTENCE_PAUSE, 24_000);
        assert!(
            run.len() <= margin + tone + margin + pause && run.len() >= tone + pause,
            "{} samples",
            run.len()
        );
    }

    /// Speaks like `Padded`, a click of 4 ms at either end of its silence,
    /// as Pocket's first frame opens with one.
    struct Clicked;
    impl Tts for Clicked {
        fn synthesize(&self, text: &str, voice: &Voice) -> Result<Pcm> {
            let mut pcm = Padded.synthesize(text, voice)?;
            let n = pcm.samples.len();
            pcm.samples[..96].fill(0.01);
            pcm.samples[n - 96..].fill(0.01);
            Ok(pcm)
        }
    }

    #[test]
    fn a_click_is_trimmed_with_the_silence_beside_it() {
        let output = Arc::new(Kept::default());
        let s = Speech::new(Arc::new(Clicked), output.clone(), 600, default_voice());
        say(&s, "Hello.").unwrap();
        wait_until("the reply to play", || !s.speaking());
        let run = output.runs.lock().unwrap()[0].clone();
        let margin = silence(MARGIN, 24_000);
        let window = silence(WINDOW, 24_000);
        let sound = run.iter().position(|s| s.abs() > 0.01).unwrap();
        assert!(sound < margin + window, "sound starts {sound} samples in");
        let tone = 6 * PER_CHAR;
        let pause = silence(SENTENCE_PAUSE, 24_000);
        assert!(
            run.len() <= margin + tone + margin + window + pause,
            "{} samples",
            run.len()
        );
    }

    /// Speaks every character as 20 ms at 0.5, loud from its first sample
    /// to its last.
    struct Loud;
    impl Tts for Loud {
        fn synthesize(&self, text: &str, _voice: &Voice) -> Result<Pcm> {
            let samples = vec![0.5; text.chars().count() * PER_CHAR];
            Ok(Pcm {
                samples,
                rate: 24_000,
            })
        }
    }

    #[test]
    fn a_piece_fades_in_and_out_so_its_edges_do_not_click() {
        let output = Arc::new(Kept::default());
        let s = Speech::new(Arc::new(Loud), output.clone(), 600, default_voice());
        say(&s, "Hello.").unwrap();
        wait_until("the reply to play", || !s.speaking());
        let run = output.runs.lock().unwrap()[0].clone();
        let fade = silence(FADE, 24_000);
        let sound = &run[..6 * PER_CHAR];
        // `Loud`'s 0.5, the volume left to the output.
        let full = 0.5 * LEVEL as f32;
        assert_eq!(sound[0], 0.0, "it starts from silence");
        for i in 1..fade {
            let (rising, falling) = (sound[i], sound[sound.len() - 1 - i]);
            assert!(rising > sound[i - 1] && rising < full, "{i}: {rising}");
            assert!(
                falling > sound[sound.len() - i] && falling < full,
                "{i}: {falling}"
            );
        }
        assert_eq!(sound[sound.len() - 1], 0.0, "it ends in silence");
        assert!(sound[fade..sound.len() - fade].iter().all(|&s| s == full));
    }

    /// The volume goes to the output beside the samples, not in them, so
    /// what plays can be metered as it was spoken.
    #[test]
    fn a_piece_is_handed_over_whole_with_its_volume_beside_it() {
        let output = Arc::new(Kept::default());
        let s = Speech::new(Arc::new(Loud), output.clone(), 600, default_voice());
        for volume in [0.1, 0.8, 1.0] {
            let settings = Settings {
                volume,
                ..Settings::default()
            };
            s.speak("Hello.", ENGLISH, settings).unwrap();
        }
        let runs = runs(&s, &output);
        assert_eq!(*output.gains.lock().unwrap(), [0.1, 0.8, 1.0]);
        assert!(runs[0] == runs[1] && runs[1] == runs[2]);
    }

    /// Queues `text` as the reply of the agent `pid`, every one of them
    /// named "claude", as two sessions of Claude Code are.
    fn say_as(speech: &Speech, pid: Pid, text: &str) {
        say_labelled(speech, pid, None, text);
    }

    /// As `say_as`, for the agent of `pid` that gives itself `label`.
    fn say_labelled(speech: &Speech, pid: Pid, label: Option<&str>, text: &str) {
        let claude = Speaker {
            pid,
            name: "claude".into(),
            project: None,
            folder: None,
            label: label.map(str::to_string),
        };
        speech
            .speak_for("claude", Some(claude), text, ENGLISH, Settings::default())
            .unwrap();
    }

    /// The silence before a run's first sound.
    fn lead(run: &[f32]) -> Duration {
        let n = run.iter().position(|&s| s != 0.0).unwrap_or(run.len());
        Duration::from_secs_f64(n as f64 / 24_000.0)
    }

    /// The runs `output` was given once the speech has drained.
    fn runs(speech: &Speech, output: &Kept) -> Vec<Vec<f32>> {
        wait_until("the queue to drain", || !speech.speaking());
        output.runs.lock().unwrap().clone()
    }

    /// What a reply of `speech` alone plays, with `Kept`.
    fn alone(text: &str) -> Vec<Vec<f32>> {
        let output = Arc::new(Kept::default());
        let s = Speech::new(Arc::new(ToneTts), output.clone(), 600, default_voice());
        say_as(&s, 1, text);
        runs(&s, &output)
    }

    #[test]
    fn another_agent_starts_after_a_pause_longer_than_a_sentence_s() {
        let output = Arc::new(Kept::default());
        let s = Speech::new(Arc::new(ToneTts), output.clone(), 600, default_voice());
        // Both queued before either plays, as when two agents speak at once.
        let deferred = s.defer(Duration::from_secs(60));
        say_as(&s, 1, "One.");
        say_as(&s, 2, "Two.");
        drop(deferred);
        let runs = runs(&s, &output);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0], alone("One.")[0], "nothing added after the first");
        let added = SPEAKER_PAUSE - SENTENCE_PAUSE;
        let lead = lead(&runs[1]);
        // The tone's own first sample is 0 too, so the lead may count one
        // more than the pause added, when it was added whole.
        let sample = Duration::from_secs_f64(1.0 / 24_000.0);
        // What passed in silence between the two counts toward the pause,
        // and a loaded machine may take a while to get to the second.
        let given = output.given.lock().unwrap().clone();
        let passed = given[1] - given[0];
        assert!(
            lead <= added + sample && lead + passed + sample > added,
            "{lead:?} before the second agent, {passed:?} after the first"
        );
        let second = &alone("Two.")[0];
        assert_eq!(&runs[1][runs[1].len() - second.len()..], &second[..]);
    }

    /// Two agents on another machine, both reaching say through one
    /// `ssh`, are two speakers when they label themselves apart.
    #[test]
    fn agents_of_one_process_are_told_apart_by_their_labels() {
        let output = Arc::new(Kept::default());
        let s = Speech::new(Arc::new(ToneTts), output.clone(), 600, default_voice());
        let deferred = s.defer(Duration::from_secs(60));
        say_labelled(&s, 70, Some("rig/t3"), "One.");
        say_labelled(&s, 70, Some("rig/t3"), "Two.");
        say_labelled(&s, 70, Some("rig/t4"), "Three.");
        drop(deferred);
        let runs = runs(&s, &output);
        assert_eq!(runs[1], alone("Two.")[0], "the same agent");
        assert!(lead(&runs[2]) > Duration::from_millis(300), "a new speaker");
    }

    #[test]
    fn the_same_agent_follows_itself_after_the_pause_between_sentences() {
        let output = Arc::new(Kept::default());
        let s = Speech::new(Arc::new(ToneTts), output.clone(), 600, default_voice());
        let deferred = s.defer(Duration::from_secs(60));
        say_as(&s, 1, "One.");
        say_as(&s, 1, "Two.");
        drop(deferred);
        let runs = runs(&s, &output);
        assert_eq!(runs[1], alone("Two.")[0]);
    }

    #[test]
    fn another_agent_after_a_silence_starts_at_once() {
        let output = Arc::new(Kept::default());
        let s = Speech::new(Arc::new(ToneTts), output.clone(), 600, default_voice());
        say_as(&s, 1, "One.");
        wait_until("the first to play", || !s.speaking());
        std::thread::sleep(SPEAKER_PAUSE - SENTENCE_PAUSE);
        say_as(&s, 2, "Two.");
        let runs = runs(&s, &output);
        assert_eq!(runs[1], alone("Two.")[0]);
    }

    #[test]
    fn another_agent_after_a_hush_starts_at_once() {
        let output = Arc::new(Kept::default());
        let s = Speech::new(Arc::new(ToneTts), output.clone(), 600, default_voice());
        say_as(&s, 1, "One.");
        wait_until("the first to play", || !s.speaking());
        s.hush();
        say_as(&s, 2, "Two.");
        let runs = runs(&s, &output);
        assert_eq!(runs[1], alone("Two.")[0]);
    }

    #[test]
    fn another_agent_after_a_dictation_starts_at_once() {
        let output = Arc::new(Kept::default());
        let s = Speech::new(Arc::new(ToneTts), output.clone(), 600, default_voice());
        say_as(&s, 1, "One.");
        wait_until("the first to play", || !s.speaking());
        // As a dictation does: deferred as the key goes down, hushed once
        // the press is a dictation.
        let dictation = s.defer(Duration::from_secs(60));
        s.hush();
        say_as(&s, 2, "Two.");
        say_as(&s, 1, "Three.");
        drop(dictation);
        let runs = runs(&s, &output);
        assert_eq!(runs[1], alone("Two.")[0], "first after the dictation");
        assert!(lead(&runs[2]) > Duration::from_millis(300), "a new speaker");
    }

    #[test]
    fn an_interrupt_drops_the_sentences_not_yet_played() {
        let tts = Arc::new(RecordingTts::default());
        let (s, output) = speech_with(tts.clone(), Duration::from_millis(300));
        say(&s, "One. Two. Three. Four.").unwrap();
        wait_until("the first sentence", || !output.played().is_empty());
        s.mute(None);
        wait_until("the queue to clear", || !s.speaking());
        assert_eq!(output.played(), [sentence(4)]);
        assert!(
            tts.texts().len() <= 2,
            "synthesis stopped: {:?}",
            tts.texts()
        );
    }

    #[test]
    fn an_interrupt_stops_a_streamed_reply_at_once() {
        let (s, output) = stream(Arc::new(ToneTts));
        say(&s, REPLY).unwrap();
        wait_until("the reply to start", || !output.arrived().is_empty());
        let interrupted = Instant::now();
        output.interrupt();
        wait_until("the queue to clear", || !s.speaking());
        assert!(interrupted.elapsed() < Duration::from_millis(100));
    }

    /// Whose reply is heard, each change of it in turn, until nothing is
    /// queued or playing.
    fn speakers(speech: &Speech) -> Vec<Option<Pid>> {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut heard = Vec::new();
        loop {
            let now = speech.speaker().map(|speaker| speaker.pid);
            if now.is_none() && !speech.speaking() {
                return heard;
            }
            assert!(Instant::now() < deadline, "timed out waiting for speech");
            if heard.last() != Some(&now) {
                heard.push(now);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn the_agent_whose_reply_plays_speaks_through_all_its_sentences() {
        let (s, _output) = speech(Duration::from_millis(30));
        let deferred = s.defer(Duration::from_secs(60));
        say_as(&s, 1, "One. Two. Three.");
        say_as(&s, 2, "Four.");
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(s.speaker(), None, "held for a dictation, nothing is heard");
        drop(deferred);
        assert_eq!(speakers(&s), [Some(1), Some(2)], "the one queued waits");
        assert_eq!(s.speaker(), None);
    }

    #[test]
    fn the_speaker_is_named_with_its_project_as_health_lists_it() {
        let (s, _output) = speech(Duration::from_millis(200));
        let claude = Speaker {
            pid: 7,
            name: "claude".into(),
            project: Some("~/code/woofer".into()),
            folder: Some("/Users/me/code/woofer".into()),
            label: Some("t3".into()),
        };
        s.speak_for(
            "claude",
            Some(claude.clone()),
            "Hello.",
            ENGLISH,
            Settings::default(),
        )
        .unwrap();
        assert_eq!(s.speaker(), Some(claude));
    }

    /// Each place taken or given up in line, and the gate closing and
    /// opening, is told, for `woofer now`.
    #[test]
    fn a_change_to_the_line_or_the_gate_is_told() {
        let told = Arc::new(AtomicU64::new(0));
        let count = told.clone();
        let (s, _output) = speech(Duration::from_millis(30));
        let s = s.telling(common::Changed::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        let told = || told.load(Ordering::SeqCst);
        let deferred = s.defer(Duration::from_secs(60));
        assert_eq!(told(), 1, "closed");
        say_as(&s, 1, "One.");
        assert_eq!(told(), 2, "in line");
        drop(deferred);
        assert_eq!(told(), 3, "open");
        wait_until("its place to be given up", || told() == 4);
        assert!(!s.speaking());
    }

    /// Muting, unmuting, and a mute ending by itself, as the clock that
    /// sets the quiet hours finds it, are each told, for `woofer now`.
    #[test]
    fn a_change_to_whether_speech_is_muted_is_told() {
        let told = Arc::new(AtomicU64::new(0));
        let count = told.clone();
        let (s, _output) = speech(Duration::ZERO);
        let s = s.telling(common::Changed::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        let told = || told.load(Ordering::SeqCst);
        s.quiet_hours(None);
        assert_eq!(told(), 0, "still not muted");
        s.mute(None);
        assert_eq!(told(), 1, "muted");
        s.mute(None);
        assert_eq!(told(), 1, "still muted");
        s.unmute();
        assert_eq!(told(), 2, "unmuted");
        s.mute(Some(Duration::from_millis(30)));
        assert_eq!(told(), 3);
        std::thread::sleep(Duration::from_millis(60));
        s.quiet_hours(None);
        assert_eq!(told(), 4, "ended by itself");
    }

    #[test]
    fn a_preview_is_no_agent_s() {
        let (s, output) = speech(Duration::from_millis(200));
        say(&s, "hello").unwrap();
        wait_until("playback", || !output.played().is_empty());
        assert!(s.speaking());
        assert_eq!(s.speaker(), None);
    }

    #[test]
    fn cutting_in_keeps_the_language() {
        let tts = Arc::new(RecordingTts::default());
        let (s, output) = speech_with(tts.clone(), Duration::ZERO);
        s.cut_in("hola", Language::Spanish, Settings::default())
            .unwrap();
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(output.generation(), 1, "it interrupted");
        assert_eq!(tts.calls(), ["charles"]);
        assert_eq!(tts.languages(), [Language::Spanish]);
    }

    /// Records every call it is given, for tests to inspect: what
    /// `speak_for` queues, and what the play thread later reports.
    #[derive(Default)]
    struct FakeRecorder {
        queued: Mutex<Vec<(ReplyKey, store::Reply)>>,
        played: Mutex<Vec<(ReplyKey, u64)>>,
    }

    impl FakeRecorder {
        fn queued(&self) -> Vec<(ReplyKey, store::Reply)> {
            self.queued.lock().unwrap().clone()
        }

        fn played(&self) -> Vec<(ReplyKey, u64)> {
            self.played.lock().unwrap().clone()
        }
    }

    impl Recorder for FakeRecorder {
        fn queue_reply(&self, key: ReplyKey, reply: store::Reply) {
            self.queued.lock().unwrap().push((key, reply));
        }

        fn reply_played(&self, key: ReplyKey, played_ms: u64) {
            self.played.lock().unwrap().push((key, played_ms));
        }
    }

    fn speech_recording(
        tts: Arc<dyn Tts>,
        delay: Duration,
    ) -> (Speech, Arc<FakeSpeaker>, Arc<FakeRecorder>) {
        let output = Arc::new(FakeSpeaker {
            delay,
            ..FakeSpeaker::default()
        });
        let recorder = Arc::new(FakeRecorder::default());
        let speech = Speech::recording(tts, output.clone(), 600, default_voice(), recorder.clone());
        (speech, output, recorder)
    }

    #[test]
    fn speak_for_queues_a_reply_with_its_agent_voice_language_and_characters() {
        let (s, _output, recorder) = speech_recording(Arc::new(ToneTts), Duration::ZERO);
        let settings = settings("charles");
        s.speak_for("claude", None, "hi there", Language::English, settings)
            .unwrap();
        wait_until("the queue to drain", || !s.speaking());
        let queued = recorder.queued();
        assert_eq!(queued.len(), 1);
        let (_, reply) = &queued[0];
        assert_eq!(reply.agent, "claude");
        assert_eq!(reply.voice, "charles");
        assert_eq!(reply.language, "en");
        assert_eq!(reply.characters, "hi there".chars().count() as u32);
    }

    /// A project's way of saying a term is what is synthesised; what is
    /// logged and counted is the reply as the agent wrote it.
    #[test]
    fn a_reply_is_spoken_as_its_project_says_its_terms() {
        let tts = Arc::new(crate::engine::RecordingTts::default());
        let (s, _output, recorder) = speech_recording(tts.clone(), Duration::ZERO);
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("speak.jsonl");
        let s = s.logging(Transcript::open(&log).unwrap());
        let said = [("Gülsu".to_string(), "goolsu".to_string())];
        let text = "Ask Gülsu. gülsu knows.";
        s.speak_for_with("claude", None, text, ENGLISH, Settings::default(), &said)
            .unwrap();
        s.speak_for("claude", None, "Ask Gülsu.", ENGLISH, Settings::default())
            .unwrap();
        wait_until("the queue to drain", || !s.speaking());
        assert_eq!(tts.texts(), ["Ask goolsu. goolsu knows.", "Ask Gülsu."]);
        let queued = recorder.queued();
        assert_eq!(queued[0].1.characters, text.chars().count() as u32);
        let logged = std::fs::read_to_string(&log).unwrap();
        assert!(logged.contains(text), "{logged}");
        assert!(!logged.contains("goolsu"), "{logged}");
    }

    #[test]
    fn a_reply_that_plays_reports_more_than_zero_played_ms() {
        let (s, _output, recorder) = speech_recording(Arc::new(ToneTts), Duration::ZERO);
        s.speak_for("claude", None, "hello there", ENGLISH, Settings::default())
            .unwrap();
        wait_until("the queue to drain", || !s.speaking());
        let played = recorder.played();
        assert_eq!(played.len(), 1);
        assert_eq!(played[0].0, recorder.queued()[0].0, "the same reply");
    }

    #[test]
    fn speak_and_cut_in_never_record_a_reply() {
        let (s, _output, recorder) = speech_recording(Arc::new(ToneTts), Duration::ZERO);
        say(&s, "a preview").unwrap();
        s.cut_in("another", ENGLISH, Settings::default()).unwrap();
        wait_until("the queue to drain", || !s.speaking());
        assert!(recorder.queued().is_empty(), "never queued as a reply");
        assert!(recorder.played().is_empty());
    }

    /// A preview is no reply, but it starts the same stopwatch: left
    /// running, it would count all the time since as the next reply's.
    #[test]
    fn a_preview_adds_nothing_to_the_next_replys_played_ms() {
        let (s, _output, recorder) = speech_recording(Arc::new(ToneTts), Duration::ZERO);
        say(&s, "a preview").unwrap();
        wait_until("the preview to play", || !s.speaking());
        let wait = Duration::from_millis(300);
        std::thread::sleep(wait);
        s.speak_for("claude", None, "hello there", ENGLISH, Settings::default())
            .unwrap();
        wait_until("the reply to play", || !s.speaking());
        let played = recorder.played();
        assert_eq!(played.len(), 1);
        assert!(played[0].1 < wait.as_millis() as u64, "{} ms", played[0].1);
    }

    #[test]
    fn a_reply_that_waited_for_a_deferral_counts_only_the_time_it_played() {
        let (s, _output, recorder) = speech_recording(Arc::new(ToneTts), Duration::ZERO);
        let deferred = s.defer(Duration::from_secs(60));
        s.speak_for("claude", None, "hello there", ENGLISH, Settings::default())
            .unwrap();
        let wait = Duration::from_millis(300);
        std::thread::sleep(wait);
        drop(deferred);
        wait_until("the reply to play", || !s.speaking());
        let played = recorder.played();
        assert_eq!(played.len(), 1);
        assert!(played[0].1 < wait.as_millis() as u64, "{} ms", played[0].1);
    }

    #[test]
    fn a_reply_dropped_before_any_sound_reports_zero_played_ms() {
        let (s, output, recorder) = speech_recording(Arc::new(ToneTts), Duration::from_millis(300));
        s.speak_for("claude", None, "first", ENGLISH, Settings::default())
            .unwrap();
        wait_until("the first utterance", || !output.played().is_empty());
        s.speak_for("claude", None, "second", ENGLISH, Settings::default())
            .unwrap();
        output.interrupt();
        wait_until("the queue to clear", || !s.speaking());
        s.speak_for("claude", None, "third", ENGLISH, Settings::default())
            .unwrap();
        wait_until("the queue to drain", || !s.speaking());

        let queued = recorder.queued();
        let second_key = queued
            .iter()
            .find(|(_, r)| r.characters == "second".chars().count() as u32)
            .unwrap()
            .0;
        let played = recorder.played();
        let second_played = played.iter().find(|(k, _)| *k == second_key).unwrap();
        assert_eq!(second_played.1, 0, "queued but never reached the speaker");
    }

    #[test]
    fn a_reply_cut_off_partway_reports_less_than_the_whole() {
        let (s, output, recorder) = speech_recording(Arc::new(ToneTts), Duration::from_millis(300));
        s.speak_for(
            "claude",
            None,
            "One. Two. Three. Four.",
            ENGLISH,
            Settings::default(),
        )
        .unwrap();
        wait_until("the first sentence", || !output.played().is_empty());
        output.interrupt();
        wait_until("the queue to clear", || !s.speaking());

        let played = recorder.played();
        assert_eq!(played.len(), 1);
        assert!(played[0].1 > 0, "some of it played");
    }
}
