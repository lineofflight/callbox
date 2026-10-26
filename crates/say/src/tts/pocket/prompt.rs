//! A recording made a voice prompt as Kyutai's model was trained on: mono,
//! 24 kHz, at most 10 s, and ending on a short pause, since a prompt that
//! ends on speech makes the model carry on that utterance.

use anyhow::{Result, ensure};

/// The prompt's rate, Mimi's.
pub const RATE: u32 = 24_000;
/// The most of a recording a prompt takes, about the length of Kyutai's
/// own voices: from a 20 s prompt Kyutai's Spanish model ends a sentence
/// at its semicolon, and its Portuguese one at times. With the 80 ms pause
/// after it, 126 latents, well inside the Core ML prefill's 256.
pub const MAX_SECONDS: f32 = 10.0;
/// The least speech a prompt needs.
pub const MIN_SECONDS: f32 = 5.0;
/// `end_on_pause`'s frame, 20 ms; a prompt keeps at least one, so the
/// fade always fits.
const LEVEL_FRAME: usize = 480;
/// A frame this far below the loudest is silence.
const FLOOR_DB: f32 = 35.0;
/// A recording whose loudest frame is below this, in dBFS, holds nothing
/// heard: a muted microphone, the wrong input, a file of silence.
const HEARD_DB: f32 = -50.0;
/// The fade before the pause, 20 ms, and the pause, 80 ms.
const FADE: usize = 480;
const PAUSE: usize = 1920;
/// How far back from the cut at `MAX_SECONDS` a pause is looked for.
const TAIL: usize = 3 * RATE as usize;

/// Interleaved frames of `channels` at `rate` made a prompt: mixed to
/// mono, resampled to `RATE`, the first `MAX_SECONDS`, cut back to a
/// pause in the last 3 s where it was that long, and `end_on_pause`.
/// Refused when nothing in it reaches `HEARD_DB`, as a voice made of
/// silence would only be found out when an agent next speaks.
pub fn prepare(samples: &[f32], rate: u32, channels: usize) -> Result<Vec<f32>> {
    ensure!(channels > 0, "a recording of no channels");
    let mono: Vec<f32> = samples
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect();
    let mut wav = common::resample::resample(&mono, rate, RATE)?;
    let most = (MAX_SECONDS * RATE as f32) as usize;
    if wav.len() >= most {
        wav.truncate(most);
        let db = levels(&wav);
        let floor = loudest(&db) - FLOOR_DB;
        if let Some(i) = ((most - TAIL) / LEVEL_FRAME..db.len())
            .rev()
            .find(|&i| db[i] <= floor)
        {
            wav.truncate((i + 1) * LEVEL_FRAME);
        }
    }
    ensure!(
        loudest(&levels(&wav)) >= HEARD_DB,
        "nothing was heard: check the microphone, or the file"
    );
    let wav = end_on_pause(&wav);
    let seconds = wav.len() as f32 / RATE as f32;
    ensure!(
        wav.len() >= (MIN_SECONDS * RATE as f32) as usize,
        "the prompt is {seconds:.1} s; {MIN_SECONDS} s to {MAX_SECONDS} s of speech are needed"
    );
    Ok(wav)
}

/// Kyutai's `end_on_pause`: the trailing silence (frames of 20 ms more
/// than 35 dB below the loudest) cut, the last 20 ms faded out, and 80 ms
/// of silence after.
pub fn end_on_pause(wav: &[f32]) -> Vec<f32> {
    let db = levels(wav);
    if db.is_empty() {
        return wav.to_vec();
    }
    let floor = loudest(&db) - FLOOR_DB;
    let last = db.iter().rposition(|&d| d > floor).unwrap_or_default();
    let end = (last + 1) * LEVEL_FRAME;
    let mut out = wav[..end].to_vec();
    for (i, s) in out[end - FADE..].iter_mut().enumerate() {
        *s *= 1.0 - i as f32 / (FADE - 1) as f32;
    }
    out.resize(end + PAUSE, 0.0);
    out
}

/// Each whole frame's level: `20 log10(rms + 1e-12)`.
fn levels(wav: &[f32]) -> Vec<f32> {
    wav.as_chunks::<LEVEL_FRAME>()
        .0
        .iter()
        .map(|frame| {
            let power =
                frame.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / LEVEL_FRAME as f64;
            (20.0 * (power.sqrt() + 1e-12).log10()) as f32
        })
        .collect()
}

fn loudest(db: &[f32]) -> f32 {
    db.iter().copied().fold(f32::NEG_INFINITY, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `seconds` of a 220 Hz tone at `rate`, silent wherever `quiet` says.
    fn tone(seconds: f32, rate: u32, quiet: impl Fn(f32) -> bool) -> Vec<f32> {
        (0..(seconds * rate as f32) as usize)
            .map(|i| {
                let t = i as f32 / rate as f32;
                if quiet(t) {
                    0.0
                } else {
                    0.5 * (std::f32::consts::TAU * 220.0 * t).sin()
                }
            })
            .collect()
    }

    #[test]
    fn a_file_of_any_shape_is_made_a_prompt() {
        let mono = tone(25.0, 48_000, |t| (9.5..9.8).contains(&t));
        let stereo: Vec<f32> = mono.iter().flat_map(|&s| [s, 0.5 * s]).collect();
        let prompt = prepare(&stereo, 48_000, 2).unwrap();
        let gap = (9.5 * RATE as f32) as usize;
        // Cut back from 10 s into the gap, and ending on the gap's start.
        assert!(
            (gap - 480 + 1920..=gap + 480 + 1920).contains(&prompt.len()),
            "{} samples",
            prompt.len()
        );
        let peak = prompt.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(
            (peak - 0.375).abs() < 0.01,
            "the mean of 2 channels: {peak}"
        );
        assert!(prompt[prompt.len() - 1920..].iter().all(|&s| s == 0.0));
    }

    /// From a 20 s prompt Kyutai's Spanish model ends a sentence at its
    /// semicolon, and its Portuguese one at times; from 10 s, about the
    /// length of Kyutai's own voices, neither does.
    #[test]
    fn a_prompt_is_at_most_10_s_and_its_pause() {
        let speech = tone(20.0, RATE, |t| t % 2.0 > 1.8);
        let prompt = prepare(&speech, RATE, 1).unwrap();
        let most = 10 * RATE as usize + PAUSE;
        assert!(prompt.len() <= most, "{} samples", prompt.len());
        assert!(prompt.len() > most - TAIL, "{} samples", prompt.len());
    }

    #[test]
    fn a_prompt_under_5_s_is_refused() {
        let error = prepare(&tone(3.0, RATE, |_| false), RATE, 1).unwrap_err();
        assert_eq!(
            error.to_string(),
            "the prompt is 3.1 s; 5 s to 10 s of speech are needed"
        );
        assert!(prepare(&tone(6.0, RATE, |_| false), RATE, 1).is_ok());
    }

    #[test]
    fn a_recording_of_near_silence_is_refused() {
        let at = |gain: f32| -> Vec<f32> {
            tone(8.0, RATE, |_| false)
                .iter()
                .map(|s| s * gain)
                .collect()
        };
        // A tone of 0.5 at 0.002 is 0.001, -63 dBFS; at 0.02, -43 dBFS.
        for quiet in [at(0.0), at(0.002)] {
            let error = prepare(&quiet, RATE, 1).unwrap_err();
            assert_eq!(
                error.to_string(),
                "nothing was heard: check the microphone, or the file"
            );
        }
        assert!(prepare(&at(0.02), RATE, 1).is_ok(), "quiet, but heard");
        assert!(prepare(&at(1.0), RATE, 1).is_ok());
    }

    #[test]
    fn end_on_pause_trims_silence_and_appends_80_ms() {
        let wav = tone(8.0, RATE, |t| t >= 6.0);
        let out = end_on_pause(&wav);
        let speech = 6 * RATE as usize;
        assert!(
            out.len().abs_diff(speech + 1920) <= 480,
            "{} samples",
            out.len()
        );
        let end = out.len() - 1920;
        assert!(out[end..].iter().all(|&s| s == 0.0), "80 ms of silence");
        assert_eq!(out[end - 1], 0.0, "faded to nothing");
        // The fade is a line from 1 to 0 over the last 480 samples.
        for i in [0, 100, 240, 479] {
            let at = end - 480 + i;
            let gain = 1.0 - i as f32 / 479.0;
            assert!(
                (out[at] - wav[at] * gain).abs() < 1e-6,
                "sample {i} of the fade"
            );
        }
        assert_eq!(out[..end - 480], wav[..end - 480]);
    }
}
