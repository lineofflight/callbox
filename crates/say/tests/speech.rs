//! Time to first sound with Pocket, through say's own pipeline: from the
//! request to the first sound in the samples reaching the output, against
//! the first sentence's synthesis alone. Nothing is played.

mod common;

use say::config::Settings;
use say::engine::{Output, Pcm, Tts};
use say::language::Language;
use say::speech::Speech;
use say::tts::pocket::Pocket;
use say::voices::{Voice, default_voice};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FIRST: &str = "Right, I'll look into the failing test in the payments module.";
const REPLY: &str =
    "Right, I'll look into the failing test in the payments module. It should only take a minute.";
/// The noise each synthesis draws, so the pipeline's first sentence is the
/// one synthesised alone, frame for frame.
const SEED: u64 = 7;

/// Pocket, noting when each synthesis started and ended.
struct Timed {
    pocket: Pocket,
    spans: Mutex<Vec<(Instant, Instant)>>,
}

impl Tts for Timed {
    fn prepare(&self, voice: &Voice) -> anyhow::Result<()> {
        self.pocket.prepare(voice)
    }

    fn synthesize(&self, text: &str, voice: &Voice) -> anyhow::Result<Pcm> {
        self.synthesize_in(text, Language::English, voice)
    }

    fn synthesize_in(&self, text: &str, language: Language, voice: &Voice) -> anyhow::Result<Pcm> {
        if self.spans.lock().unwrap().is_empty() {
            self.pocket.reseed(SEED);
        }
        let started = Instant::now();
        let pcm = self.pocket.synthesize_in(text, language, voice);
        self.spans.lock().unwrap().push((started, Instant::now()));
        pcm
    }
}

/// Keeps each run of samples queued to it, and when it came.
#[derive(Default)]
struct Kept {
    generation: AtomicU64,
    runs: Mutex<Vec<(Instant, Vec<f32>, u32)>>,
}

impl Output for Kept {
    fn play_since(&self, since: u64, samples: &[f32], rate: u32) -> anyhow::Result<bool> {
        self.queue_since(since, samples, rate, 1.0)
    }

    fn queue_since(
        &self,
        _since: u64,
        samples: &[f32],
        rate: u32,
        gain: f32,
    ) -> anyhow::Result<bool> {
        let scaled = samples.iter().map(|s| s * gain).collect();
        let run = (Instant::now(), scaled, rate);
        self.runs.lock().unwrap().push(run);
        Ok(false)
    }

    fn interrupt(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
}

/// Where the first sound in `samples` is, at `rate`: the first sample past
/// a hundredth of their peak.
fn first_sound(samples: &[f32], rate: u32) -> Duration {
    let peak = samples.iter().fold(0f32, |p, s| p.max(s.abs()));
    let at = samples
        .iter()
        .position(|s| s.abs() > peak / 100.0)
        .unwrap_or(0);
    Duration::from_secs_f64(at as f64 / f64::from(rate))
}

/// Where the speech in `samples` begins, at `rate`: the first 10 ms within
/// 40 dB of their peak.
fn speaking(samples: &[f32], rate: u32) -> Duration {
    let window = rate as usize / 100;
    let peak = samples.iter().fold(0f32, |p, s| p.max(s.abs()));
    let at = samples
        .chunks(window)
        .position(|w| say::engine::rms(w) > peak / 100.0)
        .unwrap_or(0);
    Duration::from_secs_f64((at * window) as f64 / f64::from(rate))
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

fn ms(d: Duration) -> String {
    format!("{:.0} ms", d.as_secs_f64() * 1000.0)
}

#[test]
#[ignore = "needs the Pocket packs"]
fn the_first_sentence_sounds_as_soon_as_it_is_synthesised() {
    let voice = default_voice();
    let pocket = common::pocket();
    pocket.prepare(voice).unwrap();
    pocket
        .synthesize_in("Warming up.", Language::English, voice)
        .unwrap();
    let tts = Arc::new(Timed {
        pocket,
        spans: Mutex::default(),
    });
    let output = Arc::new(Kept::default());
    let speech = Speech::new(tts.clone(), output.clone(), 600, voice);

    let (mut alone, mut through, mut gaps) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..5 {
        // The first sentence synthesised alone, from the same noise.
        tts.pocket.reseed(SEED);
        let started = Instant::now();
        let first = tts
            .pocket
            .synthesize_in(FIRST, Language::English, voice)
            .unwrap();
        let synthesis = started.elapsed();
        alone.push(synthesis);

        // The reply through the pipeline, its first sentence that one.
        output.runs.lock().unwrap().clear();
        tts.spans.lock().unwrap().clear();
        let asked = Instant::now();
        speech
            .speak(REPLY, Language::English, Settings::default())
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while speech.speaking() {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        let runs = output.runs.lock().unwrap();
        let spans = tts.spans.lock().unwrap();
        assert_eq!(runs.len(), 2, "a sentence at a time");
        let (queued, samples, rate) = &runs[0];
        let (began, ended) = spans[0];
        let sound = first_sound(samples, *rate);
        let heard = *queued - asked + sound;
        through.push(heard);
        gaps.push(heard.saturating_sub(synthesis));
        eprintln!(
            "alone {}; first sound through say {}: {} to the synthesis, {} synthesising, \
             {} to the output, {} into the piece ({} of {} speaking alone)",
            ms(synthesis),
            ms(heard),
            ms(began - asked),
            ms(ended - began),
            ms(*queued - ended),
            ms(sound),
            ms(speaking(&first.samples, first.rate)),
            ms(Duration::from_secs_f32(first.duration_secs())),
        );
    }
    let gap = median(gaps);
    eprintln!(
        "median: {} alone, {} to the first sound, {} between them",
        ms(median(alone)),
        ms(median(through)),
        ms(gap)
    );
    assert!(gap < Duration::from_millis(100), "{}", ms(gap));
}
