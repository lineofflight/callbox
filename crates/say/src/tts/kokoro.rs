//! Kokoro v1.0 through ONNX Runtime. Inputs: `input_ids` i64 `[1, n+2]`
//! with a 0 pad at both ends, `style` f32 `[1, 256]` taken from row n of
//! the voice file, `speed` f32 `[1]` (1.0 is the voice's natural pace). Output
//! `waveform` f32 at 24 kHz.
//!
//! The ONNX session knows nothing of voices, so one session speaks them
//! all: each call picks its voice's style table, read on first use and
//! kept, and the English phonemiser for its accent. Text in another
//! language is phonemised by Charsiu instead (see `multilingual`), and
//! Japanese by its own (see `japanese`).

use super::g2p::Phonemizers;
use super::japanese::Japanese;
use super::multilingual::Multilingual;
use super::normalize::normalize;
use crate::engine::{Pcm, Tts};
use crate::language::Language;
use crate::vocabulary::Vocabulary;
use crate::voices::Voice;
use anyhow::{Context, Result, anyhow, ensure};
use ort::session::Session;
use ort::value::Tensor;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

pub const SAMPLE_RATE: u32 = 24_000;
const VOICE_ROWS: usize = 510;
const STYLE_DIM: usize = 256;
/// A voice that failed to load is not tried again for this long, so a
/// failing download does not hold up every utterance that asks for it.
const RETRY_AFTER: Duration = Duration::from_secs(60);
/// Every utterance peaks here, below full scale to leave the resampler
/// headroom.
const SPEECH_PEAK: f32 = 0.95;
/// A peak below this is silence; scaling it up would only amplify noise.
const SILENCE_PEAK: f32 = 1e-4;

pub struct Vocab {
    map: HashMap<char, i64>,
    space: i64,
}

impl Vocab {
    /// The vocab embedded in the binary: hexgrad/Kokoro-82M `config.json`'s
    /// `vocab` object, unchanged across voices and versions.
    pub fn embedded() -> Result<Self> {
        Self::from_config_json(include_str!("../../assets/kokoro-vocab.json"))
    }

    pub fn from_config_json(json: &str) -> Result<Self> {
        let value: serde_json::Value = serde_json::from_str(json)?;
        let object = value
            .get("vocab")
            .and_then(|v| v.as_object())
            .context("config.json has no vocab object")?;
        let mut map = HashMap::new();
        for (key, id) in object {
            let mut chars = key.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                map.insert(
                    c,
                    id.as_i64()
                        .with_context(|| format!("vocab id for {key:?}"))?,
                );
            }
        }
        let space = *map.get(&' ').context("vocab has no space token")?;
        Ok(Self { map, space })
    }

    /// Phonemes missing from the vocab are dropped rather than failing the
    /// utterance.
    pub fn encode(&self, phonemes: &str) -> Vec<i64> {
        phonemes
            .chars()
            .filter_map(|c| self.map.get(&c).copied())
            .collect()
    }

    pub fn space(&self) -> i64 {
        self.space
    }

    /// Whether `c` is one of Kokoro's symbols.
    pub fn has(&self, c: char) -> bool {
        self.map.contains_key(&c)
    }
}

/// Split ids into runs of at most `max`, breaking after a space when one is
/// available inside the window.
pub fn chunk_tokens(ids: &[i64], space: i64, max: usize) -> Vec<Vec<i64>> {
    let mut chunks = Vec::new();
    let mut rest = ids;
    while rest.len() > max {
        let cut = rest[..max]
            .iter()
            .rposition(|&t| t == space)
            .map(|p| p + 1)
            .unwrap_or(max);
        chunks.push(rest[..cut].to_vec());
        rest = &rest[cut..];
    }
    if !rest.is_empty() {
        chunks.push(rest.to_vec());
    }
    chunks
}

/// Scale `samples` so the loudest one reaches `target`, as OpenWhisperer's
/// Kokoro does, so each utterance plays at the same level. Silence is left
/// alone.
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

/// Where a voice's table file is, fetching it first if need be. Blocks.
type Fetch = dyn Fn(&Voice) -> Result<PathBuf> + Send + Sync;

enum Slot {
    Ready(Arc<[f32]>),
    Failed { at: Instant, error: String },
}

/// Voice style tables by voice id, each read on first use and kept.
struct Tables {
    fetch: Box<Fetch>,
    slots: Mutex<HashMap<&'static str, Slot>>,
}

impl Tables {
    fn new(fetch: impl Fn(&Voice) -> Result<PathBuf> + Send + Sync + 'static) -> Self {
        Self {
            fetch: Box::new(fetch),
            slots: Mutex::default(),
        }
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<&'static str, Slot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `voice`'s table, fetched and read the first time it is asked for.
    /// A failure is remembered for `RETRY_AFTER`.
    fn get(&self, voice: &Voice) -> Result<Arc<[f32]>> {
        match self.slots().get(voice.id) {
            Some(Slot::Ready(table)) => return Ok(table.clone()),
            Some(Slot::Failed { at, error }) if at.elapsed() < RETRY_AFTER => {
                return Err(anyhow!("{error}"));
            }
            _ => {}
        }
        // Unlocked while fetching, which may download.
        let loaded = (self.fetch)(voice).and_then(|path| read_table(&path));
        let slot = match &loaded {
            Ok(table) => Slot::Ready(table.clone()),
            Err(e) => Slot::Failed {
                at: Instant::now(),
                error: format!("{e:#}"),
            },
        };
        self.slots().insert(voice.id, slot);
        loaded
    }
}

/// A voice file: `VOICE_ROWS` rows of `STYLE_DIM` little-endian f32.
fn read_table(path: &Path) -> Result<Arc<[f32]>> {
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    ensure!(
        bytes.len() == VOICE_ROWS * STYLE_DIM * 4,
        "voice file must be 510 x 256 f32"
    );
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect())
}

pub struct Kokoro {
    session: Mutex<Session>,
    vocab: Vocab,
    tables: Tables,
    phonemizers: Phonemizers,
    multilingual: Multilingual,
    japanese: Japanese,
}

/// Row `n` of the packed voice table (`STYLE_DIM` floats per row). Errors
/// instead of panicking when `n` runs past the table, which otherwise a
/// maximally long chunk (see `max_tokens`) could do.
fn style_row(voice: &[f32], n: usize) -> Result<&[f32]> {
    let rows = voice.len() / STYLE_DIM;
    ensure!(
        n < rows,
        "chunk of {n} tokens exceeds the voice table of {rows} rows"
    );
    Ok(&voice[n * STYLE_DIM..(n + 1) * STYLE_DIM])
}

/// One less than the voice table's row count: the longest chunk whose
/// unpadded token count `n` still has a style row (row `n`) to read.
fn max_tokens(voice: &[f32]) -> usize {
    voice.len() / STYLE_DIM - 1
}

impl Kokoro {
    /// Loads the model at `model`. A voice is read the first time it
    /// speaks, from the file `fetch` gives for it; `prepare` reads it
    /// sooner.
    pub fn load(
        model: &Path,
        fetch: impl Fn(&Voice) -> Result<PathBuf> + Send + Sync + 'static,
    ) -> Result<Self> {
        let vocab = Vocab::embedded()?;

        #[cfg(target_os = "macos")]
        let providers: Vec<ort::ep::ExecutionProviderDispatch> =
            vec![ort::ep::CoreML::default().build()];
        #[cfg(not(target_os = "macos"))]
        let providers: Vec<ort::ep::ExecutionProviderDispatch> = Vec::new();
        // `with_execution_providers` returns `ort::Error<SessionBuilder>` on
        // failure so the builder can be recovered; that type embeds
        // non-Send/Sync ONNX Runtime pointers, so it cannot cross `?` into
        // `anyhow::Error` directly. Render it to a plain message instead.
        let session = Session::builder(&super::environment()?)?
            .with_execution_providers(providers)
            .map_err(|e| anyhow::anyhow!("configure execution providers: {e}"))?
            .commit_from_file(model)
            .with_context(|| format!("load {}", model.display()))?;
        Ok(Self {
            session: Mutex::new(session),
            vocab,
            tables: Tables::new(fetch),
            phonemizers: Phonemizers::default(),
            multilingual: Multilingual::default(),
            japanese: Japanese::default(),
        })
    }

    /// Says the words in `vocabulary` as it says, in every language, and
    /// follows its file as it changes.
    pub fn saying(mut self, vocabulary: Vocabulary) -> Self {
        self.phonemizers = Phonemizers::saying(vocabulary);
        self
    }

    fn run_chunk(&self, ids: &[i64], voice: &[f32], speed: f32) -> Result<Vec<f32>> {
        let n = ids.len();
        let style = style_row(voice, n)?.to_vec();
        let mut padded = Vec::with_capacity(n + 2);
        padded.push(0);
        padded.extend_from_slice(ids);
        padded.push(0);
        let input_ids = Tensor::from_array(([1usize, n + 2], padded))?;
        let style = Tensor::from_array(([1usize, STYLE_DIM], style))?;
        let speed = Tensor::from_array(([1usize], vec![speed]))?;
        let mut session = self.session.lock().unwrap();
        let outputs = session
            .run(ort::inputs!["input_ids" => input_ids, "style" => style, "speed" => speed])?;
        let (_shape, audio) = outputs["waveform"].try_extract_tensor::<f32>()?;
        let mut audio = audio.to_vec();
        let non_finite = audio.iter().filter(|s| !s.is_finite()).count();
        if non_finite > 0 {
            tracing::warn!(
                "kokoro emitted {non_finite} non-finite sample(s) out of {}; replacing with silence",
                audio.len()
            );
        }
        for s in &mut audio {
            if !s.is_finite() {
                *s = 0.0;
            }
            *s = s.clamp(-1.0, 1.0);
        }
        Ok(audio)
    }

    /// Speaks `ids` in the voice whose style table is `table`.
    fn speak(&self, ids: &[i64], table: &[f32], speed: f64) -> Result<Pcm> {
        let mut samples = Vec::new();
        for chunk in chunk_tokens(ids, self.vocab.space(), max_tokens(table)) {
            samples.extend(self.run_chunk(&chunk, table, speed as f32)?);
        }
        normalize_peak(&mut samples, SPEECH_PEAK);
        Ok(Pcm {
            samples,
            rate: SAMPLE_RATE,
        })
    }

    /// Speaks `phonemes`, already in Kokoro's alphabet, as `synthesize`
    /// speaks text.
    pub fn synthesize_phonemes(&self, phonemes: &str, voice: &Voice, speed: f64) -> Result<Pcm> {
        let table = self.tables.get(voice)?;
        let ids = self.vocab.encode(phonemes);
        ensure!(!ids.is_empty(), "nothing to speak in {phonemes:?}");
        self.speak(&ids, &table, speed)
    }

    /// The phonemiser Japanese is read with, to `prepare` its dictionary
    /// before Japanese is first spoken.
    pub fn japanese(&self) -> &Japanese {
        &self.japanese
    }
}

impl Tts for Kokoro {
    /// Reads `voice`'s table, fetching it first if need be, and builds the
    /// phonemiser for its accent.
    fn prepare(&self, voice: &Voice) -> Result<()> {
        self.tables.get(voice)?;
        self.phonemizers.get(voice.accent());
        Ok(())
    }

    fn synthesize(&self, text: &str, voice: &Voice, speed: f64) -> Result<Pcm> {
        let table = self.tables.get(voice)?;
        let phonemes = self
            .phonemizers
            .get(voice.accent())
            .phonemize(&normalize(text))?;
        let ids = self.vocab.encode(&phonemes);
        ensure!(!ids.is_empty(), "nothing to speak in {text:?}");
        self.speak(&ids, &table, speed)
    }

    /// English as `synthesize` speaks it; another language phonemised by
    /// Charsiu, its numbers read in that language; Japanese read with its
    /// dictionary, its Latin-script words in the voice's English, and
    /// without it, kanji left out, until the dictionary has loaded.
    fn synthesize_in(
        &self,
        text: &str,
        language: Language,
        voice: &Voice,
        speed: f64,
    ) -> Result<Pcm> {
        if language == Language::English {
            return self.synthesize(text, voice, speed);
        }
        let phonemes = if language == Language::Japanese {
            let english = self.phonemizers.get(voice.accent());
            self.japanese.phonemize(text, &english)?
        } else {
            let american = self.phonemizers.american();
            self.multilingual
                .phonemize_with(language, text, american.as_deref())
        };
        self.synthesize_phonemes(&phonemes, voice, speed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VOCAB_JSON: &str = r#"{"vocab": {" ": 16, "a": 43, "b": 44, "ə": 156}}"#;

    #[test]
    fn vocab_parses_and_drops_unknown_phonemes() {
        let v = Vocab::from_config_json(VOCAB_JSON).unwrap();
        assert_eq!(v.space(), 16);
        assert_eq!(v.encode("ab ə?"), vec![43, 44, 16, 156]);
        assert!(Vocab::from_config_json(r#"{"other": {}}"#).is_err());
    }

    #[test]
    fn chunks_break_at_spaces_and_never_exceed_max() {
        let ids: Vec<i64> = vec![1, 2, 16, 3, 4, 5, 16, 6];
        assert_eq!(chunk_tokens(&ids, 16, 100), vec![ids.clone()]);
        assert_eq!(
            chunk_tokens(&ids, 16, 4),
            vec![vec![1, 2, 16], vec![3, 4, 5, 16], vec![6]]
        );
        assert_eq!(
            chunk_tokens(&[7, 8, 9], 16, 2),
            vec![vec![7, 8], vec![9]],
            "no space: hard cut"
        );
        assert!(chunk_tokens(&[], 16, 4).is_empty());
    }

    #[test]
    fn style_row_stays_inside_a_small_voice_table() {
        let rows = 4;
        let voice = vec![0.0f32; rows * STYLE_DIM];
        assert!(
            style_row(&voice, rows - 1).is_ok(),
            "the last valid row must succeed"
        );
        assert!(
            style_row(&voice, rows).is_err(),
            "one past the table must error, not panic"
        );
    }

    #[test]
    fn chunk_tokens_at_voice_table_boundary_loses_nothing() {
        let ids: Vec<i64> = vec![7; 1200];
        let chunks = chunk_tokens(&ids, 16, 509);
        let lens: Vec<usize> = chunks.iter().map(|c| c.len()).collect();
        assert_eq!(lens, vec![509, 509, 182]);
        assert_eq!(
            chunks.iter().map(|c| c.len()).sum::<usize>(),
            ids.len(),
            "no tokens dropped"
        );
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |peak, s| peak.max(s.abs()))
    }

    #[test]
    fn quiet_speech_is_raised_to_the_peak_with_its_shape_kept() {
        let before: Vec<f32> = (0..480).map(|i| (i as f32 * 0.1).sin() * 0.1).collect();
        let mut after = before.clone();
        normalize_peak(&mut after, SPEECH_PEAK);
        assert!((peak(&after) - SPEECH_PEAK).abs() < 1e-6);
        let gain = SPEECH_PEAK / peak(&before);
        for (a, b) in after.iter().zip(&before) {
            assert!((a - b * gain).abs() < 1e-6, "shape kept");
        }
    }

    #[test]
    fn loud_speech_is_lowered_to_the_peak() {
        let mut samples = vec![0.2, -1.0, 0.8, 1.0];
        normalize_peak(&mut samples, SPEECH_PEAK);
        for (got, want) in samples.iter().zip([0.19, -0.95, 0.76, 0.95]) {
            assert!((got - want).abs() < 1e-6, "{samples:?}");
        }
    }

    #[test]
    fn silence_and_empty_input_are_left_alone() {
        for quiet in [vec![0.0; 100], vec![5e-5, -9e-5, 0.0]] {
            let mut samples = quiet.clone();
            normalize_peak(&mut samples, SPEECH_PEAK);
            assert_eq!(samples, quiet);
        }
        normalize_peak(&mut [], SPEECH_PEAK);
    }

    fn voice(id: &str) -> &'static Voice {
        crate::voices::find(id).unwrap()
    }

    /// A voice file of the right size whose every value is `fill`.
    fn table_file(dir: &Path, id: &str, fill: f32) -> PathBuf {
        let path = dir.join(format!("{id}.bin"));
        let bytes: Vec<u8> = std::iter::repeat_n(fill.to_le_bytes(), VOICE_ROWS * STYLE_DIM)
            .flatten()
            .collect();
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn each_voice_table_is_fetched_once_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let fetched = Arc::new(Mutex::new(Vec::new()));
        let tables = {
            let (dir, fetched) = (dir.path().to_path_buf(), fetched.clone());
            Tables::new(move |voice| {
                fetched.lock().unwrap().push(voice.id);
                let fill = if voice.id == "af_heart" { 1.0 } else { 2.0 };
                Ok(table_file(&dir, voice.id, fill))
            })
        };
        let heart = tables.get(voice("af_heart")).unwrap();
        assert_eq!(heart.len(), VOICE_ROWS * STYLE_DIM);
        assert_eq!(style_row(&heart, 0).unwrap()[0], 1.0);
        assert_eq!(max_tokens(&heart), VOICE_ROWS - 1);
        let emma = tables.get(voice("bf_emma")).unwrap();
        assert_eq!(style_row(&emma, 509).unwrap()[255], 2.0);
        assert!(Arc::ptr_eq(&tables.get(voice("af_heart")).unwrap(), &heart));
        assert_eq!(*fetched.lock().unwrap(), ["af_heart", "bf_emma"]);
    }

    #[test]
    fn a_voice_that_fails_is_not_fetched_again_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let fetches = Arc::new(Mutex::new(0));
        let tables = {
            let (dir, fetches) = (dir.path().to_path_buf(), fetches.clone());
            Tables::new(move |voice| {
                *fetches.lock().unwrap() += 1;
                match voice.id {
                    "af_sky" => anyhow::bail!("download failed"),
                    // Truncated: the size check rejects it.
                    _ => {
                        let path = dir.join("short.bin");
                        std::fs::write(&path, [0u8; 16]).unwrap();
                        Ok(path)
                    }
                }
            })
        };
        for _ in 0..2 {
            let e = tables.get(voice("af_sky")).unwrap_err();
            assert_eq!(e.to_string(), "download failed");
        }
        let e = tables.get(voice("af_nova")).unwrap_err();
        assert!(e.to_string().contains("510 x 256"), "{e}");
        assert_eq!(*fetches.lock().unwrap(), 2, "one fetch per voice");
    }

    fn load() -> Kokoro {
        Kokoro::load(
            &crate::models::path("kokoro").unwrap(),
            crate::models::voice_path,
        )
        .unwrap()
    }

    fn assert_spoken(pcm: &Pcm) {
        assert_eq!(pcm.rate, SAMPLE_RATE);
        assert!(
            pcm.duration_secs() > 0.8 && pcm.duration_secs() < 6.0,
            "{}",
            pcm.duration_secs()
        );
        assert!(pcm.rms() > 0.01, "silent output");
        assert!(
            (peak(&pcm.samples) - SPEECH_PEAK).abs() < 1e-4,
            "peak-normalised"
        );
    }

    #[test]
    #[ignore = "needs downloaded models"]
    fn synthesizes_bf_emma() {
        let k = load();
        let pcm = k.synthesize("Hello there. This is a test.", voice("bf_emma"), 1.0);
        assert_spoken(&pcm.unwrap());
    }

    #[test]
    #[ignore = "needs downloaded models and the af_heart voice"]
    fn one_session_speaks_two_voices_at_their_own_speeds() {
        let k = load();
        let text = "Hello there. This is a test of an American voice.";
        let heart = voice("af_heart");
        let normal = k.synthesize(text, heart, 1.0).unwrap();
        assert_spoken(&normal);
        let emma = k.synthesize(text, voice("bf_emma"), 1.0).unwrap();
        assert_spoken(&emma);
        assert_ne!(emma.samples, normal.samples, "a different voice");
        let fast = k.synthesize(text, heart, 1.5).unwrap();
        assert_spoken(&fast);
        assert!(
            fast.duration_secs() < normal.duration_secs() * 0.85,
            "speed 1.5 took {} s against {} s",
            fast.duration_secs(),
            normal.duration_secs()
        );
    }

    #[test]
    #[ignore = "needs downloaded models and the ff_siwis and af_heart voices"]
    fn a_french_voice_speaks_english() {
        let siwis = voice("ff_siwis");
        let path = crate::models::voice_path(siwis).unwrap();
        crate::models::verify(&path, siwis.sha256, siwis.bytes).unwrap();
        let k = load();
        let text = "Hello there. This is a test of a French voice.";
        let french = k.synthesize(text, siwis, 1.0).unwrap();
        assert_spoken(&french);
        // The same American English phonemes in another voice's style.
        let american = k.synthesize(text, voice("af_heart"), 1.0).unwrap();
        assert_ne!(french.samples, american.samples, "a different voice");
    }

    #[test]
    #[ignore = "needs downloaded models and the ef_dora voice"]
    fn speaks_the_vocabularys_words_as_its_file_says_now() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(crate::vocabulary::FILE);
        let k = load().saying(Vocabulary::open(Some(file.clone())));
        let emma = voice("bf_emma");
        let guess = k.synthesize("Adweek", emma, 1.0).unwrap();

        // misaki ends each word with a space.
        std::fs::write(&file, "Adweek: /ˈadwiːk/\n").unwrap();
        let given = k.synthesize_phonemes("ˈadwiːk ", emma, 1.0).unwrap();
        assert_ne!(given.samples, guess.samples);
        let said = k.synthesize("Adweek", emma, 1.0).unwrap();
        assert_eq!(said.samples, given.samples, "the file's phonemes");

        // In another language's speech too.
        let dora = voice("ef_dora");
        let spanish = Language::Spanish;
        let given = k.synthesize_phonemes("ˈadwiːk", dora, 1.0).unwrap();
        let said = k.synthesize_in("Adweek", spanish, dora, 1.0).unwrap();
        assert_eq!(said.samples, given.samples, "the file's phonemes");

        std::fs::remove_file(&file).unwrap();
        let said = k.synthesize("Adweek", emma, 1.0).unwrap();
        assert_eq!(said.samples, guess.samples, "the guess again");
    }

    #[test]
    #[ignore = "needs downloaded models"]
    fn synthesizes_awkward_phrases() {
        let k = load();
        for text in ["Testing psst.", "psst, over here: v2.1 at 97.5%"] {
            let pcm = k.synthesize(text, voice("bf_emma"), 1.0).unwrap();
            assert!(
                pcm.samples.iter().all(|s| s.is_finite()),
                "{text:?} produced non-finite samples"
            );
            assert!(
                pcm.duration_secs() > 0.3 && pcm.duration_secs() < 8.0,
                "{text:?}: {}",
                pcm.duration_secs()
            );
        }
    }
}
