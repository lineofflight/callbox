//! Speech in a language through Charsiu and Kokoro, heard back by Whisper
//! set to that language. Each clip is written to `$TMPDIR/say-<code>/` to
//! listen to.
//!
//! say only speaks, so Whisper is here alone, as the ear its speech is
//! measured with, and voice downloads no model for it: see `Ear::load`.

// Each test takes what it needs.
#![allow(dead_code)]

use say::audio::resample::resample;
use say::language::Language;
use say::models::{path, voice_path};
use say::tts::kokoro::{Kokoro, SAMPLE_RATE};
use say::tts::multilingual::Multilingual;
use std::time::Instant;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

/// Devanagari's nukta and chandrabindu, which Whisper writes or leaves out
/// as it pleases: a letter with a nukta, precomposed or not, is the
/// letter, and a chandrabindu an anusvara.
fn plain(c: char) -> Option<char> {
    const NUKTA: [char; 8] = ['क', 'ख', 'ग', 'ज', 'ड', 'ढ', 'फ', 'य'];
    match c {
        '\u{093C}' => None,
        '\u{0901}' => Some('\u{0902}'),
        '\u{0958}'..='\u{095F}' => Some(NUKTA[c as usize - 0x958]),
        c => Some(c),
    }
}

/// The language's own number reader, which writes digits out as the
/// speech says them: Whisper hears quarenta e duas and may write 40 e 2.
pub type Read = fn(&str) -> String;

/// Lowercase words, numbers read out, punctuation gone and accents kept,
/// Devanagari's virama joining its letters.
pub fn words(text: &str, read: Read) -> Vec<String> {
    let text: String = read(text)
        .to_lowercase()
        .chars()
        .filter_map(plain)
        .collect();
    text.split(|c: char| !c.is_alphanumeric() && c != '\u{094D}')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Word error rate: edits to turn `heard` into `said`, per word said.
pub fn wer(said: &str, heard: &str, read: Read) -> f64 {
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
    row[heard.len()] as f64 / said.len() as f64
}

/// Whisper's model, as a PSST that dictated cached it.
const WHISPER: &str = "whisper-large-v3-turbo-q5_0.bin";

/// Where `WHISPER` comes from, at the revision the rates were measured
/// with.
const WHISPER_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin";

/// Whisper, hearing speech back.
pub struct Ear(WhisperContext);

impl Ear {
    /// Whisper from the model in voice's cache directory, where it must be
    /// put by hand.
    pub fn load() -> Self {
        let model = common::paths::cache_dir().join(WHISPER);
        assert!(
            model.is_file(),
            "the round trips hear with Whisper: download {WHISPER_URL} to {}",
            model.display()
        );
        whisper_rs::install_logging_hooks();
        let params = WhisperContextParameters::default();
        Self(WhisperContext::new_with_params(model.to_str().unwrap(), params).unwrap())
    }

    /// What Whisper, set to `language`, hears in `pcm16k`.
    pub fn hear(&self, language: Language, pcm16k: &[f32]) -> String {
        let heard = self.segments(language, pcm16k);
        let pieces: Vec<&str> = heard.iter().map(|(piece, _)| piece.as_str()).collect();
        pieces.join(" ")
    }

    /// As `hear`, less what Whisper itself rates more likely non-speech
    /// than speech, and what it leaves empty: how Japanese was measured.
    pub fn hear_speech(&self, language: Language, pcm16k: &[f32]) -> String {
        let heard = self.segments(language, pcm16k);
        let pieces: Vec<&str> = heard
            .iter()
            .filter(|(piece, no_speech)| !piece.is_empty() && *no_speech <= 0.5)
            .map(|(piece, _)| piece.as_str())
            .collect();
        pieces.join(" ")
    }

    /// Each segment Whisper, set to `language`, hears in `pcm16k`, with
    /// how likely it rates it to be no speech at all.
    fn segments(&self, language: Language, pcm16k: &[f32]) -> Vec<(String, f32)> {
        let mut samples = pcm16k.to_vec();
        samples.resize(samples.len().max(24_000), 0.0);
        let mut state = self.0.create_state().unwrap();
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some(language.code()));
        params.set_translate(false);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_suppress_blank(true);
        state.full(params, &samples).unwrap();
        state
            .as_iter()
            .map(|s| {
                let piece = s.to_str_lossy().unwrap().trim().to_string();
                (piece, s.no_speech_probability())
            })
            .collect()
    }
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

/// The engine a round trip speaks through, each held to its own rates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Onnx,
    CoreMl,
}

/// The engine this system speaks through, Core ML on a Mac and ONNX
/// Runtime elsewhere; `SAY_ENGINE=onnx` runs a Mac's round trip through
/// ONNX Runtime instead, its model put in the cache by hand (see
/// `say::models::path`).
pub fn engine() -> Engine {
    match std::env::var("SAY_ENGINE").as_deref() {
        Ok("onnx") => Engine::Onnx,
        #[cfg(target_os = "macos")]
        Ok("coreml") | Ok("") | Err(_) => Engine::CoreMl,
        #[cfg(not(target_os = "macos"))]
        Ok("coreml") => panic!("Core ML speaks on a Mac alone"),
        #[cfg(not(target_os = "macos"))]
        Ok("") | Err(_) => Engine::Onnx,
        Ok(other) => panic!("SAY_ENGINE is onnx or coreml, not {other:?}"),
    }
}

/// Kokoro through `engine()`.
pub fn kokoro() -> Kokoro {
    match engine() {
        Engine::Onnx => Kokoro::load(&path("kokoro").unwrap(), voice_path).unwrap(),
        #[cfg(target_os = "macos")]
        Engine::CoreMl => {
            Kokoro::load_coreml(&say::models::cache_dir().unwrap(), voice_path).unwrap()
        }
        #[cfg(not(target_os = "macos"))]
        Engine::CoreMl => unreachable!("Core ML speaks on a Mac alone"),
    }
}

/// The rate a round trip is held to on each engine, as each last measured
/// it; never loosened.
#[derive(Debug, Clone, Copy)]
pub struct Held {
    pub onnx: f64,
    pub coreml: f64,
}

impl Held {
    /// The same rate on both engines.
    pub const fn same(rate: f64) -> Self {
        Self {
            onnx: rate,
            coreml: rate,
        }
    }

    /// The rate for the engine the round trip runs on.
    pub fn here(self) -> f64 {
        match engine() {
            Engine::Onnx => self.onnx,
            Engine::CoreMl => self.coreml,
        }
    }
}

/// The voice each language's round trip is measured in: one of its own,
/// so the numbers compare with espeak's on the same voice.
fn native(language: Language) -> &'static say::voices::Voice {
    let id = match language {
        Language::English | Language::German => "bf_emma",
        Language::Spanish => "ef_dora",
        Language::French => "ff_siwis",
        Language::Italian => "if_sara",
        Language::Portuguese => "pf_dora",
        Language::Hindi => "hf_alpha",
        Language::Japanese => "jf_alpha",
    };
    say::voices::find(id).unwrap()
}

/// The mean word error rate over `sentences` spoken in `language` by its
/// native voice, as `name`.
pub fn round_trip(language: Language, name: &str, sentences: &[&str], read: Read) -> f64 {
    let voice = native(language);
    let kokoro = kokoro();
    eprintln!("speaking through {}", kokoro.engine());
    let ear = Ear::load();
    let multilingual = Multilingual::default();
    let started = Instant::now();
    multilingual.phonemize(language, "a");
    eprintln!("charsiu loaded in {:?}", started.elapsed());

    let dir = std::env::temp_dir().join(format!("say-{}", language.code()));
    std::fs::create_dir_all(&dir).unwrap();
    let (mut total, mut guessed, mut spent) = (0.0, 0, std::time::Duration::ZERO);
    for (i, said) in sentences.iter().enumerate() {
        let started = Instant::now();
        let phonemes = multilingual.phonemize(language, said);
        spent += started.elapsed();
        guessed += words(said, read).len();
        let pcm = kokoro.synthesize_phonemes(&phonemes, voice, 1.0).unwrap();
        let wav = dir.join(format!("{name}_{}.wav", i + 1));
        write_wav(&wav, &pcm.samples);
        let heard = ear.hear(language, &resample(&pcm.samples, pcm.rate, 16_000).unwrap());
        let rate = wer(said, &heard, read);
        total += rate;
        eprintln!(
            "{name} {}: {:.1}%\n  said  {said}\n  ps    {phonemes}\n  heard {heard}",
            i + 1,
            rate * 100.0
        );
    }
    let mean = total / sentences.len() as f64;
    eprintln!(
        "{name}: {:.2}% of words misheard; {:.1} ms a word phonemised, uncached; clips in {}",
        mean * 100.0,
        spent.as_secs_f64() * 1000.0 / guessed as f64,
        dir.display()
    );
    mean
}

/// Fails unless `rate` is no worse than what `held` measured on this
/// engine.
pub fn assert_no_worse(rate: f64, held: Held) {
    let measured = held.here();
    assert!(
        rate <= measured + 1e-9,
        "{:.2}% against {:.2}% through {:?}",
        rate * 100.0,
        measured * 100.0,
        engine()
    );
}
