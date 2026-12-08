//! Pocket TTS, Kyutai's 100M text-to-speech model, as say speaks
//! through it: one pack a language (see `packs`), each its own model and
//! tokenizer, and a voice a state the model is put in before it reads.
//!
//! A piece of text is made plain and cut into chunks (see `text`); the
//! backend embeds each chunk's tokens, and its session takes the voice and
//! those embeddings into a fresh KV cache. Then a frame of 80 ms at a
//! time: the transformer steps on the last latent, the BOS latent first,
//! and says whether it is done; the flow turns its output and some noise
//! into the next latent; Mimi decodes that into audio. A few frames more
//! once it is done, and the chunk ends. FluidAudio's
//! `PocketTtsSynthesizer` (Apache-2.0) is the port this follows; `coreml`
//! is the backend on a Mac, `onnx` everywhere else. A chunk that reaches
//! its frames or the cache's edge without ending is kept as far as it got,
//! with a warning, where FluidAudio's `validateGenerationCompleted` throws:
//! a cut chunk is better heard than none.

#[cfg(test)]
mod clips;
pub mod clone_files;
#[cfg(target_os = "macos")]
pub mod coreml;
pub mod hub;
pub mod lineofflight_files;
pub mod mimi;
pub mod onnx;
pub mod onnx_files;
pub mod packs;
pub mod prompt;
pub mod respellings;
pub mod safetensors;
pub mod state;
pub mod text;
pub mod tokenizer;

use crate::engine::{Pcm, Tts};
use crate::language::Language;
use crate::models::ModelFile;
use crate::vocabulary::{Pronunciation, Said, Vocabulary};
use crate::voices::{self, Voice};
use anyhow::{Context, Result, anyhow, bail, ensure};
use packs::Format;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokenizer::Tokenizer;

/// Samples a second, of Pocket's audio.
pub const SAMPLE_RATE: u32 = 24_000;
/// Samples a generation step makes: 80 ms.
pub const FRAME: usize = 1920;
/// The width of an audio latent, which Mimi decodes into a frame.
pub const LATENT: usize = 32;
/// The transformer's width, and so a text token's embedding's.
pub const DIM: usize = 1024;
/// The positions the KV cache holds: the voice, the text and the frames.
pub const KV_LEN: usize = 512;
/// The tokens a chunk may hold: longer ones can fail to end.
pub const MAX_TOKENS: usize = 50;
/// The transformer's logit above which it is done with a chunk.
pub const EOS_THRESHOLD: f32 = -4.0;
/// How far from the flow's mean a latent is drawn: its noise is scaled by
/// the root of this. Kyutai's 0.3, not FluidAudio's 0.7: the two mishear
/// alike, and 0.3's level is the closer to Kyutai's own engine.
pub const TEMPERATURE: f32 = 0.3;
/// Frames a second, for the budget of a chunk: a second a word, and 2.
const FRAMES_PER_SECOND: f32 = 12.5;
/// A pack that could not be fetched is not tried again for this long.
const RETRY_AFTER: Duration = Duration::from_secs(600);
/// Nor a voice, for this long.
const VOICE_RETRY_AFTER: Duration = Duration::from_secs(60);
/// A pack other than English's not spoken for this long is let go of.
const UNLOAD_AFTER: Duration = Duration::from_secs(15 * 60);
/// Every piece peaks here, below full scale to leave the resampler
/// headroom.
const SPEECH_PEAK: f32 = 0.95;
/// A peak below this is silence; scaling it up would only amplify noise.
const SILENCE_PEAK: f32 = 1e-4;

/// A voice's K and V rows per layer, `positions` of them, `DIM` wide:
/// what the model holds once it has heard the voice.
#[derive(Debug, PartialEq)]
pub struct Snapshot {
    pub layers: Vec<(Vec<f32>, Vec<f32>)>,
    pub positions: usize,
}

/// One chunk's generation, from a KV cache holding a voice and the text.
pub trait Session {
    /// Writes `latent`'s position into the cache; the transformer's
    /// output, `DIM` wide, and the logit that it is done.
    fn step(&mut self, latent: &[f32]) -> Result<(Vec<f32>, f32)>;
    /// The next latent, from the transformer's output and `noise`.
    fn flow(&mut self, transformer_out: &[f32], noise: &[f32]) -> Result<Vec<f32>>;
    /// `FRAME` samples of audio for `latent`, Mimi's state carried on.
    fn decode(&mut self, latent: &[f32]) -> Result<Vec<f32>>;
}

/// What runs a pack's models.
pub trait Backend: Send + Sync {
    /// The embedding of each of `ids`, rows of `DIM`: what the text is to
    /// the model.
    fn embed(&self, ids: &[u32]) -> Result<Vec<f32>>;
    /// The latent the first step reads, `LATENT` wide.
    fn bos(&self) -> &[f32];
    /// A session whose KV cache holds `voice`, then `text`'s embeddings,
    /// rows of `DIM`, and whose Mimi starts afresh.
    fn session(&self, voice: &Snapshot, text: &[f32]) -> Result<Box<dyn Session + '_>>;
    /// The transformer's layers, which a voice's state must match.
    fn layers(&self) -> usize;
    /// What the model holds once it has heard `conditioning`, rows of
    /// `DIM`, from an empty cache: a voice's state, a position a row.
    fn prefill(&self, conditioning: &[f32]) -> Result<Snapshot>;
}

/// xoshiro256**, the flow's source of noise.
pub struct Rng([u64; 4]);

impl Rng {
    /// The generator `seed` gives, spread by SplitMix64.
    pub fn seeded(seed: u64) -> Rng {
        let mut s = seed;
        let mut next = || {
            s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = s;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };
        Rng([next(), next(), next(), next()])
    }

    /// A generator seeded from the clock.
    pub fn from_clock() -> Rng {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Rng::seeded(now.as_nanos() as u64)
    }

    pub fn next_u64(&mut self) -> u64 {
        let s = &mut self.0;
        let result = s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        result
    }

    /// Uniform in [0, 1).
    fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// `n` draws from a normal distribution of deviation `scale`, by
/// Box-Muller.
pub fn gaussian(rng: &mut Rng, n: usize, scale: f32) -> Vec<f32> {
    (0..n)
        .map(|_| {
            let (u1, u2) = (1.0 - rng.unit(), rng.unit());
            let z = (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos();
            z as f32 * scale
        })
        .collect()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Fetches files into the cache, blocking.
type Fetch = dyn Fn(&[ModelFile]) -> Result<()> + Send + Sync;
/// Loads the backend of the pack in a directory.
type Loader = dyn Fn(&Path) -> Result<Box<dyn Backend>> + Send + Sync;
/// A pack's projection, by its name, from the cache, fetched there the
/// first time.
type Project = dyn Fn(&Path, &str) -> Result<hub::Projection> + Send + Sync;

/// This system's backend of the pack in `dir`: Core ML on a Mac, ONNX
/// Runtime elsewhere.
pub fn load_backend(dir: &Path) -> Result<Box<dyn Backend>> {
    #[cfg(target_os = "macos")]
    return Ok(Box::new(coreml::CoreMl::load(dir)?));
    #[cfg(not(target_os = "macos"))]
    {
        let environment = crate::tts::environment()?;
        Ok(Box::new(onnx::Onnx::load(dir, &environment)?))
    }
}

enum Slot<T> {
    Ready(T),
    /// Being fetched, on a thread of its own.
    Fetching,
    /// Being loaded from the cache, by the piece that first asked for it.
    Loading,
    /// Failed then, saying so; tried again after a while.
    Failed(Instant, String),
}

/// A language's pack, loaded.
struct Pack {
    backend: Box<dyn Backend>,
    tokenizer: Tokenizer,
    voices: Mutex<HashMap<String, Slot<Arc<Snapshot>>>>,
    /// The user's voices, by id, as this pack last found them.
    own: Mutex<HashMap<String, Own>>,
    /// When a piece was last spoken from it, or it loaded.
    used: Mutex<Instant>,
}

/// A user's voice as a pack last found it in its folder.
enum Own {
    /// Read, or failed to be, from a file as `Stamp` says it was: read
    /// again once it changes, as a re-clone changes it.
    Read(Stamp, Slot<Arc<Snapshot>>),
    /// Nothing for the pack there, so the default's spoken, as logged.
    Lent,
}

/// A file as it was: where, when it last changed, and its length.
#[derive(Clone, Debug, PartialEq)]
struct Stamp(PathBuf, Option<SystemTime>, u64);

impl Stamp {
    /// `path`'s, if it is a file.
    fn of(path: &Path) -> Option<Stamp> {
        let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
        Some(Stamp(path.to_path_buf(), meta.modified().ok(), meta.len()))
    }
}

/// What a fetch on a thread of its own shares with `Pocket`.
struct Shared {
    cache: PathBuf,
    format: Format,
    fetch: Box<Fetch>,
    loader: Box<Loader>,
    packs: Mutex<HashMap<Language, Slot<Arc<Pack>>>>,
}

/// say's engine: Pocket TTS, a pack a language, English loaded up front and
/// the others fetched the first time they are spoken, and let go of once
/// `UNLOAD_AFTER` passes without them.
pub struct Pocket {
    shared: Arc<Shared>,
    vocabulary: Vocabulary,
    /// The vocabulary's pronunciations as last read, so each term said
    /// in phonemes is logged once a read.
    seen: Mutex<Option<Arc<[Said]>>>,
    temperature: f32,
    rng: Mutex<Rng>,
    /// The user's voices folder, a directory a voice; `None` reads none.
    user_voices: Option<PathBuf>,
    /// Each pack's projection, through which a user's voice is made a
    /// state in a language it has none for yet.
    project: Box<Project>,
}

impl Shared {
    /// `language`'s pack, from the cache, through `loader`.
    fn load(&self, language: Language) -> Result<Pack> {
        let name = language.name();
        let dir = self
            .format
            .dir(&self.cache, language)
            .with_context(|| format!("Pocket does not speak {name}"))?;
        let started = Instant::now();
        let tokenizer = dir.join(self.format.tokenizer());
        let tokenizer = Tokenizer::from_model(
            &std::fs::read(&tokenizer).with_context(|| format!("read {}", tokenizer.display()))?,
        )?;
        let backend = (self.loader)(&dir)?;
        // Every piece the tokenizer gives must have its embedding.
        let last = tokenizer.size().saturating_sub(1) as u32;
        backend.embed(&[last]).with_context(|| {
            format!(
                "the {name} pack cannot embed every one of its tokenizer's {} pieces",
                tokenizer.size()
            )
        })?;
        ensure!(
            backend.bos().len() == LATENT,
            "the {name} pack's BOS latent is {} wide, not {LATENT}",
            backend.bos().len()
        );
        tracing::info!(
            "Pocket's {} pack loaded in {:.2} s",
            language.name(),
            started.elapsed().as_secs_f32()
        );
        Ok(Pack {
            backend,
            tokenizer,
            voices: Mutex::default(),
            own: Mutex::default(),
            used: Mutex::new(Instant::now()),
        })
    }
}

impl Pocket {
    /// Loads English from `cache`, through Core ML on a Mac and ONNX
    /// Runtime elsewhere, failing if it is not there. Another language's
    /// pack, and a voice not in the cache, are fetched with `fetch` the
    /// first time they are spoken.
    pub fn load(
        cache: &Path,
        fetch: impl Fn(&[ModelFile]) -> Result<()> + Send + Sync + 'static,
    ) -> Result<Pocket> {
        Self::with_loader(cache, fetch, packs::HERE, load_backend)
    }

    /// As `load`, from the packs of `format`, each pack's backend loaded by
    /// `loader` from the pack's directory.
    pub fn with_loader(
        cache: &Path,
        fetch: impl Fn(&[ModelFile]) -> Result<()> + Send + Sync + 'static,
        format: Format,
        loader: impl Fn(&Path) -> Result<Box<dyn Backend>> + Send + Sync + 'static,
    ) -> Result<Pocket> {
        let english = format.dir(cache, Language::English).unwrap_or_default();
        ensure!(
            packs::all_in(cache, &format.pack(Language::English)),
            "Pocket's English pack is not whole in {}; run `callbox models speech --fetch`",
            english.display()
        );
        let shared = Shared {
            cache: cache.to_path_buf(),
            format,
            fetch: Box::new(fetch),
            loader: Box::new(loader),
            packs: Mutex::default(),
        };
        let english = shared.load(Language::English)?;
        lock(&shared.packs).insert(Language::English, Slot::Ready(Arc::new(english)));
        Ok(Pocket {
            shared: Arc::new(shared),
            vocabulary: Vocabulary::default(),
            seen: Mutex::default(),
            temperature: TEMPERATURE,
            rng: Mutex::new(Rng::from_clock()),
            user_voices: None,
            project: Box::new(hub::ensure_projection),
        })
    }

    /// Reads the terms in `vocabulary` as it respells them, and follows
    /// its file as it changes.
    pub fn saying(mut self, vocabulary: Vocabulary) -> Self {
        self.vocabulary = vocabulary;
        self
    }

    /// Reads the user's own voices from `dir`, a directory each (see
    /// `voices::scan`).
    pub fn with_user_voices(mut self, dir: PathBuf) -> Self {
        self.user_voices = Some(dir);
        self
    }

    /// Takes each pack's projection from `project`, not the cache.
    #[cfg(test)]
    fn projecting(
        mut self,
        project: impl Fn(&Path, &str) -> Result<hub::Projection> + Send + Sync + 'static,
    ) -> Self {
        self.project = Box::new(project);
        self
    }

    /// Draws latents at `temperature`, not `TEMPERATURE`: for measuring.
    pub fn at_temperature(mut self, temperature: f32) -> Self {
        self.temperature = temperature;
        self
    }

    /// Draws the noise from `seed` from here on, not from the clock: for
    /// measuring, so a round trip says the same each time it runs.
    pub fn reseed(&self, seed: u64) {
        *lock(&self.rng) = Rng::seeded(seed);
    }

    /// What speaks: "Core ML" or "ONNX Runtime".
    pub fn engine(&self) -> &'static str {
        self.shared.format.engine()
    }

    /// The languages whose packs are loaded, in `Language::ALL` order.
    pub fn loaded(&self) -> Vec<Language> {
        let packs = lock(&self.shared.packs);
        Language::ALL
            .into_iter()
            .filter(|l| matches!(packs.get(l), Some(Slot::Ready(_))))
            .collect()
    }

    /// Lets go of each pack but English's not spoken for `idle` by `now`,
    /// its files left in the cache for the next piece in its language to
    /// load again; how many. One still fetching, loading or failed is
    /// kept, and one a piece is speaking from is freed as that ends.
    pub fn evict_idle_at(&self, now: Instant, idle: Duration) -> usize {
        let unspoken = |slot: &Slot<Arc<Pack>>| match slot {
            Slot::Ready(pack) => Some(now.saturating_duration_since(*lock(&pack.used))),
            _ => None,
        };
        let mut packs = lock(&self.shared.packs);
        let gone: Vec<_> = packs
            .extract_if(|&language, slot| {
                language != Language::English && unspoken(slot).is_some_and(|d| d >= idle)
            })
            .collect();
        // Freed unlocked, as the next piece may want another pack.
        drop(packs);
        for (language, slot) in &gone {
            let minutes = unspoken(slot).unwrap_or_default().as_secs() / 60;
            tracing::info!(
                "Pocket's {} pack unloaded after {minutes} minutes unspoken",
                language.name()
            );
        }
        gone.len()
    }

    /// Reads `voice` for every pack loaded, fetching it first where it is
    /// missing.
    pub fn prepare_voice(&self, voice: &str) -> Result<()> {
        let ready: Vec<(Language, Arc<Pack>)> = lock(&self.shared.packs)
            .iter()
            .filter_map(|(&language, slot)| match slot {
                Slot::Ready(pack) => Some((language, pack.clone())),
                _ => None,
            })
            .collect();
        for (language, pack) in ready {
            self.voice(&pack, language, voice)?;
        }
        Ok(())
    }

    /// `language`'s pack: loaded, loaded now from the cache, or else
    /// fetched and loaded on a thread of its own, and this piece not
    /// spoken; while one piece loads it, another is not spoken either. A
    /// fetch or a load that failed is tried again after `RETRY_AFTER`.
    fn pack(&self, language: Language, voice: &str) -> Result<Arc<Pack>> {
        ensure!(
            language.ready(),
            "Pocket does not speak {}",
            language.name()
        );
        let name = language.name();
        let format = self.shared.format;
        let mut slots = lock(&self.shared.packs);
        match slots.get(&language) {
            Some(Slot::Ready(pack)) => {
                *lock(&pack.used) = Instant::now();
                return Ok(pack.clone());
            }
            Some(Slot::Fetching) => bail!("the {name} pack is being fetched"),
            Some(Slot::Loading) => bail!("the {name} pack is being loaded"),
            Some(Slot::Failed(at, e)) if at.elapsed() < RETRY_AFTER => bail!("{e}"),
            _ => {}
        }
        if !packs::all_in(&self.shared.cache, &format.pack(language)) {
            let files = format.required(language, voice)?;
            if let Err(e) = self.fetch_in_background(language, files) {
                let e = format!("Pocket's {name} pack could not be fetched: {e}");
                slots.insert(language, Slot::Failed(Instant::now(), e.clone()));
                bail!("{e}");
            }
            slots.insert(language, Slot::Fetching);
            bail!("the {name} pack is being fetched");
        }
        // In the cache already: loaded here, unlocked, as it takes a while,
        // once fetching has checked it against its pins, and fetched again
        // what fails them.
        slots.insert(language, Slot::Loading);
        drop(slots);
        let loaded = catch_unwind(AssertUnwindSafe(|| {
            (self.shared.fetch)(&format.pack(language))?;
            self.shared.load(language)
        }))
        .unwrap_or_else(|_| Err(anyhow!("panicked")));
        let mut slots = lock(&self.shared.packs);
        match loaded {
            Ok(pack) => {
                let pack = Arc::new(pack);
                slots.insert(language, Slot::Ready(pack.clone()));
                Ok(pack)
            }
            Err(e) => {
                let e = format!("Pocket's {name} pack could not be loaded: {e:#}");
                tracing::warn!("{e}");
                slots.insert(language, Slot::Failed(Instant::now(), e.clone()));
                bail!("{e}")
            }
        }
    }

    /// Fetches `files` and loads `language`'s pack from them on a thread of
    /// its own, which leaves the pack's slot ready or failed. Fails only if
    /// the thread cannot be started.
    fn fetch_in_background(&self, language: Language, files: Vec<ModelFile>) -> Result<()> {
        let shared = self.shared.clone();
        let name = language.name();
        tracing::info!("fetching Pocket's {name} pack");
        std::thread::Builder::new()
            .name("say-pack".into())
            .spawn(move || {
                let loaded = catch_unwind(AssertUnwindSafe(|| {
                    (shared.fetch)(&files)?;
                    shared.load(language)
                }))
                .unwrap_or_else(|_| Err(anyhow!("panicked")));
                let slot = match loaded {
                    Ok(pack) => Slot::Ready(Arc::new(pack)),
                    Err(e) => {
                        let e = format!("Pocket's {name} pack could not be fetched: {e:#}");
                        tracing::warn!("{e}");
                        Slot::Failed(Instant::now(), e)
                    }
                };
                lock(&shared.packs).insert(language, slot);
            })?;
        Ok(())
    }

    /// `voice`'s state for `pack`: one of the user's from their folder
    /// (see `own_voice`), else one of Kyutai's, read the first time it is
    /// asked for and fetched first unless the cache holds it as pinned. A
    /// failure is remembered for `VOICE_RETRY_AFTER`.
    fn voice(&self, pack: &Pack, language: Language, voice: &str) -> Result<Arc<Snapshot>> {
        if voices::find(voice).is_some_and(voices::is_own) {
            return self.own_voice(pack, language, voice);
        }
        match lock(&pack.voices).get(voice) {
            Some(Slot::Ready(snapshot)) => return Ok(snapshot.clone()),
            Some(Slot::Failed(at, e)) if at.elapsed() < VOICE_RETRY_AFTER => bail!("{e}"),
            _ => {}
        }
        let read = (|| {
            let file = self.shared.format.voice_file(language, voice)?;
            // Fetching checks the file against its pin, and fetches it
            // again only when it fails: missing, cut short or changed.
            (self.shared.fetch)(std::slice::from_ref(&file))?;
            snapshot_at(
                &self.shared.cache.join(file.file.as_ref()),
                pack,
                language,
                voice,
            )
        })();
        let slot = match &read {
            Ok(snapshot) => Slot::Ready(snapshot.clone()),
            Err(e) => Slot::Failed(Instant::now(), format!("{e:#}")),
        };
        lock(&pack.voices).insert(voice.to_string(), slot);
        read
    }

    /// The user's `voice`'s state for `language`'s pack: the file named by
    /// the pack in the voice's folder; else, where the folder holds the
    /// voice's latents, the state the pack makes of them, kept there for
    /// next time; else the default voice's, which the log says once. The
    /// folder is looked at each time, and a file read again once it has
    /// changed, so a voice cloned again is heard on the next piece.
    fn own_voice(&self, pack: &Pack, language: Language, voice: &str) -> Result<Arc<Snapshot>> {
        let own = self.user_voices.as_ref().map(|dir| dir.join(voice));
        let Some((dir, name)) = own.zip(self.shared.format.pack_name(language)) else {
            return self.lent(pack, language, voice);
        };
        let file = dir.join(format!("{name}.safetensors"));
        let latents = dir.join(state::LATENTS);
        let Some(found) = Stamp::of(&file).or_else(|| Stamp::of(&latents)) else {
            return self.lent(pack, language, voice);
        };
        match lock(&pack.own).get(voice) {
            Some(Own::Read(stamp, Slot::Ready(snapshot))) if *stamp == found => {
                return Ok(snapshot.clone());
            }
            Some(Own::Read(stamp, Slot::Failed(at, e)))
                if *stamp == found && at.elapsed() < VOICE_RETRY_AFTER =>
            {
                bail!("{e}")
            }
            _ => {}
        }
        let (read, stamp) = if found.0 == file {
            (snapshot_at(&file, pack, language, voice), found)
        } else {
            let read = self.taught(pack, language, voice, &latents, name);
            // The state it kept stands for it from now on.
            (read, Stamp::of(&file).unwrap_or(found))
        };
        let slot = match &read {
            Ok(snapshot) => Slot::Ready(snapshot.clone()),
            Err(e) => Slot::Failed(Instant::now(), format!("{e:#}")),
        };
        lock(&pack.own).insert(voice.to_string(), Own::Read(stamp, slot));
        read
    }

    /// The default voice's state, for the user's `voice`, which has none
    /// for `language`'s pack: said once in the log, until it has one.
    fn lent(&self, pack: &Pack, language: Language, voice: &str) -> Result<Arc<Snapshot>> {
        let known = lock(&pack.own).insert(voice.to_string(), Own::Lent);
        if !matches!(known, Some(Own::Lent)) {
            let name = language.name();
            tracing::warn!(
                "the voice {voice} has no {name} state; speaking {name} in {}",
                voices::DEFAULT
            );
        }
        self.voice(pack, language, voices::DEFAULT)
    }

    /// The state `language`'s pack, `name`, makes of the user's `voice`
    /// from its latents in the file `at`, through the pack's projection,
    /// fetched the first time; kept beside the latents, for the pack to
    /// read from then on.
    fn taught(
        &self,
        pack: &Pack,
        language: Language,
        voice: &str,
        at: &Path,
        name: &str,
    ) -> Result<Arc<Snapshot>> {
        let bytes = std::fs::read(at).with_context(|| format!("read {}", at.display()))?;
        let latents = state::read_latents(&bytes)
            .with_context(|| format!("the latents of the voice {voice}"))?;
        let projection = (self.project)(&self.shared.cache, name)?;
        let snapshot = crate::clone::state(&*pack.backend, &latents, &projection)?;
        let file = at.with_file_name(format!("{name}.safetensors"));
        if let Err(e) = state::save(&file, &state::write(&snapshot)) {
            tracing::warn!(
                "the voice {voice}'s {} state is not kept: {e:#}",
                language.name()
            );
        }
        tracing::info!("the voice {voice} now speaks {}", language.name());
        Ok(Arc::new(snapshot))
    }

    /// The vocabulary's respellings, as of now; a term said in phonemes is
    /// left to be read as written, and logged so once each time the file
    /// is read.
    fn respellings(&self) -> Vec<(String, String)> {
        let pronounced = self.vocabulary.pronunciations();
        let mut seen = lock(&self.seen);
        if !seen
            .as_ref()
            .is_some_and(|seen| Arc::ptr_eq(seen, &pronounced))
        {
            for (term, how) in pronounced.iter() {
                if let Pronunciation::Phonemes(_) = how {
                    tracing::debug!(
                        "the pronunciation of {term} is phonemes, which Pocket cannot say"
                    );
                }
            }
            *seen = Some(pronounced.clone());
        }
        pronounced
            .iter()
            .filter_map(|(term, how)| match how {
                Pronunciation::Respelling(said) => Some((term.clone(), said.clone())),
                Pronunciation::Phonemes(_) => None,
            })
            .collect()
    }

    /// Speaks `text`, written in `language`, in `voice`: its pack loaded,
    /// or fetched in the background and this text not spoken. It peaks at
    /// `SPEECH_PEAK`, so every piece plays at one level.
    pub fn synthesize_text(&self, text: &str, language: Language, voice: &str) -> Result<Pcm> {
        let mut pcm = self.synthesize_raw(text, language, voice)?;
        normalize_peak(&mut pcm.samples, SPEECH_PEAK);
        Ok(pcm)
    }

    /// As `synthesize_text`, at the level the model makes it: for
    /// measuring it against Kyutai's own.
    pub fn synthesize_raw(&self, text: &str, language: Language, voice: &str) -> Result<Pcm> {
        let pack = self.pack(language, voice)?;
        let snapshot = self.voice(&pack, language, voice)?;
        let respellings = respellings::with_built_in(self.respellings(), language);
        let prepared = text::prepare(text, language, &respellings);
        ensure!(
            prepared.chars().any(char::is_alphanumeric),
            "nothing to speak in {} characters",
            text.chars().count()
        );
        let mut samples = Vec::new();
        for chunk in text::chunks(&prepared, &pack.tokenizer, MAX_TOKENS) {
            let words = chunk.text.split_whitespace().count();
            // A chunk that goes on from the one before gets a long text's
            // frames, as FluidAudio's does, and every chunk 2 more.
            let after = 2 + if chunk.mid_sentence {
                1
            } else {
                text::frames_after_eos(words)
            };
            let ids = pack
                .tokenizer
                .encode(&text::lowered(&chunk.text, language, &pack.tokenizer));
            samples.extend(self.generate(&pack, &snapshot, &ids, words, after)?);
        }
        let zeroed = zero_non_finite(&mut samples);
        if zeroed > 0 {
            tracing::warn!(
                "Pocket's {} pack made {zeroed} samples that were not finite, spoken as silence",
                language.name()
            );
        }
        Ok(Pcm {
            samples,
            rate: SAMPLE_RATE,
        })
    }

    /// A chunk's audio: a frame a step until `after` steps past the one
    /// that says it is done, or a second a word and 2 have passed, or the
    /// cache is full.
    fn generate(
        &self,
        pack: &Pack,
        voice: &Snapshot,
        ids: &[u32],
        words: usize,
        after: usize,
    ) -> Result<Vec<f32>> {
        let embeddings = pack.backend.embed(ids)?;
        let filled = voice.positions + ids.len();
        ensure!(
            filled < KV_LEN,
            "{} tokens after a voice of {} positions leave no room in Pocket's cache",
            ids.len(),
            voice.positions
        );
        let budget = ((words + 2) as f32 * FRAMES_PER_SECOND) as usize;
        let limit = budget.min(KV_LEN - filled);
        let mut session = pack.backend.session(voice, &embeddings)?;
        let scale = self.temperature.sqrt();
        let mut latent = pack.backend.bos().to_vec();
        let mut done = None;
        let mut audio = Vec::with_capacity(limit * FRAME);
        for step in 0..limit {
            let (out, eos) = session.step(&latent)?;
            if eos > EOS_THRESHOLD && done.is_none() {
                done = Some(step);
            }
            if done.is_some_and(|at| step >= at + after) {
                break;
            }
            let noise = gaussian(&mut lock(&self.rng), LATENT, scale);
            latent = session.flow(&out, &noise)?;
            audio.extend(session.decode(&latent)?);
        }
        if done.is_none() {
            tracing::warn!("Pocket reached the end of a chunk's {limit} frames before it ended");
        }
        Ok(audio)
    }
}

/// say's engine.
impl Tts for Pocket {
    fn prepare(&self, voice: &Voice) -> Result<()> {
        self.prepare_voice(voice.id)
    }

    fn synthesize(&self, text: &str, voice: &Voice) -> Result<Pcm> {
        self.synthesize_in(text, Language::English, voice)
    }

    fn synthesize_in(&self, text: &str, language: Language, voice: &Voice) -> Result<Pcm> {
        self.synthesize_text(text, language, voice.id)
    }

    fn evict_idle(&self) {
        self.evict_idle_at(Instant::now(), UNLOAD_AFTER);
    }
}

/// The state of `voice` for `language`'s `pack` in the file at `path`,
/// checked to be as deep as the pack's model.
fn snapshot_at(path: &Path, pack: &Pack, language: Language, voice: &str) -> Result<Arc<Snapshot>> {
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let snapshot = safetensors::snapshot(&bytes)
        .with_context(|| format!("the voice {voice} of the {} pack", language.name()))?;
    ensure!(
        snapshot.layers.len() == pack.backend.layers(),
        "the voice {voice} has {} layers, the {} model {}",
        snapshot.layers.len(),
        language.name(),
        pack.backend.layers()
    );
    Ok(Arc::new(snapshot))
}

/// Zeroes each of `samples` that is not finite, and says how many: a pack
/// that makes NaNs speaks silence, and the log says why.
fn zero_non_finite(samples: &mut [f32]) -> usize {
    let mut zeroed = 0;
    for s in samples.iter_mut().filter(|s| !s.is_finite()) {
        *s = 0.0;
        zeroed += 1;
    }
    zeroed
}

/// Scale `samples` so the loudest one reaches `target`, so each piece
/// plays at the same level. Silence is left alone.
fn normalize_peak(samples: &mut [f32], target: f32) {
    let peak = samples.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
    if peak < SILENCE_PEAK {
        return;
    }
    let gain = target / peak;
    for s in samples {
        *s *= gain;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn prefill_gives_the_rows_the_pack_heard() {
        let fake = Fake::new(vec![], Arc::default());
        let heard = fake.prefill(&[0.5; 3 * DIM]).unwrap();
        assert_eq!(heard.positions, 3);
        assert_eq!(heard.layers.len(), fake.layers());
        let (k, v) = &heard.layers[0];
        assert_eq!((k.len(), v.len()), (3 * DIM, 3 * DIM));
        assert_eq!((k[0], k[2 * DIM], v[DIM]), (0.0, 2.0, 1.0));
        assert!(fake.prefill(&[0.5; DIM + 1]).is_err(), "not whole rows");
    }

    #[test]
    fn samples_that_are_not_finite_are_zeroed_and_counted() {
        let mut finite = vec![0.5, -1.0, 0.0];
        assert_eq!(zero_non_finite(&mut finite), 0);
        assert_eq!(finite, [0.5, -1.0, 0.0]);
        let mut samples = vec![0.5, f32::NAN, -0.25, f32::INFINITY, f32::NEG_INFINITY];
        assert_eq!(zero_non_finite(&mut samples), 3);
        assert_eq!(samples, [0.5, 0.0, -0.25, 0.0, 0.0]);
    }

    /// A backend of one layer that embeds the first `pieces` tokens, whose
    /// transformer says it is done at the steps of `eos`, and whose Mimi
    /// makes frames of 0.5.
    pub(crate) struct Fake {
        eos: Vec<usize>,
        frames: Arc<AtomicUsize>,
        pieces: usize,
    }

    impl Fake {
        pub(crate) fn new(eos: Vec<usize>, frames: Arc<AtomicUsize>) -> Fake {
            Fake {
                eos,
                frames,
                pieces: 1000,
            }
        }
    }

    struct FakeSession<'a> {
        fake: &'a Fake,
        step: usize,
        position: usize,
    }

    impl Backend for Fake {
        fn embed(&self, ids: &[u32]) -> Result<Vec<f32>> {
            ensure!(
                ids.iter().all(|&id| (id as usize) < self.pieces),
                "a token past the {} embedded",
                self.pieces
            );
            Ok(ids.iter().flat_map(|&id| [id as f32; DIM]).collect())
        }

        fn bos(&self) -> &[f32] {
            &[0.0; LATENT]
        }

        fn session(&self, voice: &Snapshot, text: &[f32]) -> Result<Box<dyn Session + '_>> {
            let position = voice.positions + text.len() / DIM;
            ensure!(
                position <= KV_LEN,
                "{position} positions overflow the cache"
            );
            Ok(Box::new(FakeSession {
                fake: self,
                step: 0,
                position,
            }))
        }

        fn layers(&self) -> usize {
            1
        }

        /// Each row the position it is at, in K and V.
        fn prefill(&self, conditioning: &[f32]) -> Result<Snapshot> {
            ensure!(conditioning.len().is_multiple_of(DIM), "not rows of {DIM}");
            let positions = conditioning.len() / DIM;
            let rows: Vec<f32> = (0..positions).flat_map(|p| [p as f32; DIM]).collect();
            Ok(Snapshot {
                layers: vec![(rows.clone(), rows)],
                positions,
            })
        }
    }

    impl Session for FakeSession<'_> {
        fn step(&mut self, latent: &[f32]) -> Result<(Vec<f32>, f32)> {
            ensure!(latent.len() == LATENT);
            ensure!(self.position < KV_LEN, "a step past the cache");
            self.position += 1;
            let done = self.fake.eos.contains(&self.step);
            self.step += 1;
            Ok((vec![0.0; DIM], if done { 0.0 } else { -10.0 }))
        }

        fn flow(&mut self, transformer_out: &[f32], noise: &[f32]) -> Result<Vec<f32>> {
            ensure!(transformer_out.len() == DIM && noise.len() == LATENT);
            Ok(noise.to_vec())
        }

        fn decode(&mut self, latent: &[f32]) -> Result<Vec<f32>> {
            ensure!(latent.len() == LATENT);
            self.fake.frames.fetch_add(1, Ordering::SeqCst);
            Ok(vec![0.5; FRAME])
        }
    }

    const WORDS: [&str; 24] = [
        "Done", "the", "tests", "pass", "w1", "W1", "w2", "w3", "w4", "w5", "w6", "w7", "w8", "w9",
        "Ich", "habe", "es", "One", "two", "three", "four", "five", "six", "seven",
    ];

    /// Writes `language`'s pack of `format` into `cache`: every pinned file
    /// there, the models empty, a tokenizer of `WORDS` and a voice,
    /// `charles`, of `positions`.
    pub(crate) fn write_pack(cache: &Path, format: Format, language: Language, positions: usize) {
        for file in format.required(language, "charles").unwrap() {
            let path = cache.join(file.file.as_ref());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"").unwrap();
        }
        let dir = format.dir(cache, language).unwrap();
        let mut pieces = vec![
            (".".to_string(), -1.0, 1),
            ("\u{2581}".to_string(), -5.0, 1),
        ];
        pieces.extend(WORDS.iter().map(|w| (format!("\u{2581}{w}"), -1.0, 1)));
        let pieces: Vec<(&str, f32, u64)> = pieces
            .iter()
            .map(|(p, s, k)| (p.as_str(), *s, *k))
            .collect();
        std::fs::write(
            dir.join(format.tokenizer()),
            tokenizer::fake::model(&pieces),
        )
        .unwrap();
        let voice = format.voice_file(language, "charles").unwrap();
        std::fs::write(
            cache.join(voice.file.as_ref()),
            safetensors::fake::voice(1, positions),
        )
        .unwrap();
    }

    /// A Pocket over a cache of its own holding English, its voice of
    /// `positions`, through `Fake`, which ends at the steps of `eos`, and
    /// fetching with `missing` what the cache lacks.
    fn pocket(
        positions: usize,
        eos: Vec<usize>,
        missing: impl Fn(&[ModelFile]) -> Result<()> + Send + Sync + 'static,
    ) -> (tempfile::TempDir, Pocket, Arc<AtomicUsize>) {
        let cache = tempfile::tempdir().unwrap();
        let fetch = ensuring(cache.path(), missing);
        let (pocket, frames) = pocket_in(cache.path(), positions, eos, fetch);
        (cache, pocket, frames)
    }

    /// As `pocket`, over `cache`, fetching with `fetch`.
    fn pocket_in(
        cache: &Path,
        positions: usize,
        eos: Vec<usize>,
        fetch: impl Fn(&[ModelFile]) -> Result<()> + Send + Sync + 'static,
    ) -> (Pocket, Arc<AtomicUsize>) {
        write_pack(cache, Format::CoreMl, Language::English, positions);
        let frames = Arc::new(AtomicUsize::new(0));
        let counted = frames.clone();
        let pocket = Pocket::with_loader(cache, fetch, Format::CoreMl, move |_| {
            Ok(Box::new(Fake::new(eos.clone(), counted.clone())) as Box<dyn Backend>)
        })
        .unwrap();
        (pocket, frames)
    }

    /// Fetches as `models::ensure` does what is in `cache` already:
    /// nothing, and succeeds. Anything else goes to `missing`.
    fn ensuring(
        cache: &Path,
        missing: impl Fn(&[ModelFile]) -> Result<()> + Send + Sync + 'static,
    ) -> impl Fn(&[ModelFile]) -> Result<()> + Send + Sync + 'static {
        let cache = cache.to_path_buf();
        move |files| {
            if packs::all_in(&cache, files) {
                Ok(())
            } else {
                missing(files)
            }
        }
    }

    fn offline(_: &[ModelFile]) -> Result<()> {
        bail!("offline")
    }

    #[test]
    fn generation_stops_after_eos_plus_the_trailing_frames() {
        let (_cache, pocket, frames) = pocket(126, vec![4], offline);
        // 3 words: done at step 4, then 3 frames and the 2 every chunk gets.
        let pcm = pocket
            .synthesize_text("done the tests", Language::English, "charles")
            .unwrap();
        assert_eq!(pcm.rate, SAMPLE_RATE);
        assert_eq!(pcm.samples.len(), 9 * FRAME);
        assert_eq!(frames.load(Ordering::SeqCst), 9);
        assert!(
            pcm.samples.iter().all(|&s| (s - 0.95).abs() < 1e-6),
            "peak at 0.95"
        );
        // 6 words: 1 frame after, and the 2.
        let pcm = pocket
            .synthesize_text("One two three four five six.", Language::English, "charles")
            .unwrap();
        assert_eq!(pcm.samples.len(), (4 + 1 + 2) * FRAME);
    }

    #[test]
    fn generation_without_eos_stops_at_its_budget() {
        let (_cache, pocket, _) = pocket(126, vec![], offline);
        let pcm = pocket
            .synthesize_text("done the tests", Language::English, "charles")
            .unwrap();
        // (3 words + 2) seconds of 12.5 frames.
        assert_eq!(pcm.samples.len(), 62 * FRAME);
    }

    #[test]
    fn generation_stops_at_the_cache_s_edge() {
        let (_cache, pocket, _) = pocket(500, vec![], offline);
        // 10 tokens after 500 positions leave room for 2 frames.
        let pcm = pocket
            .synthesize_text("w1 w2 w3 w4 w5 w6 w7 w8 w9", Language::English, "charles")
            .unwrap();
        assert_eq!(pcm.samples.len(), 2 * FRAME);
        assert!(
            pocket
                .synthesize_text(&"w1 ".repeat(30), Language::English, "charles")
                .is_err(),
            "a text with no room left in the cache"
        );
    }

    #[test]
    fn nothing_to_say_is_refused() {
        let (_cache, pocket, frames) = pocket(126, vec![2], offline);
        assert!(
            pocket
                .synthesize_text(" ,; ", Language::English, "charles")
                .is_err()
        );
        assert!(
            pocket
                .synthesize_text("done", Language::English, "cosette")
                .is_err()
        );
        assert_eq!(frames.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_missing_pack_is_fetched_once_and_the_piece_is_skipped() {
        let fetches = Arc::new(AtomicUsize::new(0));
        let counted = fetches.clone();
        let (_cache, pocket, _) = pocket(126, vec![2], move |files| {
            assert!(files.iter().any(|f| f.file.contains("v2.1/german/")));
            counted.fetch_add(1, Ordering::SeqCst);
            bail!("offline")
        });
        assert_eq!(pocket.loaded(), [Language::English]);
        let e = pocket
            .synthesize_text("Ich habe es.", Language::German, "charles")
            .unwrap_err();
        assert!(e.to_string().contains("German pack"), "{e}");
        // Until the fetch fails it is being fetched; after, it is not tried
        // again for a while.
        let started = Instant::now();
        let e = loop {
            let e = pocket
                .synthesize_text("Ich habe es.", Language::German, "charles")
                .unwrap_err();
            if e.to_string().contains("could not") || started.elapsed() > Duration::from_secs(5) {
                break e;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(e.to_string().contains("could not"), "{e}");
        assert_eq!(fetches.load(Ordering::SeqCst), 1, "fetched once");
        assert!(
            pocket
                .synthesize_text("done the tests", Language::English, "charles")
                .is_ok(),
            "English speaks on"
        );
        assert_eq!(pocket.loaded(), [Language::English]);
    }

    #[test]
    fn a_fetched_pack_speaks_once_it_is_there() {
        let cache = tempfile::tempdir().unwrap();
        let into = cache.path().to_path_buf();
        let fetch = ensuring(cache.path(), move |_| {
            write_pack(&into, Format::CoreMl, Language::German, 127);
            Ok(())
        });
        let (pocket, _) = pocket_in(cache.path(), 126, vec![2], fetch);
        assert!(
            pocket
                .synthesize_text("Ich habe es.", Language::German, "charles")
                .is_err()
        );
        let started = Instant::now();
        while pocket.loaded() != [Language::English, Language::German] {
            assert!(started.elapsed() < Duration::from_secs(5), "never loaded");
            std::thread::sleep(Duration::from_millis(10));
        }
        let pcm = pocket
            .synthesize_text("Ich habe es.", Language::German, "charles")
            .unwrap();
        assert_eq!(pcm.samples.len(), (2 + 3 + 2) * FRAME);
    }

    /// A Pocket over `cache`, English loaded through `Fake`, German through
    /// `german`.
    fn with_german(
        cache: &Path,
        german: impl Fn() -> Result<()> + Send + Sync + 'static,
    ) -> Pocket {
        write_pack(cache, Format::CoreMl, Language::English, 126);
        write_pack(cache, Format::CoreMl, Language::German, 127);
        let frames = Arc::new(AtomicUsize::new(0));
        Pocket::with_loader(
            cache,
            ensuring(cache, offline),
            Format::CoreMl,
            move |dir| {
                if dir.ends_with("german") {
                    german()?;
                }
                Ok(Box::new(Fake::new(vec![2], frames.clone())) as Box<dyn Backend>)
            },
        )
        .unwrap()
    }

    #[test]
    fn a_pack_that_fails_to_load_is_not_loaded_again_for_a_while() {
        let cache = tempfile::tempdir().unwrap();
        let loads = Arc::new(AtomicUsize::new(0));
        let counted = loads.clone();
        let pocket = with_german(cache.path(), move || {
            counted.fetch_add(1, Ordering::SeqCst);
            bail!("a broken model")
        });
        for _ in 0..2 {
            let e = pocket
                .synthesize_text("Ich habe es.", Language::German, "charles")
                .unwrap_err();
            assert!(e.to_string().contains("could not be loaded"), "{e:#}");
        }
        assert_eq!(loads.load(Ordering::SeqCst), 1, "loaded once");
        assert_eq!(pocket.loaded(), [Language::English]);
    }

    #[test]
    fn a_pack_in_the_cache_is_checked_against_its_pins_before_it_loads() {
        let cache = tempfile::tempdir().unwrap();
        write_pack(cache.path(), Format::CoreMl, Language::German, 127);
        let fetched = Arc::new(Mutex::new(Vec::new()));
        let noted = fetched.clone();
        let (pocket, _) = pocket_in(cache.path(), 126, vec![2], move |files: &[ModelFile]| {
            let files: Vec<_> = files.iter().map(|f| f.file.to_string()).collect();
            noted.lock().unwrap().push(files);
            Ok(())
        });
        assert!(
            pocket
                .synthesize_text("Ich habe es.", Language::German, "charles")
                .is_ok()
        );
        let pack: Vec<_> = Format::CoreMl
            .pack(Language::German)
            .iter()
            .map(|f| f.file.to_string())
            .collect();
        assert_eq!(
            fetched.lock().unwrap()[0],
            pack,
            "the pack, before its voice"
        );
    }

    #[test]
    fn a_pack_is_loaded_once_while_another_piece_asks_for_it() {
        let cache = tempfile::tempdir().unwrap();
        let (started, loading) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let pocket = Arc::new(with_german(cache.path(), move || {
            started.send(()).unwrap();
            wait.lock().unwrap().recv().unwrap();
            Ok(())
        }));
        let first = {
            let pocket = pocket.clone();
            std::thread::spawn(move || {
                pocket.synthesize_text("Ich habe es.", Language::German, "charles")
            })
        };
        loading.recv().unwrap();
        let e = pocket
            .synthesize_text("Ich habe es.", Language::German, "charles")
            .unwrap_err();
        assert!(e.to_string().contains("being loaded"), "{e:#}");
        go.send(()).unwrap();
        assert!(first.join().unwrap().is_ok());
        assert_eq!(pocket.loaded(), [Language::English, Language::German]);
    }

    /// A pack not spoken for `UNLOAD_AFTER` is let go of, its files kept
    /// in the cache, and the log says which.
    #[test]
    fn a_pack_not_spoken_for_a_while_is_unloaded() {
        let cache = tempfile::tempdir().unwrap();
        let pocket = with_german(cache.path(), || Ok(()));
        pocket
            .synthesize_text("Ich habe es.", Language::German, "charles")
            .unwrap();
        let spoken = Instant::now();
        assert_eq!(pocket.evict_idle_at(spoken, UNLOAD_AFTER), 0, "just spoken");
        assert_eq!(pocket.loaded(), [Language::English, Language::German]);
        let log = logged(|| {
            let later = spoken + UNLOAD_AFTER;
            assert_eq!(pocket.evict_idle_at(later, UNLOAD_AFTER), 1);
        });
        assert!(
            log.contains("Pocket's German pack unloaded after 15 minutes unspoken"),
            "{log}"
        );
        assert_eq!(pocket.loaded(), [Language::English]);
        assert!(
            packs::all_in(cache.path(), &Format::CoreMl.pack(Language::German)),
            "its files are kept"
        );
    }

    /// English stays loaded however long it goes unspoken, and a pack
    /// that failed to load is still not tried again for a while.
    #[test]
    fn english_and_a_failed_pack_are_never_unloaded() {
        let cache = tempfile::tempdir().unwrap();
        let loads = Arc::new(AtomicUsize::new(0));
        let counted = loads.clone();
        let pocket = with_german(cache.path(), move || {
            counted.fetch_add(1, Ordering::SeqCst);
            bail!("a broken model")
        });
        let german = || pocket.synthesize_text("Ich habe es.", Language::German, "charles");
        pocket
            .synthesize_text("done the tests", Language::English, "charles")
            .unwrap();
        assert!(german().is_err());
        let later = Instant::now() + 10 * UNLOAD_AFTER;
        assert_eq!(pocket.evict_idle_at(later, UNLOAD_AFTER), 0);
        assert_eq!(pocket.loaded(), [Language::English]);
        let e = german().unwrap_err();
        assert!(e.to_string().contains("could not be loaded"), "{e:#}");
        assert_eq!(loads.load(Ordering::SeqCst), 1, "loaded once");
    }

    /// Each piece spoken in a language keeps its pack another
    /// `UNLOAD_AFTER`.
    #[test]
    fn speaking_keeps_a_pack_loaded() {
        let cache = tempfile::tempdir().unwrap();
        let pocket = with_german(cache.path(), || Ok(()));
        let german = || pocket.synthesize_text("Ich habe es.", Language::German, "charles");
        german().unwrap();
        let first = Instant::now();
        german().unwrap();
        let later = first + UNLOAD_AFTER;
        assert_eq!(pocket.evict_idle_at(later, UNLOAD_AFTER), 0, "spoken since");
        assert_eq!(pocket.loaded(), [Language::English, Language::German]);
    }

    /// A pack let go of loads again from the cache the next time its
    /// language is spoken, and that piece is spoken, nothing fetched.
    #[test]
    fn an_unloaded_pack_loads_again_from_the_cache() {
        let cache = tempfile::tempdir().unwrap();
        let loads = Arc::new(AtomicUsize::new(0));
        let counted = loads.clone();
        let pocket = with_german(cache.path(), move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });
        let german = || pocket.synthesize_text("Ich habe es.", Language::German, "charles");
        german().unwrap();
        let later = Instant::now() + UNLOAD_AFTER;
        assert_eq!(pocket.evict_idle_at(later, UNLOAD_AFTER), 1);
        assert_eq!(pocket.loaded(), [Language::English]);
        german().unwrap();
        assert_eq!(loads.load(Ordering::SeqCst), 2, "loaded again");
        assert_eq!(pocket.loaded(), [Language::English, Language::German]);
    }

    #[test]
    fn a_pack_that_cannot_embed_every_piece_of_its_tokenizer_is_refused() {
        let cache = tempfile::tempdir().unwrap();
        write_pack(cache.path(), Format::CoreMl, Language::English, 126);
        let frames = Arc::new(AtomicUsize::new(0));
        let e = match Pocket::with_loader(cache.path(), offline, Format::CoreMl, move |_| {
            Ok(Box::new(Fake {
                pieces: 3,
                ..Fake::new(vec![2], frames.clone())
            }) as Box<dyn Backend>)
        }) {
            Ok(_) => panic!("loaded"),
            Err(e) => e,
        };
        assert!(e.to_string().contains("26 pieces"), "{e:#}");
    }

    /// An ONNX bundle keeps its tokenizer at its root, and its voices are
    /// Kyutai's, in a directory of their own.
    #[test]
    fn an_onnx_pack_speaks_from_its_bundle_and_kyutai_s_voices() {
        let cache = tempfile::tempdir().unwrap();
        write_pack(cache.path(), Format::Onnx, Language::English, 126);
        let frames = Arc::new(AtomicUsize::new(0));
        let loaded = Arc::new(Mutex::new(None));
        let noted = loaded.clone();
        let pocket = Pocket::with_loader(
            cache.path(),
            ensuring(cache.path(), offline),
            Format::Onnx,
            move |dir| {
                *noted.lock().unwrap() = Some(dir.to_path_buf());
                Ok(Box::new(Fake::new(vec![2], frames.clone())) as Box<dyn Backend>)
            },
        )
        .unwrap();
        assert_eq!(pocket.engine(), "ONNX Runtime");
        assert_eq!(
            loaded.lock().unwrap().as_deref(),
            Some(
                cache
                    .path()
                    .join("pocket-tts-onnx-lineofflight/onnx/english_2026-10")
                    .as_path()
            )
        );
        let pcm = pocket
            .synthesize_text("done the tests", Language::English, "charles")
            .unwrap();
        assert_eq!(pcm.samples.len(), (2 + 3 + 2) * FRAME);
    }

    #[test]
    fn prepare_reads_the_voice_for_every_pack_loaded() {
        let cache = tempfile::tempdir().unwrap();
        let fetched = Arc::new(Mutex::new(Vec::new()));
        let noted = fetched.clone();
        let fetch = ensuring(cache.path(), offline);
        // Every voice read is fetched first, so a file that fails its pin
        // is fetched again; one that passes is left alone.
        let (pocket, _) = pocket_in(cache.path(), 126, vec![2], move |files: &[ModelFile]| {
            noted
                .lock()
                .unwrap()
                .extend(files.iter().map(|f| f.file.to_string()));
            fetch(files)
        });
        let file = |voice| {
            Format::CoreMl
                .voice_file(Language::English, voice)
                .unwrap()
                .file
        };
        pocket.prepare_voice("charles").unwrap();
        assert_eq!(*fetched.lock().unwrap(), [file("charles").to_string()]);
        assert!(
            pocket.prepare_voice("alba").is_err(),
            "not in the cache, and offline"
        );
        assert_eq!(fetched.lock().unwrap().len(), 2);
        std::fs::copy(
            cache.path().join(file("charles").as_ref()),
            cache.path().join(file("alba").as_ref()),
        )
        .unwrap();
        assert!(
            pocket.prepare_voice("alba").is_err(),
            "a failure is remembered"
        );
        assert_eq!(fetched.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_voice_s_file_that_fails_its_pin_is_fetched_again() {
        let cache = tempfile::tempdir().unwrap();
        let into = cache.path().to_path_buf();
        let (pocket, _) = pocket_in(cache.path(), 126, vec![2], move |files| {
            for file in files {
                std::fs::write(
                    into.join(file.file.as_ref()),
                    safetensors::fake::voice(1, 126),
                )?;
            }
            Ok(())
        });
        let charles = Format::CoreMl
            .voice_file(Language::English, "charles")
            .unwrap();
        std::fs::write(cache.path().join(charles.file.as_ref()), b"cut short").unwrap();
        assert!(
            pocket
                .synthesize_text("done the tests", Language::English, "charles")
                .is_ok()
        );
    }

    /// A voices folder holding the user's voice `id`, with a state for
    /// each of `packs`, and `id` found by a scan of it. Each test names a
    /// voice of its own, as what a scan finds is the whole process's.
    fn own_voice(id: &str, packs: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let voice = dir.path().join(id);
        std::fs::create_dir(&voice).unwrap();
        for pack in packs {
            std::fs::write(
                voice.join(format!("{pack}.safetensors")),
                safetensors::fake::voice(1, 100),
            )
            .unwrap();
        }
        assert_eq!(crate::voices::scan(dir.path()), 1);
        dir
    }

    #[test]
    fn a_user_voice_speaks_from_its_folder() {
        let voices = own_voice("speak-me", &["english_2026-10"]);
        assert!(crate::voices::find("speak-me").is_some());
        let cache = tempfile::tempdir().unwrap();
        let fetches = Arc::new(AtomicUsize::new(0));
        let counted = fetches.clone();
        let (pocket, _) = pocket_in(cache.path(), 126, vec![4], move |_: &[ModelFile]| {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });
        let pocket = pocket.with_user_voices(voices.path().to_path_buf());
        let pcm = pocket
            .synthesize_text("done the tests", Language::English, "speak-me")
            .unwrap();
        assert_eq!(pcm.samples.len(), 9 * FRAME);
        assert_eq!(
            fetches.load(Ordering::SeqCst),
            0,
            "its own state, not charles's, which is fetched before it is read"
        );
    }

    #[test]
    fn a_user_voice_missing_a_language_speaks_in_the_default_with_one_line() {
        let voices = own_voice("half-me", &["english_2026-10"]);
        let cache = tempfile::tempdir().unwrap();
        let pocket =
            with_german(cache.path(), || Ok(())).with_user_voices(voices.path().to_path_buf());
        let line = "the voice half-me has no German state; speaking German in charles";
        let log = logged(|| {
            for _ in 0..2 {
                pocket
                    .synthesize_text("Ich habe es.", Language::German, "half-me")
                    .unwrap();
            }
        });
        assert_eq!(log.matches(line).count(), 1, "{log}");
        assert!(log.contains("WARN"), "{log}");
        assert!(
            pocket
                .synthesize_text("done the tests", Language::English, "half-me")
                .is_ok()
        );
    }

    /// The frames `pocket` speaks "done the tests" with in `voice`, its
    /// transformer never done: fewer the more positions the voice holds,
    /// once they leave the cache less room than the budget.
    fn frames_of(pocket: &Pocket, voice: &str) -> usize {
        let pcm = pocket
            .synthesize_raw("done the tests", Language::English, voice)
            .unwrap();
        pcm.samples.len() / FRAME
    }

    #[test]
    fn a_re_cloned_voice_is_heard_on_the_next_piece() {
        let voices = own_voice("reclone-me", &["english_2026-10"]);
        let cache = tempfile::tempdir().unwrap();
        let (pocket, _) = pocket_in(cache.path(), 126, vec![], |_: &[ModelFile]| Ok(()));
        let pocket = pocket.with_user_voices(voices.path().to_path_buf());
        let before = frames_of(&pocket, "reclone-me");
        assert_eq!(frames_of(&pocket, "reclone-me"), before);
        let state = voices.path().join("reclone-me/english_2026-10.safetensors");
        std::fs::write(&state, safetensors::fake::voice(1, 480)).unwrap();
        let after = frames_of(&pocket, "reclone-me");
        assert!(after < before, "{after} frames, as many as before");
        assert!(after <= KV_LEN - 480, "{after} frames");
    }

    #[test]
    fn a_user_voice_speaks_its_state_once_it_has_one() {
        let voices = own_voice("late-me", &[]);
        let cache = tempfile::tempdir().unwrap();
        let (pocket, _) = pocket_in(cache.path(), 126, vec![], |_: &[ModelFile]| Ok(()));
        let pocket = pocket.with_user_voices(voices.path().to_path_buf());
        let charles = frames_of(&pocket, "charles");
        assert_eq!(frames_of(&pocket, "late-me"), charles, "charles's");
        let state = voices.path().join("late-me/english_2026-10.safetensors");
        std::fs::write(&state, safetensors::fake::voice(1, 480)).unwrap();
        let own = frames_of(&pocket, "late-me");
        assert!(own < charles && own <= KV_LEN - 480, "{own} frames");
        assert_eq!(frames_of(&pocket, "charles"), charles, "charles is himself");
    }

    #[test]
    fn a_language_without_a_state_is_prefilled_from_the_latents_once() {
        let voices = tempfile::tempdir().unwrap();
        let dir = voices.path().join("latent-me");
        std::fs::create_dir(&dir).unwrap();
        let latents = state::write_latents(&[0.25; 4 * LATENT]);
        std::fs::write(dir.join(state::LATENTS), latents).unwrap();
        assert_eq!(crate::voices::scan(voices.path()), 1);
        let cache = tempfile::tempdir().unwrap();
        let projected = Arc::new(Mutex::new(Vec::new()));
        let noted = projected.clone();
        let pocket = with_german(cache.path(), || Ok(()))
            .with_user_voices(voices.path().to_path_buf())
            .projecting(move |at, pack| {
                assert!(
                    at.join("pocket-tts-coreml-lineofflight").is_dir(),
                    "the cache"
                );
                noted.lock().unwrap().push(pack.to_string());
                Ok(hub::Projection {
                    speaker_proj: vec![0.0; DIM * LATENT],
                    bos_before_voice: vec![0.0; DIM],
                })
            });
        let line = "the voice latent-me now speaks German";
        let log = logged(|| {
            for _ in 0..2 {
                pocket
                    .synthesize_text("Ich habe es.", Language::German, "latent-me")
                    .unwrap();
            }
        });
        assert_eq!(*projected.lock().unwrap(), ["german"], "fetched once");
        assert_eq!(log.matches(line).count(), 1, "{log}");
        assert!(log.contains("INFO"), "{log}");
        let german = std::fs::read(dir.join("german.safetensors")).unwrap();
        let german = safetensors::snapshot(&german).unwrap();
        assert_eq!(german.positions, 1 + 4, "BOS, then the 4 latents");
        assert!(
            !dir.join("english_2026-10.safetensors").exists(),
            "English is not spoken"
        );
    }

    #[test]
    fn a_respelling_is_what_pocket_reads() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vocabulary.txt");
        std::fs::write(&file, "README: reed me\nk8s\n").unwrap();
        let (_cache, pocket, _) = pocket(126, vec![2], offline);
        let pocket = pocket.saying(Vocabulary::open(Some(file)));
        assert_eq!(
            pocket.respellings(),
            [("README".to_string(), "reed me".to_string())]
        );
    }

    /// What `run` logs at debug and above. Tracing keeps whether a log
    /// line is wanted for the whole process, so the line the test looks
    /// for is logged by no other test, and that is worked out again once
    /// this subscriber is there.
    pub(super) fn logged(run: impl FnOnce()) -> String {
        #[derive(Clone)]
        struct Sink(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Sink {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                lock(&self.0).extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let sink = Sink(Arc::default());
        let writer = sink.clone();
        crate::keep_every_line();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            tracing::callsite::rebuild_interest_cache();
            run();
        });
        String::from_utf8(lock(&sink.0).clone()).unwrap()
    }

    /// A term said in phonemes is read as written, and the log says so
    /// once each time the file is read, not at every piece.
    #[test]
    fn a_phoneme_form_is_skipped_with_one_debug_line() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vocabulary.txt");
        std::fs::write(&file, "nginx: /ˌɛnʤɪnˈɛks/\nmise: meez\n").unwrap();
        let (_cache, pocket, _) = pocket(126, vec![2], offline);
        let pocket = pocket.saying(Vocabulary::open(Some(file.clone())));
        let line = "the pronunciation of nginx is phonemes, which Pocket cannot say";
        let log = logged(|| {
            for _ in 0..3 {
                assert_eq!(
                    pocket.respellings(),
                    [("mise".to_string(), "meez".to_string())]
                );
            }
        });
        assert_eq!(log.matches(line).count(), 1, "{log}");
        assert!(log.contains("DEBUG"), "{log}");

        // Read again once it changes, and said again.
        std::fs::write(&file, "nginx: /ˈɛnʤɪnɛks/\nmise: meez\nk9s: /keɪ naɪnz/\n").unwrap();
        let log = logged(|| {
            pocket.respellings();
            pocket.respellings();
        });
        assert_eq!(log.matches(line).count(), 1, "{log}");
    }

    #[test]
    fn gaussian_noise_is_standard_and_scaled() {
        let mut rng = Rng::seeded(7);
        let noise = gaussian(&mut rng, 20_000, 0.5);
        let mean = noise.iter().sum::<f32>() / noise.len() as f32;
        let sd =
            (noise.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / noise.len() as f32).sqrt();
        assert!(mean.abs() < 0.02, "{mean}");
        assert!((sd - 0.5).abs() < 0.02, "{sd}");
        assert!(noise.iter().all(|x| x.is_finite()));
        assert_eq!(
            gaussian(&mut Rng::seeded(7), 4, 1.0),
            gaussian(&mut Rng::seeded(7), 4, 1.0)
        );
        assert_ne!(
            gaussian(&mut Rng::seeded(7), 4, 1.0),
            gaussian(&mut Rng::seeded(8), 4, 1.0)
        );
    }

    #[test]
    fn a_seed_draws_the_same_noise_each_time() {
        let (_cache, pocket, _) = pocket(126, vec![4], offline);
        pocket.reseed(7);
        let first = lock(&pocket.rng).next_u64();
        pocket.reseed(7);
        assert_eq!(lock(&pocket.rng).next_u64(), first);
        assert_eq!(first, Rng::seeded(7).next_u64());
    }
}
