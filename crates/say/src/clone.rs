//! `callbox clone`'s steps: a recording made a prompt, heard by Mimi's
//! encoder as latents, which are kept in the voice's directory, and each
//! pack in the cache told them through its projection, its state kept
//! beside them. A pack fetched later gets its state the first time the
//! voice speaks its language (see `tts::pocket`), so a clone never
//! fetches a pack.

use crate::language::Language;
use crate::tts::pocket::hub::{self, Projection, Token};
use crate::tts::pocket::mimi::Encoder;
use crate::tts::pocket::{Backend, DIM, LATENT, Snapshot, load_backend, packs, prompt, state};
use crate::voices;
use anyhow::{Context, Result, anyhow, ensure};
use std::path::{Path, PathBuf};

/// What `callbox clone` says before it records or reads anything.
pub const CONSENT: &str =
    "Clone only your own voice, or one you have explicit consent to use (Kyutai's terms).";

/// A voice made.
#[derive(Debug)]
pub struct Made {
    pub id: String,
    /// Where its latents and states are.
    pub dir: PathBuf,
    /// The prompt heard, after it was made one.
    pub seconds: f32,
    /// The languages it has a state for already.
    pub languages: Vec<Language>,
}

/// What a pack hears of a voice: `bos_before_voice`, then each latent,
/// rows of `LATENT`, through `speaker_proj`, a row of its width each.
pub fn conditioning(latents: &[f32], projection: &Projection) -> Vec<f32> {
    let mut rows = projection.bos_before_voice.clone();
    for latent in latents.as_chunks::<LATENT>().0 {
        rows.extend(
            projection
                .speaker_proj
                .as_chunks::<LATENT>()
                .0
                .iter()
                .map(|weights| weights.iter().zip(latent).map(|(w, x)| w * x).sum::<f32>()),
        );
    }
    rows
}

/// The voice of `latents` as `backend`'s pack holds it, through its
/// `projection`.
pub fn state(backend: &dyn Backend, latents: &[f32], projection: &Projection) -> Result<Snapshot> {
    ensure!(
        latents.len().is_multiple_of(LATENT),
        "latents of {} values, not rows of {LATENT}",
        latents.len()
    );
    ensure!(
        projection.speaker_proj.len() == DIM * LATENT && projection.bos_before_voice.len() == DIM,
        "a projection of {} and {} values, not {DIM} by {LATENT} and {DIM}",
        projection.speaker_proj.len(),
        projection.bos_before_voice.len()
    );
    backend.prefill(&conditioning(latents, projection))
}

/// Makes the voice `id` in `voices` of a recording, `samples` of
/// `channels` interleaved at `rate`: its latents, and a state for each
/// pack in `cache`. Mimi's encoder is fetched into `cache` with `token`
/// the first time. `progress` is told each step as a sentence.
#[allow(clippy::too_many_arguments)]
pub fn clone_from_samples(
    cache: &Path,
    voices: &Path,
    id: &str,
    samples: &[f32],
    rate: u32,
    channels: usize,
    token: Option<&Token>,
    progress: &mut dyn FnMut(&str),
) -> Result<Made> {
    Cloner::here().make(cache, voices, id, samples, rate, channels, token, progress)
}

/// Loads Mimi's encoder from a cache, fetching it there with the token
/// the first time.
type LoadEncoder = dyn Fn(&Path, Option<&Token>) -> Result<Encoder>;
/// A pack's projection, by its name, from a cache.
type Project = dyn Fn(&Path, &str) -> Result<Projection>;
/// The backend of the pack in a directory.
type LoadBackend = dyn Fn(&Path) -> Result<Box<dyn Backend>>;

/// What a clone loads its models with: a test's fakes, or this system's.
struct Cloner {
    encoder: Box<LoadEncoder>,
    projection: Box<Project>,
    backend: Box<LoadBackend>,
}

impl Cloner {
    /// This system's: the encoder and the projections from the cache, and
    /// each pack through Core ML on a Mac, ONNX Runtime elsewhere.
    fn here() -> Cloner {
        Cloner {
            encoder: Box::new(|cache, token| {
                let file = hub::ensure_encoder(cache, token)?;
                let bytes =
                    std::fs::read(&file).with_context(|| format!("read {}", file.display()))?;
                Encoder::load(&bytes)
            }),
            projection: Box::new(hub::ensure_projection),
            backend: Box::new(load_backend),
        }
    }

    /// As `clone_from_samples`, through these loaders.
    #[allow(clippy::too_many_arguments)]
    fn make(
        &self,
        cache: &Path,
        voices: &Path,
        id: &str,
        samples: &[f32],
        rate: u32,
        channels: usize,
        token: Option<&Token>,
        progress: &mut dyn FnMut(&str),
    ) -> Result<Made> {
        voices::valid_id(id).map_err(|why| anyhow!(why))?;
        ensure!(
            samples.iter().all(|s| s.is_finite()),
            "the recording holds samples that are not numbers"
        );
        let prompt = prompt::prepare(samples, rate, channels)?;
        let seconds = prompt.len() as f32 / prompt::RATE as f32;
        let encoder = (self.encoder)(cache, token)?;
        progress(&format!("encoding {seconds:.1} s of speech"));
        let latents = encoder.encode(&prompt);
        drop(encoder);
        let dir = voices.join(id);
        private_dir(&dir)?;
        state::save(&dir.join(state::LATENTS), &state::write_latents(&latents))?;
        forget(&dir)?;
        let mut languages = Vec::new();
        for language in Language::offered() {
            let (Some(pack), Some(name)) =
                (packs::dir(cache, language), packs::HERE.pack_name(language))
            else {
                continue;
            };
            if !packs::all_in(cache, &packs::pack(language)) {
                continue;
            }
            let projection = (self.projection)(cache, name)?;
            let backend = (self.backend)(&pack)?;
            let snapshot = state(&*backend, &latents, &projection)?;
            state::save(
                &dir.join(format!("{name}.safetensors")),
                &state::write(&snapshot),
            )?;
            progress(&format!("{}'s state made", language.name()));
            languages.push(language);
        }
        Ok(Made {
            id: id.to_string(),
            dir,
            seconds,
            languages,
        })
    }
}

/// Removes the states in `dir` an earlier clone of its name made, which
/// its new latents make again.
fn forget(dir: &Path) -> Result<()> {
    for name in Language::ALL
        .into_iter()
        .filter_map(|l| packs::HERE.pack_name(l))
    {
        let file = dir.join(format!("{name}.safetensors"));
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("remove {}", file.display()));
            }
            _ => {}
        }
    }
    Ok(())
}

/// `dir` and any directory above it that is missing, readable by the user
/// alone on unix.
fn private_dir(dir: &Path) -> Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(dir)
        .with_context(|| format!("make {}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::pocket::packs::HERE;
    use crate::tts::pocket::safetensors;
    use crate::tts::pocket::tests::{Fake, write_pack};
    use std::sync::{Arc, Mutex};

    /// A projection that hears nothing of the voice.
    fn silent() -> Projection {
        Projection {
            speaker_proj: vec![0.0; DIM * LATENT],
            bos_before_voice: vec![0.0; DIM],
        }
    }

    /// A cloner over fakes: Mimi's encoder of seed 1, `silent`'s
    /// projection, and `Fake` for every pack, each pack's name noted in
    /// `projected`.
    fn faked(projected: Arc<Mutex<Vec<String>>>) -> Cloner {
        Cloner {
            encoder: Box::new(|_, token| {
                assert!(token.is_none());
                Ok(Encoder::fake(1))
            }),
            projection: Box::new(move |_, pack| {
                projected.lock().unwrap().push(pack.to_string());
                Ok(silent())
            }),
            backend: Box::new(|_| Ok(Box::new(Fake::new(vec![], Arc::default())))),
        }
    }

    /// `seconds` of a tone at 24 kHz.
    fn tone(seconds: f32) -> Vec<f32> {
        (0..(seconds * 24_000.0) as usize)
            .map(|i| 0.5 * (std::f32::consts::TAU * 220.0 * i as f32 / 24_000.0).sin())
            .collect()
    }

    #[test]
    fn a_clone_writes_the_latents_and_a_state_per_cached_pack() {
        let cache = tempfile::tempdir().unwrap();
        write_pack(cache.path(), HERE, Language::English, 126);
        let data = tempfile::tempdir().unwrap();
        let voices = data.path().join("voices");
        let dir = voices.join("me");
        let projected = Arc::new(Mutex::new(Vec::new()));
        let mut said = Vec::new();
        let made = faked(projected.clone())
            .make(
                cache.path(),
                &voices,
                "me",
                &tone(5.0),
                24_000,
                1,
                None,
                &mut |line| said.push(line.to_string()),
            )
            .unwrap();
        assert_eq!(made.id, "me");
        assert_eq!(made.dir, dir);
        assert_eq!(made.languages, [Language::English]);
        assert!((made.seconds - 5.08).abs() < 0.01, "{}", made.seconds);
        assert_eq!(said, ["encoding 5.1 s of speech", "English's state made"]);
        assert_eq!(*projected.lock().unwrap(), ["english_2026-10"]);
        let latents =
            state::read_latents(&std::fs::read(dir.join(state::LATENTS)).unwrap()).unwrap();
        // 121,920 samples, padded to 64 frames.
        assert_eq!(latents.len(), 64 * LATENT);
        let english = std::fs::read(dir.join("english_2026-10.safetensors")).unwrap();
        let english = safetensors::snapshot(&english).unwrap();
        assert_eq!(english.positions, 1 + 64, "BOS, then a latent a position");
        #[cfg(unix)]
        for made in [&voices, &dir] {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(made).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{}", made.display());
        }
    }

    #[test]
    fn a_clone_forgets_the_states_an_earlier_one_of_its_name_made() {
        let dir = tempfile::tempdir().unwrap();
        for file in [
            "german.safetensors",
            "english_2026-10.safetensors",
            "notes.txt",
        ] {
            std::fs::write(dir.path().join(file), b"an earlier me").unwrap();
        }
        forget(dir.path()).unwrap();
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["notes.txt"], "only what callbox writes goes");
    }

    #[test]
    fn clone_takes_a_plain_name() {
        let cache = tempfile::tempdir().unwrap();
        let voices = tempfile::tempdir().unwrap();
        let untouched = Cloner {
            encoder: Box::new(|_, _| panic!("loaded")),
            projection: Box::new(|_, _| panic!("projected")),
            backend: Box::new(|_| panic!("loaded")),
        };
        for (id, why) in [
            ("Emma", "lower-case letters, digits and hyphens only"),
            ("charles", "charles is a built-in voice"),
        ] {
            let e = untouched
                .make(
                    cache.path(),
                    voices.path(),
                    id,
                    &tone(6.0),
                    24_000,
                    1,
                    None,
                    &mut |_| panic!("progress"),
                )
                .unwrap_err();
            assert!(e.to_string().contains(why), "{id}: {e}");
        }
        assert_eq!(
            std::fs::read_dir(voices.path()).unwrap().count(),
            0,
            "nothing written"
        );
    }

    #[test]
    fn a_recording_that_is_not_all_numbers_is_refused() {
        let cache = tempfile::tempdir().unwrap();
        let voices = tempfile::tempdir().unwrap();
        let mut samples = tone(6.0);
        samples[100] = f32::NAN;
        let e = faked(Arc::default())
            .make(
                cache.path(),
                voices.path(),
                "me",
                &samples,
                24_000,
                1,
                None,
                &mut |_| {},
            )
            .unwrap_err();
        assert!(e.to_string().contains("not numbers"), "{e}");
        assert_eq!(std::fs::read_dir(voices.path()).unwrap().count(), 0);
    }

    #[test]
    fn conditioning_puts_bos_first_and_projects_each_latent() {
        // Two outputs: the sum of a latent, and its first value.
        let mut speaker_proj = vec![1.0; LATENT];
        speaker_proj.extend((0..LATENT).map(|i| if i == 0 { 1.0 } else { 0.0 }));
        let projection = Projection {
            speaker_proj,
            bos_before_voice: vec![9.0, 8.0],
        };
        let latents: Vec<f32> = (0..2 * LATENT)
            .map(|i| (i / LATENT + 1) as f32 * 0.5)
            .collect();
        let mut latents = latents;
        latents[LATENT] = 3.0;
        assert_eq!(
            conditioning(&latents, &projection),
            [9.0, 8.0, 16.0, 0.5, 3.0 + 31.0, 3.0]
        );
        assert_eq!(conditioning(&[], &projection), [9.0, 8.0], "BOS alone");
    }
}
