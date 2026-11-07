//! Speech in a language through Pocket, heard back by listen's Parakeet
//! v3, as say plays it: each sentence split into say's pieces, each piece
//! spoken and shaped with the pause say leaves after it, then heard in
//! 80 ms pieces as a microphone delivers them. Each clip is written to
//! `$TMPDIR/say-<code>/` to listen to.
//!
//! The ear reads listen's model from voice's cache and Pocket its packs,
//! and nothing is fetched: `voice models --fetch` puts listen's model,
//! English's pack and the configured voice there, and a daemon fetches
//! each other pack and voice the first time it speaks in it.

// Each test takes what it needs.
#![allow(dead_code)]

pub mod numbers;
pub mod sentences;

use anyhow::Context;
use listen::engine::{Recognizer, SAMPLE_RATE as HEARS};
use say::engine::Tts;
use say::language::Language;
use say::models::ModelFile;
use say::speech::{CLAUSE_PAUSE, SENTENCE_PAUSE, shaped};
use say::tts::pocket::{Pocket, SAMPLE_RATE};
use say::tts::sentences::pieces;
use say::voices::Voice;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// 80 ms at 16 kHz, as the microphone delivers it to listen.
const PIECE: usize = HEARS as usize * 80 / 1000;

/// The seeds of the noise each run draws, a sentence's own from each:
/// two runs, so a rate is a mean of two draws and their gap the spread.
const RUNS: [u64; 2] = [1, 2];

/// listen's recogniser, hearing speech back.
pub struct Ear(Box<dyn Recognizer>);

impl Ear {
    /// This system's Parakeet TDT v3, from voice's cache: the recogniser
    /// for any language, which every round trip's rates were held to.
    pub fn load() -> Ear {
        let models = common::paths::cache_dir();
        Ear(
            listen::engine::load(listen::config::Language::Any, &models, false)
                .with_context(|| format!("listen's model in {}", models.display()))
                .unwrap(),
        )
    }

    /// What the recogniser hears in `pcm24k`, Pocket's 24 kHz.
    pub fn hear(&mut self, pcm24k: &[f32]) -> String {
        let pcm16k = common::resample::resample(pcm24k, SAMPLE_RATE, HEARS).unwrap();
        listen::engine::transcribe(self.0.as_mut(), &pcm16k, PIECE)
            .unwrap()
            .trim()
            .to_string()
    }
}

/// Pocket from voice's cache, fetching nothing: a pack or voice not
/// there as pinned fails.
pub fn pocket() -> Pocket {
    let cache = say::models::cache_dir().unwrap();
    Pocket::load(&cache, pinned(cache.clone())).unwrap()
}

/// A fetch that checks each file in `cache` against its pin, as a fetch
/// does, and fetches nothing.
pub fn pinned(cache: PathBuf) -> impl Fn(&[ModelFile]) -> anyhow::Result<()> + Send + Sync {
    move |files| {
        for file in files {
            common::verify::verify(&cache.join(file.file.as_ref()), file.sha256, file.min_bytes)
                .with_context(|| format!("{}: a round trip fetches nothing", file.file))?;
        }
        Ok(())
    }
}

/// The language's own number reader, which writes digits out as the
/// speech says them, since the ear writes forty two where the text says
/// 42.
pub type Read = fn(&str) -> String;

/// Lowercase words, numbers read out, punctuation gone and accents kept.
pub fn words(text: &str, read: Read) -> Vec<String> {
    read(text)
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Edits to turn `heard` into `said`, in words.
fn edits(said: &str, heard: &str, read: Read) -> usize {
    let (said, heard) = (words(said, read), words(heard, read));
    let mut row: Vec<usize> = (0..=heard.len()).collect();
    for (i, s) in said.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, h) in heard.iter().enumerate() {
            let substitute = diagonal + usize::from(s != h);
            diagonal = row[j + 1];
            row[j + 1] = substitute.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[heard.len()]
}

/// Word error rate: edits to turn `heard` into `said`, per word said.
pub fn wer(said: &str, heard: &str, read: Read) -> f64 {
    edits(said, heard, read) as f64 / words(said, read).len().max(1) as f64
}

/// The engine a round trip speaks through, each held to its own rates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Onnx,
    CoreMl,
}

/// The engine this system speaks through: Core ML on a Mac, ONNX
/// Runtime elsewhere.
pub fn engine() -> Engine {
    if cfg!(target_os = "macos") {
        Engine::CoreMl
    } else {
        Engine::Onnx
    }
}

/// The rate a round trip is held to on each engine, as each measured it;
/// never loosened. NaN where it is not measured yet.
#[derive(Debug, Clone, Copy)]
pub struct Held {
    pub coreml: f64,
    pub onnx: f64,
}

impl Held {
    /// The rate for the engine the round trip runs on.
    pub fn here(self) -> f64 {
        match engine() {
            Engine::Onnx => self.onnx,
            Engine::CoreMl => self.coreml,
        }
    }
}

/// The voice each language's round trip is measured in: English's the
/// default, picked by its round trip among the British voices, and
/// elsewhere one of the language's own.
pub fn measuring(language: Language) -> &'static Voice {
    let id = match language {
        Language::English => say::voices::DEFAULT,
        Language::French => "estelle",
        Language::German => "juergen",
        Language::Spanish => "lola",
        Language::Portuguese => "rafael",
        Language::Italian => "giovanni",
        Language::Dutch => "daan",
    };
    say::voices::find(id).unwrap()
}

/// The voice `language`'s round trip measures: its measuring voice, or
/// the one `VOICE` names, whose rates are printed, not held.
pub fn voice(language: Language) -> &'static Voice {
    match std::env::var("VOICE") {
        Ok(id) => say::voices::find(&id).unwrap_or_else(|| panic!("{id} is not a voice")),
        Err(_) => measuring(language),
    }
}

/// Pocket from voice's cache, loaded once for every round trip of a test.
fn loaded() -> &'static Pocket {
    static POCKET: OnceLock<Pocket> = OnceLock::new();
    POCKET.get_or_init(pocket)
}

/// The ear, loaded once for every round trip of a test.
fn ear() -> std::sync::MutexGuard<'static, Ear> {
    static EAR: OnceLock<Mutex<Ear>> = OnceLock::new();
    let ear = EAR.get_or_init(|| Mutex::new(Ear::load()));
    ear.lock().unwrap_or_else(|e| e.into_inner())
}

/// The mean word error rate over `sentences` spoken in `language` by the
/// voice it measures (see `voice`), as `name`.
pub fn round_trip(language: Language, name: &str, sentences: &[&str], read: Read) -> f64 {
    round_trip_in(voice(language), language, name, sentences, read)
}

/// As `round_trip`, in `voice`: the mean of `RUNS`, each sentence heard
/// once a run as say plays it, its pieces and their pauses joined. Each
/// sentence of more than one piece is heard a piece at a time as well, so
/// the words the ear makes up across a pause are counted apart.
pub fn round_trip_in(
    voice: &Voice,
    language: Language,
    name: &str,
    sentences: &[&str],
    read: Read,
) -> f64 {
    round_trip_on(loaded(), voice, language, name, sentences, read)
}

/// As `round_trip_in`, through `pocket`.
pub fn round_trip_on(
    pocket: &Pocket,
    voice: &Voice,
    language: Language,
    name: &str,
    sentences: &[&str],
    read: Read,
) -> f64 {
    let mut ear = ear();
    eprintln!("{name}: {} through {}", voice.id, pocket.engine());
    let dir = std::env::temp_dir().join(format!("say-{}", language.code()));
    std::fs::create_dir_all(&dir).unwrap();
    let (mut rates, mut alone_rates, mut invented) = (Vec::new(), Vec::new(), 0);
    for (run, seed) in RUNS.into_iter().enumerate() {
        let (mut total, mut alone_total) = (0.0, 0.0);
        for (i, said) in sentences.iter().enumerate() {
            pocket.reseed(seed * 1_000 + i as u64);
            let mut joined = Vec::new();
            let mut alone = Vec::new();
            let split = pieces(said);
            for piece in &split {
                let pcm = pocket.synthesize_in(piece.text, language, voice).unwrap();
                let pause = if piece.ends_sentence {
                    SENTENCE_PAUSE
                } else {
                    CLAUSE_PAUSE
                };
                let pcm = shaped(pcm, pause, 1.0);
                if split.len() > 1 {
                    alone.push(ear.hear(&pcm.samples));
                }
                joined.extend(pcm.samples);
            }
            let wav = dir.join(format!("{name}_{}_{}.wav", run + 1, i + 1));
            write_wav(&wav, &joined);
            let heard = ear.hear(&joined);
            let rate = wer(said, &heard, read);
            total += rate;
            eprintln!(
                "{name} {} run {}: {:.1}%\n  said  {said}\n  heard {heard}",
                i + 1,
                run + 1,
                rate * 100.0
            );
            if alone.is_empty() {
                alone_total += rate;
                continue;
            }
            let alone = alone.join(" ");
            alone_total += wer(said, &alone, read);
            let extra = edits(said, &heard, read).saturating_sub(edits(said, &alone, read));
            invented += extra;
            if alone != heard {
                eprintln!("  alone {alone}");
            }
        }
        rates.push(total / sentences.len() as f64);
        alone_rates.push(alone_total / sentences.len() as f64);
    }
    let mean = rates.iter().sum::<f64>() / rates.len() as f64;
    eprintln!(
        "{name}: {:.2}% of words misheard ({}), {mean:?} to hold; each piece heard \
         alone {}; {invented} words more joined than alone; clips in {}",
        mean * 100.0,
        percents(&rates),
        percents(&alone_rates),
        dir.display()
    );
    mean
}

/// Rates as percentages, a run each.
fn percents(rates: &[f64]) -> String {
    let shown: Vec<String> = rates.iter().map(|r| format!("{:.2}%", r * 100.0)).collect();
    shown.join(" and ")
}

fn write_wav(path: &std::path::Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for &s in samples {
        writer.write_sample(s).unwrap();
    }
    writer.finalize().unwrap();
}

/// Fails unless `rate`, `language`'s in the voice it measures, is no
/// worse than what `held` measured on this engine; passes where it is not
/// measured yet, or in a voice other than the measuring one.
pub fn assert_held(language: Language, rate: f64, held: Held) {
    let voice = voice(language);
    if voice != measuring(language) {
        eprintln!("{:.2}% in {}: not held", rate * 100.0, voice.id);
        return;
    }
    assert_no_worse(rate, held);
}

/// Fails unless `rate` is no worse than what `held` measured on this
/// engine; passes where it is not measured yet.
pub fn assert_no_worse(rate: f64, held: Held) {
    let measured = held.here();
    if measured.is_nan() {
        eprintln!(
            "{:.2}% through {:?}, not held there yet",
            rate * 100.0,
            engine()
        );
        return;
    }
    assert!(
        rate <= measured + 1e-9,
        "{:.2}% against {:.2}% through {:?}",
        rate * 100.0,
        measured * 100.0,
        engine()
    );
}
