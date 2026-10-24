//! `voice clone`: a voice of your own, made from a recording of you (see
//! `say::clone`), here a WAV file.

use anyhow::{Context, Result, anyhow, bail};
use say::clone::{CONSENT, clone_from_samples};
use say::tts::pocket::hub;
use std::path::Path;

/// Makes the voice `name` of the WAV file `from`, Kyutai's line first,
/// then each step and how to use it. Without a file it is to record you
/// through the daemon at `socket`, which is not here yet.
pub fn run(name: &str, from: Option<&Path>, socket: &Path) -> Result<()> {
    println!("{CONSENT}");
    say::voices::valid_id(name).map_err(|why| anyhow!(why))?;
    let Some(wav) = from else {
        let _ = socket;
        bail!("recording is not here yet; pass --from <wav>");
    };
    let (samples, rate, channels) = read(wav)?;
    let token = hub::token(|name| std::env::var_os(name), &common::paths::home());
    clone_from_samples(
        &common::paths::cache_dir(),
        &common::paths::voices_dir(),
        name,
        &samples,
        rate,
        channels,
        token.as_ref(),
        &mut |line| println!("{line}"),
    )?;
    println!(
        "`{name}` is yours: set `voice = \"{name}\"` in `voice config`, or hear it with `voice say --voice {name} hello`; other languages are made the first time an agent speaks them."
    );
    Ok(())
}

/// The WAV file at `path`, of any rate and channels, 8 to 32-bit integers
/// or floats: its samples interleaved, from -1 to 1, its rate and its
/// channels.
fn read(path: &Path) -> Result<(Vec<f32>, u32, usize)> {
    let read = || -> hound::Result<_> {
        let mut wav = hound::WavReader::open(path)?;
        let spec = wav.spec();
        let samples = match spec.sample_format {
            hound::SampleFormat::Float => wav.samples::<f32>().collect::<hound::Result<_>>()?,
            hound::SampleFormat::Int => {
                let full = (1u64 << spec.bits_per_sample.saturating_sub(1)) as f32;
                wav.samples::<i32>()
                    .map(|s| s.map(|s| s as f32 / full))
                    .collect::<hound::Result<_>>()?
            }
        };
        Ok((samples, spec.sample_rate, usize::from(spec.channels)))
    };
    read().with_context(|| format!("read {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `samples` written to a WAV file of `spec` in `dir`.
    fn wav<S: hound::Sample + Copy>(
        dir: &Path,
        spec: hound::WavSpec,
        samples: &[S],
    ) -> std::path::PathBuf {
        let path = dir.join(format!(
            "{}-{:?}.wav",
            spec.bits_per_sample, spec.sample_format
        ));
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for &s in samples {
            writer.write_sample(s).unwrap();
        }
        writer.finalize().unwrap();
        path
    }

    #[test]
    fn a_wav_of_any_rate_channels_and_depth_is_read_as_floats() {
        let dir = tempfile::tempdir().unwrap();
        let spec = |channels, sample_rate, bits_per_sample, sample_format| hound::WavSpec {
            channels,
            sample_rate,
            bits_per_sample,
            sample_format,
        };
        let int = hound::SampleFormat::Int;
        let stereo = wav(
            dir.path(),
            spec(2, 48_000, 16, int),
            &[16_384i16, -32_768, 0, 8_192],
        );
        assert_eq!(
            read(&stereo).unwrap(),
            (vec![0.5, -1.0, 0.0, 0.25], 48_000, 2)
        );
        let eight = wav(dir.path(), spec(1, 16_000, 8, int), &[64i8, -128]);
        assert_eq!(read(&eight).unwrap(), (vec![0.5, -1.0], 16_000, 1));
        let wide = wav(dir.path(), spec(1, 44_100, 32, int), &[1i32 << 30]);
        assert_eq!(read(&wide).unwrap().0, [0.5]);
        let float = wav(
            dir.path(),
            spec(1, 24_000, 32, hound::SampleFormat::Float),
            &[0.25f32, -0.75],
        );
        assert_eq!(read(&float).unwrap(), (vec![0.25, -0.75], 24_000, 1));
        let e = read(&dir.path().join("none.wav")).unwrap_err();
        assert!(format!("{e:#}").contains("none.wav"), "{e:#}");
    }
}
