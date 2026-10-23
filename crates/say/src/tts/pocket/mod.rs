//! Pocket TTS, Kyutai's 100M text-to-speech model, as say speaks
//! through it: one pack a language (see `packs`), each its own model and
//! tokenizer, and a voice a state the model is put in before it reads.
//!
//! A piece of text is made plain and cut into chunks (see `text`); each
//! chunk's tokens are looked up in the pack's embedding table, and the
//! backend's session takes the voice and those embeddings into a fresh KV
//! cache. Then a frame of 80 ms at a time: the transformer steps on the
//! last latent, the BOS latent first, and says whether it is done; the
//! flow turns its output and some noise into the next latent; Mimi decodes
//! that into audio. A few frames more once it is done, and the chunk ends.
//! FluidAudio's `PocketTtsSynthesizer` (Apache-2.0) is the port this
//! follows; `coreml` is the backend on a Mac.

#[cfg(target_os = "macos")]
pub mod coreml;
pub mod files;
pub mod packs;
pub mod safetensors;
pub mod text;
pub mod tokenizer;

use crate::engine::Pcm;
use crate::language::Language;
use crate::models::ModelFile;
use crate::vocabulary::{Pronunciation, Vocabulary};
use anyhow::{Context, Result, anyhow, bail, ensure};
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
/// the root of this.
pub const TEMPERATURE: f32 = 0.7;
/// Frames a second, for the budget of a chunk: a second a word, and 2.
const FRAMES_PER_SECOND: f32 = 12.5;
/// A pack that could not be fetched is not tried again for this long.
const RETRY_AFTER: Duration = Duration::from_secs(600);
/// Nor a voice, for this long.
const VOICE_RETRY_AFTER: Duration = Duration::from_secs(60);
/// Every piece peaks here, below full scale to leave the resampler
/// headroom, as Kokoro's did.
const SPEECH_PEAK: f32 = 0.95;
/// A peak below this is silence; scaling it up would only amplify noise.
const SILENCE_PEAK: f32 = 1e-4;

/// A voice's K and V rows per layer, `positions` of them, `DIM` wide:
/// what the model holds once it has heard the voice.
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
    /// A session whose KV cache holds `voice`, then `text`'s embeddings,
    /// rows of `DIM`, and whose Mimi starts afresh.
    fn session(&self, voice: &Snapshot, text: &[f32]) -> Result<Box<dyn Session + '_>>;
    /// The transformer's layers, which a voice's state must match.
    fn layers(&self) -> usize;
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

enum Slot<T> {
    Ready(T),
    /// Being fetched, on a thread of its own.
    Fetching,
    /// Failed then; tried again after a while.
    Failed(Instant, String),
}

/// A language's pack, loaded.
struct Pack {
    backend: Box<dyn Backend>,
    tokenizer: Tokenizer,
    /// Each token's embedding, rows of `DIM`.
    table: Vec<f32>,
    /// The latent the first step reads.
    bos: Vec<f32>,
    voices: Mutex<HashMap<String, Slot<Arc<Snapshot>>>>,
}

/// What a fetch on a thread of its own shares with `Pocket`.
struct Shared {
    cache: PathBuf,
    fetch: Box<Fetch>,
    loader: Box<Loader>,
    packs: Mutex<HashMap<Language, Slot<Arc<Pack>>>>,
}

/// say's engine: Pocket TTS, a pack a language, English loaded up front and
/// the others fetched the first time they are spoken.
pub struct Pocket {
    shared: Arc<Shared>,
    engine: &'static str,
    vocabulary: Vocabulary,
    temperature: f32,
    rng: Mutex<Rng>,
}

/// `count` little-endian f32 from the file at `path`, or as many as there
/// are when `count` is None.
fn floats(path: &Path, count: Option<usize>) -> Result<Vec<f32>> {
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    ensure!(
        count.is_none_or(|n| bytes.len() == 4 * n),
        "{} is {} bytes, not {} floats",
        path.display(),
        bytes.len(),
        count.unwrap_or_default()
    );
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect())
}

impl Shared {
    /// `language`'s pack, from the cache, through `loader`.
    fn load(&self, language: Language) -> Result<Pack> {
        let dir = packs::dir(&self.cache, language)
            .with_context(|| format!("Pocket does not speak {}", language.name()))?;
        let started = Instant::now();
        let constants = dir.join("constants_bin");
        let tokenizer = Tokenizer::from_model(&std::fs::read(constants.join("tokenizer.model"))?)?;
        let table = floats(&constants.join("text_embed_table.bin"), None)?;
        ensure!(
            !table.is_empty() && table.len() % DIM == 0,
            "the {} embedding table is not rows of {DIM}",
            language.name()
        );
        let bos = floats(&constants.join("bos_emb.bin"), Some(LATENT))?;
        let backend = (self.loader)(&dir)?;
        tracing::info!(
            "Pocket's {} pack loaded in {:.2} s",
            language.name(),
            started.elapsed().as_secs_f32()
        );
        Ok(Pack {
            backend,
            tokenizer,
            table,
            bos,
            voices: Mutex::default(),
        })
    }
}

impl Pocket {
    /// Loads English from `cache` through Core ML, failing if it is not
    /// there. Another language's pack, and a voice not in the cache, are
    /// fetched with `fetch` the first time they are spoken.
    pub fn load(
        cache: &Path,
        fetch: impl Fn(&[ModelFile]) -> Result<()> + Send + Sync + 'static,
    ) -> Result<Pocket> {
        #[cfg(target_os = "macos")]
        return Self::with_loader(cache, fetch, "Core ML", |dir| {
            Ok(Box::new(coreml::CoreMl::load(dir)?) as Box<dyn Backend>)
        });
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (cache, fetch);
            bail!("Pocket speaks through Core ML alone so far")
        }
    }

    /// As `load`, each pack's backend loaded by `loader` from the pack's
    /// directory, and `engine` what the backend is called.
    pub fn with_loader(
        cache: &Path,
        fetch: impl Fn(&[ModelFile]) -> Result<()> + Send + Sync + 'static,
        engine: &'static str,
        loader: impl Fn(&Path) -> Result<Box<dyn Backend>> + Send + Sync + 'static,
    ) -> Result<Pocket> {
        ensure!(
            packs::all_in(cache, &packs::pack(Language::English)),
            "Pocket's English pack is not whole in {}; run `voice models say --fetch`",
            cache.join(packs::DIR).display()
        );
        let shared = Shared {
            cache: cache.to_path_buf(),
            fetch: Box::new(fetch),
            loader: Box::new(loader),
            packs: Mutex::default(),
        };
        let english = shared.load(Language::English)?;
        lock(&shared.packs).insert(Language::English, Slot::Ready(Arc::new(english)));
        Ok(Pocket {
            shared: Arc::new(shared),
            engine,
            vocabulary: Vocabulary::default(),
            temperature: TEMPERATURE,
            rng: Mutex::new(Rng::from_clock()),
        })
    }

    /// Reads the terms in `vocabulary` as it respells them, and follows
    /// its file as it changes.
    pub fn saying(mut self, vocabulary: Vocabulary) -> Self {
        self.vocabulary = vocabulary;
        self
    }

    /// Draws latents at `temperature`, not `TEMPERATURE`: for measuring.
    pub fn at_temperature(mut self, temperature: f32) -> Self {
        self.temperature = temperature;
        self
    }

    /// What speaks: "Core ML".
    pub fn engine(&self) -> &'static str {
        self.engine
    }

    /// The languages whose packs are loaded, in `Language::ALL` order.
    pub fn loaded(&self) -> Vec<Language> {
        let packs = lock(&self.shared.packs);
        Language::ALL
            .into_iter()
            .filter(|l| matches!(packs.get(l), Some(Slot::Ready(_))))
            .collect()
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
    /// spoken. A fetch that failed is tried again after `RETRY_AFTER`.
    fn pack(&self, language: Language, voice: &str) -> Result<Arc<Pack>> {
        ensure!(
            language.pack().is_some(),
            "Pocket does not speak {}",
            language.name()
        );
        let name = language.name();
        {
            let mut packs = lock(&self.shared.packs);
            match packs.get(&language) {
                Some(Slot::Ready(pack)) => return Ok(pack.clone()),
                Some(Slot::Fetching) => bail!("the {name} pack is being fetched"),
                Some(Slot::Failed(at, e)) if at.elapsed() < RETRY_AFTER => {
                    bail!("the {name} pack could not be fetched: {e}")
                }
                _ => {}
            }
            if !packs::all_in(&self.shared.cache, &packs::pack(language)) {
                let mut files = packs::pack(language);
                files.push(packs::voice_file(language, voice)?);
                packs.insert(language, Slot::Fetching);
                self.fetch_in_background(language, files);
                bail!("the {name} pack is being fetched");
            }
        }
        // In the cache already: loaded here, unlocked, as it takes a while.
        let pack = Arc::new(self.shared.load(language)?);
        lock(&self.shared.packs).insert(language, Slot::Ready(pack.clone()));
        Ok(pack)
    }

    fn fetch_in_background(&self, language: Language, files: Vec<ModelFile>) {
        let shared = self.shared.clone();
        let name = language.name();
        tracing::info!("fetching Pocket's {name} pack");
        let spawned = std::thread::Builder::new()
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
                        tracing::warn!("Pocket's {name} pack could not be fetched: {e:#}");
                        Slot::Failed(Instant::now(), format!("{e:#}"))
                    }
                };
                lock(&shared.packs).insert(language, slot);
            });
        if let Err(e) = spawned {
            lock(&self.shared.packs).insert(language, Slot::Failed(Instant::now(), e.to_string()));
        }
    }

    /// `voice`'s state for `pack`, read the first time it is asked for and
    /// fetched first if it is not in the cache. A failure is remembered
    /// for `VOICE_RETRY_AFTER`.
    fn voice(&self, pack: &Pack, language: Language, voice: &str) -> Result<Arc<Snapshot>> {
        match lock(&pack.voices).get(voice) {
            Some(Slot::Ready(snapshot)) => return Ok(snapshot.clone()),
            Some(Slot::Failed(at, e)) if at.elapsed() < VOICE_RETRY_AFTER => bail!("{e}"),
            _ => {}
        }
        let read = (|| {
            let file = packs::voice_file(language, voice)?;
            let path = self.shared.cache.join(file.file.as_ref());
            if !path.is_file() {
                (self.shared.fetch)(std::slice::from_ref(&file))?;
            }
            let bytes = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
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
        })();
        let slot = match &read {
            Ok(snapshot) => Slot::Ready(snapshot.clone()),
            Err(e) => Slot::Failed(Instant::now(), format!("{e:#}")),
        };
        lock(&pack.voices).insert(voice.to_string(), slot);
        read
    }

    /// The vocabulary's respellings, as of now; a term said in phonemes is
    /// left to be read as written.
    fn respellings(&self) -> Vec<(String, String)> {
        self.vocabulary
            .pronunciations()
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
        let prepared = text::prepare(text, language, &self.respellings());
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
            let ids = pack.tokenizer.encode(&chunk.text);
            samples.extend(self.generate(&pack, &snapshot, &ids, words, after)?);
        }
        for s in &mut samples {
            if !s.is_finite() {
                *s = 0.0;
            }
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
        let rows = pack.table.len() / DIM;
        let embeddings: Vec<f32> = ids
            .iter()
            .flat_map(|&id| {
                let row = (id as usize).min(rows - 1);
                pack.table[row * DIM..(row + 1) * DIM].iter().copied()
            })
            .collect();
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
        let mut latent = pack.bos.clone();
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
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A backend of one layer whose transformer says it is done at the
    /// steps of `eos`, and whose Mimi makes frames of 0.5.
    struct Fake {
        eos: Vec<usize>,
        frames: Arc<AtomicUsize>,
    }

    struct FakeSession<'a> {
        fake: &'a Fake,
        step: usize,
        position: usize,
    }

    impl Backend for Fake {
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

    /// Writes `language`'s pack into `cache`: every pinned file there, the
    /// models empty, a tokenizer of `WORDS`, a table of their embeddings, a
    /// BOS latent and a voice, `charles`, of `positions`.
    fn write_pack(cache: &Path, language: Language, positions: usize) {
        for file in packs::required(language, "charles").unwrap() {
            let path = cache.join(file.file.as_ref());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"").unwrap();
        }
        let dir = packs::dir(cache, language).unwrap().join("constants_bin");
        let mut pieces = vec![
            (".".to_string(), -1.0, 1),
            ("\u{2581}".to_string(), -5.0, 1),
        ];
        pieces.extend(WORDS.iter().map(|w| (format!("\u{2581}{w}"), -1.0, 1)));
        let pieces: Vec<(&str, f32, u64)> = pieces
            .iter()
            .map(|(p, s, k)| (p.as_str(), *s, *k))
            .collect();
        std::fs::write(dir.join("tokenizer.model"), tokenizer::fake::model(&pieces)).unwrap();
        let table: Vec<u8> = (0..pieces.len() * DIM)
            .flat_map(|i| (i as f32).to_le_bytes())
            .collect();
        std::fs::write(dir.join("text_embed_table.bin"), table).unwrap();
        std::fs::write(dir.join("bos_emb.bin"), [0u8; LATENT * 4]).unwrap();
        std::fs::write(
            dir.join("charles.safetensors"),
            safetensors::fake::voice(1, positions),
        )
        .unwrap();
    }

    /// A Pocket over a cache of its own holding English, its voice of
    /// `positions`, through `Fake`, which ends at the steps of `eos`, and
    /// fetching with `fetch`.
    fn pocket(
        positions: usize,
        eos: Vec<usize>,
        fetch: impl Fn(&[ModelFile]) -> Result<()> + Send + Sync + 'static,
    ) -> (tempfile::TempDir, Pocket, Arc<AtomicUsize>) {
        let cache = tempfile::tempdir().unwrap();
        let (pocket, frames) = pocket_in(cache.path(), positions, eos, fetch);
        (cache, pocket, frames)
    }

    /// As `pocket`, over `cache`.
    fn pocket_in(
        cache: &Path,
        positions: usize,
        eos: Vec<usize>,
        fetch: impl Fn(&[ModelFile]) -> Result<()> + Send + Sync + 'static,
    ) -> (Pocket, Arc<AtomicUsize>) {
        write_pack(cache, Language::English, positions);
        let frames = Arc::new(AtomicUsize::new(0));
        let counted = frames.clone();
        let pocket = Pocket::with_loader(cache, fetch, "a test's", move |_| {
            Ok(Box::new(Fake {
                eos: eos.clone(),
                frames: counted.clone(),
            }) as Box<dyn Backend>)
        })
        .unwrap();
        (pocket, frames)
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
        assert!(
            pcm.samples.len() <= 2 * FRAME,
            "{} samples",
            pcm.samples.len()
        );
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
                .synthesize_text("done", Language::Japanese, "charles")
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
        let (pocket, _) = pocket_in(cache.path(), 126, vec![2], move |_| {
            write_pack(&into, Language::German, 127);
            Ok(())
        });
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

    #[test]
    fn prepare_reads_the_voice_for_every_pack_loaded() {
        let fetched = Arc::new(Mutex::new(Vec::new()));
        let noted = fetched.clone();
        let (cache, pocket, _) = pocket(126, vec![2], move |files| {
            noted
                .lock()
                .unwrap()
                .extend(files.iter().map(|f| f.file.to_string()));
            bail!("offline")
        });
        pocket.prepare_voice("charles").unwrap();
        let alba = packs::voice_file(Language::English, "alba").unwrap();
        assert!(
            pocket.prepare_voice("alba").is_err(),
            "not in the cache, and offline"
        );
        assert_eq!(*fetched.lock().unwrap(), [alba.file.to_string()]);
        std::fs::copy(
            cache.path().join(
                packs::voice_file(Language::English, "charles")
                    .unwrap()
                    .file
                    .as_ref(),
            ),
            cache.path().join(alba.file.as_ref()),
        )
        .unwrap();
        assert!(
            pocket.prepare_voice("alba").is_err(),
            "a failure is remembered"
        );
        assert_eq!(fetched.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_respelling_is_what_pocket_reads() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vocabulary.txt");
        std::fs::write(&file, "README: reed me\nnginx: /ˌɛnʤɪnˈɛks/\n").unwrap();
        let (_cache, pocket, _) = pocket(126, vec![2], offline);
        let pocket = pocket.saying(Vocabulary::open(Some(file)));
        assert_eq!(
            pocket.respellings(),
            [("README".to_string(), "reed me".to_string())],
            "phonemes are not Pocket's"
        );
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
}
