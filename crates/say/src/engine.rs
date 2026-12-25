//! Engine boundaries. Real engines live in `tts` and `audio`; the fixtures
//! let the whole pipeline run in tests without models or hardware.

use crate::language::Language;
use crate::voices::Voice;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

#[derive(Debug, Clone, PartialEq)]
pub struct Pcm {
    pub samples: Vec<f32>,
    pub rate: u32,
}

impl Pcm {
    pub fn duration_secs(&self) -> f32 {
        self.samples.len() as f32 / self.rate as f32
    }

    pub fn rms(&self) -> f32 {
        rms(&self.samples)
    }
}

pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

pub trait Tts: Send + Sync {
    /// Readies `voice` for `synthesize`, fetching it if it is missing.
    /// Blocks, possibly on the network.
    fn prepare(&self, voice: &Voice) -> anyhow::Result<()> {
        let _ = voice;
        Ok(())
    }

    /// Speaks `text` in `voice`.
    fn synthesize(&self, text: &str, voice: &Voice) -> anyhow::Result<Pcm>;

    /// As `synthesize`, for `text` written in `language`. Engines that
    /// speak only English ignore it.
    fn synthesize_in(&self, text: &str, language: Language, voice: &Voice) -> anyhow::Result<Pcm> {
        let _ = language;
        self.synthesize(text, voice)
    }

    /// Lets go of what has not been spoken with in a while, to be loaded
    /// again when it is. Engines that hold nothing so do nothing.
    fn evict_idle(&self) {}
}

/// An engine not there yet: Pocket, while the daemon already serving
/// agents loads it. Every call waits for `set`, so speech queued before
/// the models are loaded plays once they are, or fails once `abandon`
/// gives up on them.
#[derive(Default)]
pub struct Pending {
    slot: Mutex<Slot>,
    arrived: Condvar,
}

#[derive(Default)]
enum Slot {
    #[default]
    Waiting,
    Set(Arc<dyn Tts>),
    Abandoned,
}

impl Pending {
    /// Hands over the engine. Only the first call counts, and none after
    /// `abandon`.
    pub fn set(&self, tts: Arc<dyn Tts>) {
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Slot::Waiting = *slot {
            *slot = Slot::Set(tts);
        }
        self.arrived.notify_all();
    }

    /// Gives up on an engine not set yet, as say turning off while its
    /// models load does: what waits for it fails, and so does every call
    /// after, so the speech worker drops what is queued and ends. An
    /// engine already set is kept.
    pub fn abandon(&self) {
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Slot::Waiting = *slot {
            *slot = Slot::Abandoned;
        }
        self.arrived.notify_all();
    }

    /// The engine, once set.
    fn engine(&self) -> anyhow::Result<Arc<dyn Tts>> {
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match &*slot {
                Slot::Set(tts) => return Ok(tts.clone()),
                Slot::Abandoned => anyhow::bail!("speech turned off before its models loaded"),
                Slot::Waiting => slot = self.arrived.wait(slot).unwrap_or_else(|e| e.into_inner()),
            }
        }
    }
}

impl Tts for Pending {
    fn prepare(&self, voice: &Voice) -> anyhow::Result<()> {
        self.engine()?.prepare(voice)
    }

    fn synthesize(&self, text: &str, voice: &Voice) -> anyhow::Result<Pcm> {
        self.engine()?.synthesize(text, voice)
    }

    fn synthesize_in(&self, text: &str, language: Language, voice: &Voice) -> anyhow::Result<Pcm> {
        self.engine()?.synthesize_in(text, language, voice)
    }

    /// Without waiting: an engine not there yet holds nothing.
    fn evict_idle(&self) {
        let slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        let Slot::Set(tts) = &*slot else { return };
        let tts = tts.clone();
        drop(slot);
        tts.evict_idle();
    }
}

pub trait Output: Send + Sync {
    /// Blocks until playback ends. Returns true when interrupted, including
    /// by any `interrupt` after generation `since`, even one that came
    /// before this call.
    fn play_since(&self, since: u64, samples: &[f32], rate: u32) -> anyhow::Result<bool>;

    /// Blocks until playback ends. Returns true when interrupted.
    fn play(&self, samples: &[f32], rate: u32) -> anyhow::Result<bool> {
        self.play_since(self.generation(), samples, rate)
    }

    /// Queues `samples` to play at `gain`, the user's volume, straight after
    /// what was queued before them and returns without waiting for them, so
    /// the next can be queued in time. True when an interrupt after
    /// generation `since` means they will not play. The gain comes apart
    /// from the samples so an output can meter speech as it is, whatever
    /// the volume. An output that cannot queue plays them whole first,
    /// scaled.
    fn queue_since(
        &self,
        since: u64,
        samples: &[f32],
        rate: u32,
        gain: f32,
    ) -> anyhow::Result<bool> {
        let scaled: Vec<f32> = samples.iter().map(|s| s * gain).collect();
        self.play_since(since, &scaled, rate)
    }

    /// Blocks until everything queued has played. Returns true when
    /// interrupted after generation `since`.
    fn drain_since(&self, since: u64) -> anyhow::Result<bool> {
        Ok(self.generation() != since)
    }

    fn interrupt(&self);

    /// Bumped by every `interrupt`, so work that precedes playback (such as
    /// synthesis) can tell it was interrupted before anything played.
    fn generation(&self) -> u64;

    /// Fails, saying why, when what is queued would never be heard: there
    /// is no output device, say. Never fails by default.
    fn check(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

/// 20 ms of 440 Hz per character, so tests can reason about duration.
pub struct ToneTts;

impl Tts for ToneTts {
    fn synthesize(&self, text: &str, _voice: &Voice) -> anyhow::Result<Pcm> {
        let rate = 24_000u32;
        let n = (text.chars().count() as f32 * 0.02 * rate as f32) as usize;
        let samples = (0..n)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.3)
            .collect();
        Ok(Pcm { samples, rate })
    }
}

/// Speaks like `ToneTts` and records the text, voice and language of each
/// call. `prepare` fails for the voice ids in `missing`, like a voice
/// that cannot be downloaded.
#[derive(Default)]
pub struct RecordingTts {
    pub missing: Vec<&'static str>,
    calls: Mutex<Vec<&'static str>>,
    languages: Mutex<Vec<Language>>,
    texts: Mutex<Vec<String>>,
    evictions: AtomicUsize,
}

impl RecordingTts {
    pub fn missing(ids: &[&'static str]) -> Self {
        Self {
            missing: ids.to_vec(),
            ..Self::default()
        }
    }

    /// Each synthesis so far, by its voice's id.
    pub fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }

    /// The language of each synthesis so far.
    pub fn languages(&self) -> Vec<Language> {
        self.languages.lock().unwrap().clone()
    }

    /// The text of each synthesis so far.
    pub fn texts(&self) -> Vec<String> {
        self.texts.lock().unwrap().clone()
    }

    /// How many times it was asked to let go of what is idle.
    pub fn evictions(&self) -> usize {
        self.evictions.load(Ordering::SeqCst)
    }
}

impl Tts for RecordingTts {
    fn prepare(&self, voice: &Voice) -> anyhow::Result<()> {
        if self.missing.contains(&voice.id) {
            anyhow::bail!("{} could not be downloaded", voice.id);
        }
        Ok(())
    }

    fn synthesize(&self, text: &str, voice: &Voice) -> anyhow::Result<Pcm> {
        self.synthesize_in(text, Language::English, voice)
    }

    fn synthesize_in(&self, text: &str, language: Language, voice: &Voice) -> anyhow::Result<Pcm> {
        self.calls.lock().unwrap().push(voice.id);
        self.languages.lock().unwrap().push(language);
        self.texts.lock().unwrap().push(text.to_string());
        ToneTts.synthesize(text, voice)
    }

    fn evict_idle(&self) {
        self.evictions.fetch_add(1, Ordering::SeqCst);
    }
}

/// Plays nothing. `interrupt` before `play` makes the next play report an
/// interruption, which is enough to test the speak flow.
#[derive(Default)]
pub struct NullOutput {
    interrupted: AtomicBool,
    generation: AtomicU64,
    plays: AtomicUsize,
}

impl NullOutput {
    pub fn new() -> Self {
        Self::default()
    }

    /// How many times `play` or `play_since` ran.
    pub fn plays(&self) -> usize {
        self.plays.load(Ordering::SeqCst)
    }
}

impl Output for NullOutput {
    fn play_since(&self, since: u64, _samples: &[f32], _rate: u32) -> anyhow::Result<bool> {
        self.plays.fetch_add(1, Ordering::SeqCst);
        let pre_armed = self.interrupted.swap(false, Ordering::SeqCst);
        Ok(pre_armed || self.generation() != since)
    }

    fn interrupt(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.interrupted.store(true, Ordering::SeqCst);
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_helpers() {
        let pcm = Pcm {
            samples: vec![0.5, -0.5, 0.5, -0.5],
            rate: 4,
        };
        assert_eq!(pcm.duration_secs(), 1.0);
        assert!((pcm.rms() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn fixtures_behave() {
        let charles = crate::voices::default_voice();
        let pcm = ToneTts.synthesize("abcde", charles).unwrap();
        assert_eq!(pcm.rate, 24_000);
        assert!(
            (pcm.duration_secs() - 0.1).abs() < 1e-3,
            "20 ms per character"
        );
        assert!(pcm.rms() > 0.1);

        let out = NullOutput::new();
        assert!(!out.play(&pcm.samples, pcm.rate).unwrap());
        out.interrupt();
        assert!(
            out.play(&pcm.samples, pcm.rate).unwrap(),
            "pre-armed interrupt is honoured"
        );
    }

    /// What is asked of an engine not there yet waits for it, so speech
    /// queued before the models are loaded plays once they are.
    #[test]
    fn pending_waits_for_the_engine_it_is_given() {
        let pending = Arc::new(Pending::default());
        let charles = crate::voices::default_voice();
        let waiting = {
            let pending = pending.clone();
            std::thread::spawn(move || pending.synthesize("abcde", charles))
        };
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!waiting.is_finished(), "nothing to speak with yet");
        pending.set(Arc::new(ToneTts));
        let pcm = waiting.join().unwrap().unwrap();
        assert_eq!(pcm, ToneTts.synthesize("abcde", charles).unwrap());
        assert!(pending.prepare(charles).is_ok(), "delegated, at once");
    }

    /// say turned off while its models load: what waits for the engine
    /// fails, so the speech worker drops it and ends.
    #[test]
    fn an_abandoned_pending_fails_what_waits_on_it() {
        let pending = Arc::new(Pending::default());
        let charles = crate::voices::default_voice();
        let waiting = {
            let pending = pending.clone();
            std::thread::spawn(move || pending.synthesize("abcde", charles))
        };
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!waiting.is_finished(), "nothing to speak with yet");
        pending.abandon();
        let e = waiting.join().unwrap().unwrap_err();
        assert!(e.to_string().contains("turned off"), "{e}");
        pending.set(Arc::new(ToneTts));
        assert!(pending.synthesize("abcde", charles).is_err(), "too late");
        assert!(pending.prepare(charles).is_err());
    }

    /// Letting go of idle packs never waits for the engine: before it is
    /// there, there is nothing to let go of.
    #[test]
    fn pending_hands_eviction_to_its_engine_without_waiting() {
        let pending = Pending::default();
        pending.evict_idle();
        let engine = Arc::new(RecordingTts::default());
        pending.set(engine.clone());
        pending.evict_idle();
        assert_eq!(engine.evictions(), 1);
    }

    /// say turned off once its models loaded: Pocket goes with the speech
    /// threads, which finish what they are at with it.
    #[test]
    fn abandoning_an_engine_already_set_keeps_it() {
        let pending = Pending::default();
        pending.set(Arc::new(ToneTts));
        pending.abandon();
        let charles = crate::voices::default_voice();
        assert!(pending.synthesize("abcde", charles).is_ok());
    }
}
