//! The recognisers. On a Mac one hears every language: Parakeet Ultra,
//! Moondream's post-trained Parakeet TDT v3, through Core ML, the encoder
//! on the Neural Engine to spare the battery (see `ultra`). Elsewhere,
//! through ONNX Runtime, one for each language setting: English is heard
//! by NVIDIA's Parakeet Unified 0.6B, made to stream (see `unified`), and
//! any language by Parakeet TDT v3 0.6B, which hears 25 languages and
//! tells them apart itself.
//!
//! v3, and so Ultra, was made to hear a whole recording, so listen
//! streams it through a window (see `tdt`): each step hears the 15 s up
//! to the audio just recorded, and a word is given up to about 2 s after
//! it was said. `coreml` and `onnx` are v3's backends, and Ultra runs
//! through `coreml`.

use crate::config::Language;
use crate::vocabulary::Vocabulary;
use anyhow::Result;
use std::path::Path;
use std::time::Duration;

pub mod bias;
#[cfg(target_os = "macos")]
pub mod coreml;
pub mod onnx;
pub mod tdt;
#[cfg(target_os = "macos")]
pub mod ultra;
pub mod unified;
pub mod window;

/// The window each v3 step hears, in 80 ms frames: 12 new frames a step, and
/// 12 more held back to be heard again with what follows them before
/// their words are typed. The chunk sweep (`examples/sweep.rs`) picked
/// it: fewer frames hear worse, more wait longer.
pub const CHUNK: usize = 12;
pub const HOLDBACK: usize = 12;

/// Samples per second the recognisers take: mono, f32 in -1..1.
pub const SAMPLE_RATE: u32 = 16_000;

/// A streaming recogniser. Text it returns is final: later audio never
/// changes what it has already given.
pub trait Recognizer: Send {
    fn name(&self) -> &'static str;

    /// Drop all state, for a new dictation.
    fn reset(&mut self);

    /// Hear for the vocabulary's terms (`bias`), where the recogniser can:
    /// the text filter's replacement covers the rest.
    fn bias(&mut self, _vocabulary: &Vocabulary) {}

    /// Whether the words are wanted as they come, as for the window shown
    /// while you dictate or a client, or only as the dictation ends. A
    /// recogniser that hears it again whole then (`reread`) may stream
    /// nothing until they are, and catch up once they are. Wanted until
    /// told otherwise.
    fn preview(&mut self, _on: bool) {}

    /// Take recorded audio, of any length, and return the text it has newly
    /// committed to, often empty.
    fn push(&mut self, samples: &[f32]) -> Result<String>;

    /// The dictation is over: hear out the audio still buffered and return
    /// its text. The recogniser is then ready for the next dictation.
    fn finish(&mut self) -> Result<String>;

    /// The words it holds back for audio after them, looked at now as if
    /// the dictation ended here, without giving them: what `finish` would
    /// add were nothing more said, as at a pause. `None` where it cannot.
    fn peek(&mut self) -> Result<Option<String>> {
        Ok(None)
    }

    /// The dictation `finish` just ended, heard again whole, each word
    /// with all the others in view, which is typed in place of the
    /// stream, punctuation and capitals included: `None` where the
    /// recogniser cannot.
    fn reread(&mut self) -> Result<Option<String>> {
        Ok(None)
    }

    /// The dictation `finish` just ended heard again after the one before
    /// it, the one `reset` last followed, as one stretch: what
    /// is heard of each, which says whether a sentence runs on from the
    /// one into the other. `None` where the recogniser cannot, there is
    /// none before, or the two do not fit what it hears at once.
    fn rejoin(&mut self) -> Result<Option<(String, String)>> {
        Ok(None)
    }

    /// Let go of the dictations kept to be heard again.
    fn forget(&mut self) {}
}

/// How often the recogniser for `language` gives text while speech goes
/// on: once a step of its window, 0.96 s for v3 and Ultra, which hears
/// every language on a Mac, and 0.56 s for Unified, which hears English
/// elsewhere. Heard through the test recordings, 80 ms at a time, each
/// step gives some; only a pause leaves one with none.
pub fn step(language: Language) -> Duration {
    #[cfg(target_os = "macos")]
    let frames = {
        let _ = language;
        CHUNK
    };
    #[cfg(not(target_os = "macos"))]
    let frames = match language {
        Language::English => unified::LAYOUT.chunk,
        Language::Any => CHUNK,
    };
    Duration::from_secs_f64((frames * window::FRAME_SAMPLES) as f64 / SAMPLE_RATE as f64)
}

/// The directory, under the models directory, of the model that hears
/// `language` on this system, and a file in it that is there only once
/// the download is whole: on a Mac Ultra's, whatever the language.
pub fn model(language: Language) -> (&'static str, &'static str) {
    #[cfg(target_os = "macos")]
    {
        let _ = language;
        ultra::MODEL
    }
    #[cfg(not(target_os = "macos"))]
    match language {
        Language::English => unified::MODEL,
        Language::Any => (onnx::DIR, "encoder-model.int8.onnx"),
    }
}

/// Load the recogniser for `language` on this system: Ultra on Core ML on
/// a Mac, where nothing else is tried, kept to English for it; Unified or
/// v3 on ONNX Runtime elsewhere. With `reread`, Ultra keeps each
/// dictation to hear it again whole (`Recognizer::reread`); nothing else
/// does.
pub fn load(language: Language, models: &Path, reread: bool) -> Result<Box<dyn Recognizer>> {
    #[cfg(target_os = "macos")]
    {
        let mut ultra = ultra::load(models, reread)?;
        ultra.keep_to(language);
        Ok(Box::new(ultra))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = reread;
        match language {
            Language::English => unified::load(models),
            Language::Any => v3(models),
        }
    }
}

/// Parakeet TDT v3 on this system, streamed, whatever the language set:
/// what hears say's speech back in its round trips, whose error rates
/// were measured through it.
pub fn v3(models: &Path) -> Result<Box<dyn Recognizer>> {
    let layout = window::Layout::v3(CHUNK, HOLDBACK);
    #[cfg(target_os = "macos")]
    return Ok(Box::new(coreml::load(models, layout)?));
    #[cfg(not(target_os = "macos"))]
    return Ok(Box::new(onnx::load(models, layout)?));
}

/// Hear a whole recording through `engine`, in pieces of `chunk` samples as
/// a microphone would deliver them, and return everything it heard.
pub fn transcribe(engine: &mut dyn Recognizer, samples: &[f32], chunk: usize) -> Result<String> {
    engine.reset();
    let mut text = String::new();
    for piece in samples.chunks(chunk.max(1)) {
        text.push_str(&engine.push(piece)?);
    }
    text.push_str(&engine.finish()?);
    Ok(text)
}

/// Read a WAV file as 16 kHz mono f32. Other rates are resampled.
pub fn read_wav(path: &Path) -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = (1u64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|s| s as f32 / scale))
                .collect::<Result<_, _>>()?
        }
    };
    let channels = spec.channels.max(1) as usize;
    let mono: Vec<f32> = samples
        .chunks(channels)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();
    if spec.sample_rate == SAMPLE_RATE {
        Ok(mono)
    } else {
        crate::audio::resample(&mono, spec.sample_rate, SAMPLE_RATE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a Mac Ultra hears every language, a step each 0.96 s; elsewhere
    /// Unified hears English sooner.
    #[test]
    fn each_language_gives_text_once_a_step_of_its_recogniser() {
        let ms = |language| step(language).as_millis();
        let english = if cfg!(target_os = "macos") { 960 } else { 560 };
        assert_eq!((ms(Language::English), ms(Language::Any)), (english, 960));
    }
}
