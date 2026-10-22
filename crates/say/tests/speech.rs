//! Time to first sound with Kokoro, synthesis only: nothing is played.

use say::config::Settings;
use say::engine::{Output, Pcm, Tts};
use say::language::Language;
use say::speech::Speech;
use say::tts::kokoro::Kokoro;
use say::voices::{Voice, default_voice};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const REPLY: &str =
    "Right, I'll look into the failing test in the payments module. It should only take a minute.";

/// Kokoro, noting how long each synthesis took.
struct Timed {
    kokoro: Kokoro,
    took: Mutex<Vec<(String, Duration)>>,
}

impl Tts for Timed {
    fn prepare(&self, voice: &Voice) -> anyhow::Result<()> {
        self.kokoro.prepare(voice)
    }

    fn synthesize(&self, text: &str, voice: &Voice, speed: f64) -> anyhow::Result<Pcm> {
        let started = Instant::now();
        let pcm = self.kokoro.synthesize(text, voice, speed);
        let took = started.elapsed();
        self.took.lock().unwrap().push((text.to_string(), took));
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
        self.queue_since(since, samples, rate)
    }

    fn queue_since(&self, _since: u64, samples: &[f32], rate: u32) -> anyhow::Result<bool> {
        let run = (Instant::now(), samples.to_vec(), rate);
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

/// Where the first sound in `samples` is, at `rate`.
fn first_sound(samples: &[f32], rate: u32) -> Duration {
    let at = samples.iter().position(|s| s.abs() > 0.01).unwrap_or(0);
    Duration::from_secs_f64(at as f64 / f64::from(rate))
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

#[test]
#[ignore = "needs downloaded models"]
fn the_first_sentence_sounds_before_the_whole_reply_is_synthesised() {
    let kokoro = Kokoro::load(
        &say::models::path("kokoro").unwrap(),
        say::models::voice_path,
    )
    .unwrap();
    let voice = default_voice();
    kokoro.prepare(voice).unwrap();
    kokoro.synthesize("Warming up.", voice, 1.0).unwrap();
    let tts = std::sync::Arc::new(Timed {
        kokoro,
        took: Mutex::default(),
    });
    let output = std::sync::Arc::new(Kept::default());
    let speech = Speech::new(tts.clone(), output.clone(), 600, voice);

    let (mut befores, mut afters) = (Vec::new(), Vec::new());
    for _ in 0..3 {
        // Before: the whole reply synthesised, then played from its start.
        let started = Instant::now();
        let whole = tts.kokoro.synthesize(REPLY, voice, 1.0).unwrap();
        let synthesis = started.elapsed();
        let lead = first_sound(&whole.samples, whole.rate);
        befores.push(synthesis + lead);
        eprintln!(
            "before: {:?} ({synthesis:?} to synthesise, then {lead:?} of silence)",
            synthesis + lead
        );

        // After: a sentence at a time, its silence trimmed.
        output.runs.lock().unwrap().clear();
        tts.took.lock().unwrap().clear();
        let started = Instant::now();
        speech
            .speak(REPLY, Language::English, Settings::default())
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while speech.speaking() {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        let runs = output.runs.lock().unwrap();
        assert_eq!(runs.len(), 2, "a sentence at a time");
        let (queued, samples, rate) = &runs[0];
        let after = (*queued - started) + first_sound(samples, *rate);
        afters.push(after);
        let took: Vec<Duration> = tts.took.lock().unwrap().iter().map(|&(_, t)| t).collect();
        let plays = Duration::from_secs_f64(samples.len() as f64 / f64::from(*rate));
        let next = runs[1].0 - *queued;
        eprintln!(
            "after: {after:?} ({:?} and {:?} to synthesise each sentence; the second \
             ready {next:?} after the first, which plays for {plays:?})",
            took[0], took[1]
        );
        assert!(next < plays, "the second sentence was late");
    }
    let (before, after) = (median(befores), median(afters));
    eprintln!("median time to first sound: {before:?} before, {after:?} after");
    assert!(after < before);
}
