//! Pocket's packs, one per language, in the two conversions say speaks
//! through, each pinned file by file (`files`, `onnx_files` and
//! `lineofflight_files`, by `scripts/pin-models.py`). On a Mac, Core ML:
//! under `v2.1/<pack>/`, the four models and the constants, and a state
//! file per voice; Mimi's initial state at the root, which every pack
//! shares. FluidInference's (`FluidInference/pocket-tts-coreml`, CC BY 4.0)
//! for the languages it converted, of April 2026, and lineofflight's
//! (`lineofflight/pocket-tts-coreml`), converted with FluidInference's
//! recipe, for Kyutai's newer models. Elsewhere, ONNX: under
//! `onnx/<bundle>/`, four graphs, the tokenizer and `bundle.json`;
//! KevinAHM's export (`KevinAHM/pocket-tts-onnx`, CC BY 4.0) of the April
//! models, and lineofflight's (`lineofflight/pocket-tts-onnx`) of the
//! newer ones, through the same exporter.
//!
//! A voice is a state of the model its pack is: the Core ML pack's own
//! file where it has one; else Kyutai's
//! (`kyutai/pocket-tts-without-voice-cloning`) for the models it has states
//! of, the newer ones and English of April 2026; else, for the other April
//! models, which Kyutai has since replaced, FluidInference's. The cache
//! mirrors each repository's paths under its directory, but for a voice
//! from another repository than its pack's, kept as
//! `voices/<pack>/<voice>.safetensors` beside the packs.

use super::{files, lineofflight_files, onnx_files};
use crate::language::Language;
use crate::models::ModelFile;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// A file's pin: `(path, sha256, size)`.
type Pin = (&'static str, &'static str, u64);

/// A repository say fetches files from: at a revision, into a directory
/// of the cache, each file pinned.
struct Source {
    repo: &'static str,
    revision: &'static str,
    dir: &'static str,
    files: &'static [Pin],
}

impl Source {
    /// The pin of the file at `path`, if it is one.
    fn pin(&self, path: &str) -> Option<&'static Pin> {
        self.files.iter().find(|(p, ..)| *p == path)
    }
}

pub const REVISION: &str = "b51c4854305532b182026259092cc53e4b600f49";
/// The Core ML packs' directory in the cache.
pub const DIR: &str = "pocket-tts-coreml";
pub const ONNX_REVISION: &str = "58a6d00cf13d239b6748cb0769f35c580a8f606c";
/// The ONNX bundles' directory in the cache, and their voices'.
pub const ONNX_DIR: &str = "pocket-tts-onnx";
/// The commit the upload of `target/pocket-packs/coreml` makes to
/// lineofflight's Core ML repository, filled in once it is there; until
/// then its files are listed as missing, and fetching one fails.
pub const LINEOFFLIGHT_REVISION: &str = "TODO";
/// lineofflight's Core ML packs' directory in the cache.
pub const LINEOFFLIGHT_DIR: &str = "pocket-tts-coreml-lineofflight";
/// As `LINEOFFLIGHT_REVISION`, for `target/pocket-packs/onnx`.
pub const LINEOFFLIGHT_ONNX_REVISION: &str = "TODO";
/// lineofflight's ONNX bundles' directory in the cache.
pub const LINEOFFLIGHT_ONNX_DIR: &str = "pocket-tts-onnx-lineofflight";

/// FluidInference's Core ML packs.
static COREML: Source = Source {
    repo: "FluidInference/pocket-tts-coreml",
    revision: REVISION,
    dir: DIR,
    files: files::FILES,
};
/// KevinAHM's ONNX bundles.
static ONNX: Source = Source {
    repo: "KevinAHM/pocket-tts-onnx",
    revision: ONNX_REVISION,
    dir: ONNX_DIR,
    files: onnx_files::BUNDLES,
};
/// lineofflight's Core ML packs, of Kyutai's newer models.
static LINEOFFLIGHT: Source = Source {
    repo: "lineofflight/pocket-tts-coreml",
    revision: LINEOFFLIGHT_REVISION,
    dir: LINEOFFLIGHT_DIR,
    files: lineofflight_files::COREML,
};
/// lineofflight's ONNX bundles, of the same models.
static LINEOFFLIGHT_ONNX: Source = Source {
    repo: "lineofflight/pocket-tts-onnx",
    revision: LINEOFFLIGHT_ONNX_REVISION,
    dir: LINEOFFLIGHT_ONNX_DIR,
    files: lineofflight_files::ONNX,
};
/// Kyutai's states of the voices, a set for each model it has them for.
/// Kept beside the pack that reads them, not under a directory of its own.
static KYUTAI: Source = Source {
    repo: "kyutai/pocket-tts-without-voice-cloning",
    revision: "a7056f505a4a8ca72d8b5fb1440071d6f1a35739",
    dir: "",
    files: onnx_files::VOICES,
};

/// A language's pack in one format: its repository and its directory
/// there, and the model of Kyutai's it is, whose states of the voices are
/// Kyutai's, if Kyutai still has states for it.
struct Pack {
    source: &'static Source,
    dir: &'static str,
    kyutai: Option<&'static str>,
}

/// A model of April 2026: FluidInference's Core ML pack `dir` and
/// KevinAHM's bundle of it, with FluidInference's states of the voices, as
/// Kyutai has replaced it.
const fn april(dir: &'static str) -> (Pack, Pack) {
    (
        Pack {
            source: &COREML,
            dir,
            kyutai: None,
        },
        Pack {
            source: &ONNX,
            dir,
            kyutai: None,
        },
    )
}

/// One of Kyutai's newer models, `dir` in its repository: lineofflight's
/// pack and bundle of it, with Kyutai's states of the voices.
const fn lineofflight(dir: &'static str) -> (Pack, Pack) {
    (
        Pack {
            source: &LINEOFFLIGHT,
            dir,
            kyutai: Some(dir),
        },
        Pack {
            source: &LINEOFFLIGHT_ONNX,
            dir,
            kyutai: Some(dir),
        },
    )
}

/// The pack each language is spoken from, on Core ML and on ONNX: the one
/// table to change to speak a language from another. English is Kyutai's
/// 2026-10 model and French its 6-layer one, which hold the round trip as
/// well as the April packs did, French at half the 24-layer model's cost.
/// The April English and 24-layer French stay pinned, to go back to:
/// English's Core ML pack `english` and ONNX bundle `english_2026-04`, its
/// voices Kyutai's too, as Kyutai kept that model; French `april("french_24l")`.
static PACKS: [(Language, (Pack, Pack)); 7] = [
    (Language::English, lineofflight("english_2026-10")),
    (Language::French, lineofflight("french")),
    (Language::German, april("german")),
    (Language::Spanish, april("spanish")),
    (Language::Portuguese, april("portuguese")),
    (Language::Italian, april("italian")),
    (Language::Dutch, lineofflight("dutch")),
];

/// A Core ML pack's models, in the order a frame runs them: the text into
/// the KV cache, the transformer a step, the flow to a latent, Mimi to
/// audio.
pub const MODELS: [&str; 4] = [
    "cond_prefill_ane.mlmodelc",
    "flowlm_step_ane.mlmodelc",
    "flow_decoder_fused.mlmodelc",
    "mimi_decoder.mlmodelc",
];
/// A Core ML pack's constants, in its `constants_bin`.
const CONSTANTS: [&str; 3] = ["tokenizer.model", "text_embed_table.bin", "bos_emb.bin"];
/// Mimi's initial state, a file a tensor; one that is missing is zeros.
pub const MIMI_STATE: &str = "constants_bin/mimi_init_state";
/// An ONNX bundle's graphs, in the order a frame runs them: the text's
/// embeddings, the transformer, the flow, Mimi. The transformer's is the
/// int8 one, as FluidInference's measurements advise: the flow's int8 is
/// risky, and Mimi gains nothing worth a second file.
pub const GRAPHS: [&str; 4] = [
    "text_conditioner.onnx",
    "flow_lm_main_int8.onnx",
    "flow_lm_flow.onnx",
    "mimi_decoder.onnx",
];
/// An ONNX bundle's manifest: the shape of each graph's state.
pub const MANIFEST: &str = "bundle.json";

/// Which conversion of Pocket a pack is: what speaks it, and so its files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Through Core ML: FluidInference's packs, and lineofflight's.
    CoreMl,
    /// Through ONNX Runtime: KevinAHM's bundles, and lineofflight's.
    Onnx,
}

/// What this system speaks through: Core ML on a Mac, ONNX elsewhere.
pub const HERE: Format = if cfg!(target_os = "macos") {
    Format::CoreMl
} else {
    Format::Onnx
};

impl Format {
    /// What runs it, as the log names it.
    pub fn engine(self) -> &'static str {
        match self {
            Format::CoreMl => "Core ML",
            Format::Onnx => "ONNX Runtime",
        }
    }

    /// `language`'s pack in this format, if Pocket speaks it.
    fn pack_of(self, language: Language) -> Option<&'static Pack> {
        let (_, (coreml, onnx)) = PACKS.iter().find(|(l, _)| *l == language)?;
        Some(match self {
            Format::CoreMl => coreml,
            Format::Onnx => onnx,
        })
    }

    /// `pack`'s directory in its repository.
    fn path(self, pack: &Pack) -> String {
        match self {
            Format::CoreMl => format!("v2.1/{}", pack.dir),
            Format::Onnx => format!("onnx/{}", pack.dir),
        }
    }

    /// Where `language`'s pack is under `cache`, if Pocket speaks it.
    pub fn dir(self, cache: &Path, language: Language) -> Option<PathBuf> {
        let pack = self.pack_of(language)?;
        Some(cache.join(pack.source.dir).join(self.path(pack)))
    }

    /// Where a pack keeps its tokenizer, in its directory.
    pub fn tokenizer(self) -> &'static str {
        match self {
            Format::CoreMl => "constants_bin/tokenizer.model",
            Format::Onnx => "tokenizer.model",
        }
    }

    /// Every file of `language`'s pack but its voices: on Core ML its
    /// models and constants, and Mimi's initial state; on ONNX its graphs,
    /// tokenizer and manifest. None for a language without one.
    pub fn pack(self, language: Language) -> Vec<ModelFile> {
        let Some(pack) = self.pack_of(language) else {
            return Vec::new();
        };
        let root = format!("{}/", self.path(pack));
        let source = pack.source;
        source
            .files
            .iter()
            .filter(|(path, ..)| {
                let rest = path.strip_prefix(&root);
                match self {
                    Format::CoreMl => {
                        path.starts_with(&format!("{MIMI_STATE}/"))
                            || rest.is_some_and(|rest| {
                                MODELS.iter().any(|m| rest.starts_with(&format!("{m}/")))
                                    || CONSTANTS
                                        .iter()
                                        .any(|c| rest == format!("constants_bin/{c}"))
                            })
                    }
                    Format::Onnx => rest.is_some_and(|rest| {
                        GRAPHS.contains(&rest) || rest == MANIFEST || rest == self.tokenizer()
                    }),
                }
            })
            .map(|row| {
                file(
                    source,
                    shown(language),
                    row,
                    &format!("{}/{}", source.dir, row.0),
                )
            })
            .collect()
    }

    /// `voice`'s state for `language`'s pack, if one is pinned: the Core ML
    /// pack's own, else Kyutai's for its model, else FluidInference's for
    /// an April model.
    pub fn voice_file(self, language: Language, voice: &str) -> Result<ModelFile> {
        let found = self.pack_of(language).and_then(|pack| {
            let theirs = format!("v2.1/{}/constants_bin/{voice}.safetensors", pack.dir);
            if self == Format::CoreMl
                && let Some(row) = pack.source.pin(&theirs)
            {
                let cached = format!("{}/{theirs}", pack.source.dir);
                return Some(file(pack.source, "voice", row, &cached));
            }
            let (source, path) = match pack.kyutai {
                Some(model) => (
                    &KYUTAI,
                    format!("languages/{model}/embeddings/{voice}.safetensors"),
                ),
                None => (&COREML, theirs),
            };
            let row = source.pin(&path)?;
            let cached = format!(
                "{}/voices/{}/{voice}.safetensors",
                pack.source.dir, pack.dir
            );
            Some(file(source, "voice", row, &cached))
        });
        found.with_context(|| format!("{voice} is not a voice of the {} pack", language.name()))
    }

    /// Every file say needs to speak `language` in `voice`.
    pub fn required(self, language: Language, voice: &str) -> Result<Vec<ModelFile>> {
        let mut files = self.pack(language);
        files.push(self.voice_file(language, voice)?);
        Ok(files)
    }
}

/// The name `voice models` and the Status tab show a pack by.
fn shown(language: Language) -> &'static str {
    match language {
        Language::English => "Pocket TTS, English",
        Language::French => "Pocket TTS, French",
        Language::German => "Pocket TTS, German",
        Language::Spanish => "Pocket TTS, Spanish",
        Language::Portuguese => "Pocket TTS, Portuguese",
        Language::Italian => "Pocket TTS, Italian",
        Language::Dutch => "Pocket TTS, Dutch",
        Language::Hindi | Language::Japanese => "Pocket TTS",
    }
}

/// The pinned file `path` of `source`, cached at `cached`.
fn file(
    source: &Source,
    name: &'static str,
    &(path, sha256, size): &Pin,
    cached: &str,
) -> ModelFile {
    ModelFile {
        name,
        file: cached.to_string().into(),
        url: format!(
            "https://huggingface.co/{}/resolve/{}/{path}",
            source.repo, source.revision
        )
        .into(),
        sha256,
        min_bytes: size,
    }
}

/// Where `language`'s pack is under `cache` on this system, if Pocket
/// speaks it.
pub fn dir(cache: &Path, language: Language) -> Option<PathBuf> {
    HERE.dir(cache, language)
}

/// Every file of `language`'s pack on this system but its voices.
pub fn pack(language: Language) -> Vec<ModelFile> {
    HERE.pack(language)
}

/// `voice`'s state for `language`'s pack on this system, if it is pinned.
pub fn voice_file(language: Language, voice: &str) -> Result<ModelFile> {
    HERE.voice_file(language, voice)
}

/// Every file say needs on this system to speak `language` in `voice`.
pub fn required(language: Language, voice: &str) -> Result<Vec<ModelFile>> {
    HERE.required(language, voice)
}

/// Whether every one of `files` is in `cache`.
pub fn all_in(cache: &Path, files: &[ModelFile]) -> bool {
    files.iter().all(|f| cache.join(f.file.as_ref()).is_file())
}

/// Whether `language`'s pack and `voice` are in `cache`, not checked
/// against their pins: a download is.
pub fn present(cache: &Path, language: Language, voice: &str) -> bool {
    required(language, voice).is_ok_and(|files| all_in(cache, &files))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `language`'s pack in `format`: its repository and directory there.
    fn located(format: Format, language: Language) -> Option<(&'static str, &'static str)> {
        format
            .pack_of(language)
            .map(|pack| (pack.source.repo, pack.dir))
    }

    /// What the pack table says, language by language.
    #[test]
    fn each_language_is_spoken_from_its_pack_in_each_format() {
        let fluid = "FluidInference/pocket-tts-coreml";
        let kevin = "KevinAHM/pocket-tts-onnx";
        let ours = "lineofflight/pocket-tts-coreml";
        let ours_onnx = "lineofflight/pocket-tts-onnx";
        let table: Vec<_> = Language::ALL
            .into_iter()
            .map(|l| (l, located(Format::CoreMl, l), located(Format::Onnx, l)))
            .collect();
        use Language::*;
        assert_eq!(
            table,
            [
                (
                    English,
                    Some((ours, "english_2026-10")),
                    Some((ours_onnx, "english_2026-10"))
                ),
                (French, Some((ours, "french")), Some((ours_onnx, "french"))),
                (German, Some((fluid, "german")), Some((kevin, "german"))),
                (Spanish, Some((fluid, "spanish")), Some((kevin, "spanish"))),
                (
                    Portuguese,
                    Some((fluid, "portuguese")),
                    Some((kevin, "portuguese"))
                ),
                (Italian, Some((fluid, "italian")), Some((kevin, "italian"))),
                (Dutch, Some((ours, "dutch")), Some((ours_onnx, "dutch"))),
                (Hindi, None, None),
                (Japanese, None, None),
            ]
        );
    }

    #[test]
    fn every_language_say_offers_has_a_pack_in_both_formats() {
        for language in Language::ALL {
            for format in [Format::CoreMl, Format::Onnx] {
                assert_eq!(
                    format.pack_of(language).is_some(),
                    language.ready(),
                    "{language:?} in {format:?}"
                );
            }
        }
    }

    #[test]
    fn dutch_comes_from_lineofflight_s_repositories() {
        let coreml = Format::CoreMl.pack(Language::Dutch);
        assert!(coreml.iter().all(|f| {
            f.file.starts_with("pocket-tts-coreml-lineofflight/")
                && f.url.starts_with(&format!(
                    "https://huggingface.co/lineofflight/pocket-tts-coreml/resolve/{LINEOFFLIGHT_REVISION}/"
                ))
        }));
        let model =
            "pocket-tts-coreml-lineofflight/v2.1/dutch/flowlm_step_ane.mlmodelc/weights/weight.bin";
        assert!(coreml.iter().any(|f| f.file == model), "{model}");
        let state = coreml
            .iter()
            .filter(|f| {
                f.file
                    .starts_with(&format!("{LINEOFFLIGHT_DIR}/{MIMI_STATE}/"))
            })
            .count();
        assert_eq!(
            state, 26,
            "its own Mimi state, the same as FluidInference's"
        );
        let daan = Format::CoreMl.voice_file(Language::Dutch, "daan").unwrap();
        assert_eq!(
            daan.file,
            "pocket-tts-coreml-lineofflight/v2.1/dutch/constants_bin/daan.safetensors"
        );
        assert_eq!(
            daan.sha256,
            "be6b053e504c8345a9832c1e3676f539304a2921c416b7140ec5ebb5f95016c4"
        );

        let onnx = Format::Onnx.pack(Language::Dutch);
        let main = onnx
            .iter()
            .find(|f| f.file.ends_with("/flow_lm_main_int8.onnx"))
            .unwrap();
        assert_eq!(
            main.file,
            "pocket-tts-onnx-lineofflight/onnx/dutch/flow_lm_main_int8.onnx"
        );
        assert_eq!(
            main.url,
            format!(
                "https://huggingface.co/lineofflight/pocket-tts-onnx/resolve/{LINEOFFLIGHT_ONNX_REVISION}/onnx/dutch/flow_lm_main_int8.onnx"
            )
        );
        assert_eq!(
            main.sha256,
            "b4a5ddabcb47a8bc8ad4186f81d049eb49b763c84b9f9d29baee87b356e736c2"
        );
        let daan = Format::Onnx.voice_file(Language::Dutch, "daan").unwrap();
        assert_eq!(
            daan.file,
            "pocket-tts-onnx-lineofflight/voices/dutch/daan.safetensors"
        );
        assert_eq!(
            daan.url,
            "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve/a7056f505a4a8ca72d8b5fb1440071d6f1a35739/languages/dutch/embeddings/daan.safetensors"
        );
        assert!(
            coreml
                .iter()
                .chain(&onnx)
                .all(|f| f.name == "Pocket TTS, Dutch")
        );
    }

    /// Filled in from the commits the upload of `target/pocket-packs/`
    /// makes; until then lineofflight's files are listed as missing, and
    /// fetching one fails as a download does.
    #[test]
    fn lineofflight_s_revisions_wait_for_the_upload() {
        assert_eq!(LINEOFFLIGHT_REVISION, "TODO");
        assert_eq!(LINEOFFLIGHT_ONNX_REVISION, "TODO");
        assert_eq!(
            (LINEOFFLIGHT_DIR, LINEOFFLIGHT_ONNX_DIR),
            (
                "pocket-tts-coreml-lineofflight",
                "pocket-tts-onnx-lineofflight"
            )
        );
    }

    #[test]
    fn a_core_ml_pack_is_its_models_constants_and_mimi_state() {
        for language in Language::ALL {
            let files = Format::CoreMl.pack(language);
            let Some(pack) = Format::CoreMl.pack_of(language) else {
                assert!(files.is_empty(), "{language:?}");
                continue;
            };
            let (dir, name) = (pack.source.dir, pack.dir);
            for model in MODELS {
                for part in ["coremldata.bin", "model.mil", "weights/weight.bin"] {
                    let path = format!("{dir}/v2.1/{name}/{model}/{part}");
                    assert!(files.iter().any(|f| f.file == path), "{path}");
                }
            }
            for constant in CONSTANTS {
                let path = format!("{dir}/v2.1/{name}/constants_bin/{constant}");
                assert!(files.iter().any(|f| f.file == path), "{path}");
            }
            let state = files
                .iter()
                .filter(|f| f.file.starts_with(&format!("{dir}/{MIMI_STATE}/")))
                .count();
            assert_eq!(state, 26, "{language:?}");
            assert!(
                !files.iter().any(|f| f.file.ends_with(".safetensors")),
                "voices are fetched on their own"
            );
            assert!(files.iter().all(|f| f.name == shown(language)));
            assert!(files.iter().all(|f| {
                f.url
                    .contains(&format!("/resolve/{}/", pack.source.revision))
            }));
        }
    }

    #[test]
    fn an_onnx_pack_is_its_bundle_s_graphs_tokenizer_and_manifest() {
        for language in Language::ALL {
            let files = Format::Onnx.pack(language);
            let Some(pack) = Format::Onnx.pack_of(language) else {
                assert!(files.is_empty(), "{language:?}");
                continue;
            };
            let mut found: Vec<String> = files.iter().map(|f| f.file.to_string()).collect();
            found.sort();
            let mut wanted: Vec<String> = GRAPHS
                .iter()
                .chain(&[MANIFEST, "tokenizer.model"])
                .map(|f| format!("{}/onnx/{}/{f}", pack.source.dir, pack.dir))
                .collect();
            wanted.sort();
            assert_eq!(found, wanted, "{language:?}");
            for f in &files {
                let path = f
                    .file
                    .strip_prefix(&format!("{}/", pack.source.dir))
                    .unwrap();
                assert_eq!(
                    f.url,
                    format!(
                        "https://huggingface.co/{}/resolve/{}/{path}",
                        pack.source.repo, pack.source.revision
                    )
                );
                assert_eq!(f.sha256.len(), 64);
            }
            assert!(files.iter().all(|f| f.name == shown(language)));
        }
        assert_eq!(
            Format::Onnx.dir(Path::new("/c"), Language::German),
            Some(PathBuf::from("/c/pocket-tts-onnx/onnx/german"))
        );
        assert_eq!(
            Format::Onnx.dir(Path::new("/c"), Language::English),
            Some(PathBuf::from(
                "/c/pocket-tts-onnx-lineofflight/onnx/english_2026-10"
            ))
        );
    }

    #[test]
    fn every_voice_is_pinned_in_every_pack_of_both_formats() {
        for format in [Format::CoreMl, Format::Onnx] {
            for language in Language::offered() {
                for voice in ["charles", "alba", "juergen", "estelle", "giovanni"] {
                    let file = format.voice_file(language, voice).unwrap();
                    assert_eq!(file.sha256.len(), 64);
                    assert!(file.min_bytes > 1_000_000, "{voice}: {}", file.min_bytes);
                }
                assert!(
                    format.voice_file(language, "cosette").is_err(),
                    "not CC BY or CC0"
                );
                assert!(format.voice_file(language, "../english/x").is_err());
            }
            assert!(format.voice_file(Language::Hindi, "charles").is_err());
        }
        let charles = Format::Onnx
            .voice_file(Language::English, "charles")
            .unwrap();
        assert_eq!(
            charles.file,
            "pocket-tts-onnx-lineofflight/voices/english_2026-10/charles.safetensors"
        );
        assert_eq!(
            charles.url,
            "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve/a7056f505a4a8ca72d8b5fb1440071d6f1a35739/languages/english_2026-10/embeddings/charles.safetensors"
        );
        assert_eq!(charles.name, "voice");
        let charles = Format::CoreMl
            .voice_file(Language::English, "charles")
            .unwrap();
        assert_eq!(
            charles.file,
            "pocket-tts-coreml-lineofflight/v2.1/english_2026-10/constants_bin/charles.safetensors"
        );
    }

    /// Kyutai made daan's states for the models it has now, and replaced
    /// the other April models since: FluidInference's packs and KevinAHM's
    /// bundles of them have none. A Core ML pack without his state takes
    /// Kyutai's.
    #[test]
    fn daan_speaks_the_languages_kyutai_has_a_state_of_him_for() {
        for format in [Format::CoreMl, Format::Onnx] {
            let speaks: Vec<_> = Language::offered()
                .filter(|&l| format.voice_file(l, "daan").is_ok())
                .collect();
            assert_eq!(
                speaks,
                [Language::English, Language::French, Language::Dutch],
                "{format:?}"
            );
        }
        let english = Format::CoreMl
            .voice_file(Language::English, "daan")
            .unwrap();
        assert_eq!(
            english.file,
            "pocket-tts-coreml-lineofflight/voices/english_2026-10/daan.safetensors"
        );
        assert_eq!(
            english.url,
            "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve/a7056f505a4a8ca72d8b5fb1440071d6f1a35739/languages/english_2026-10/embeddings/daan.safetensors"
        );
        let e = Format::CoreMl
            .voice_file(Language::German, "daan")
            .unwrap_err();
        assert_eq!(e.to_string(), "daan is not a voice of the German pack");
    }

    /// KevinAHM's bundles of the April models take FluidInference's states
    /// of their voices, made for those models: Kyutai's are of the models
    /// that replaced them, but English's, which it kept.
    #[test]
    fn the_april_bundles_speak_in_fluidinference_s_voices() {
        let juergen = Format::Onnx
            .voice_file(Language::German, "juergen")
            .unwrap();
        assert_eq!(
            juergen.file,
            "pocket-tts-onnx/voices/german/juergen.safetensors"
        );
        assert_eq!(
            juergen.url,
            format!(
                "https://huggingface.co/FluidInference/pocket-tts-coreml/resolve/{REVISION}/v2.1/german/constants_bin/juergen.safetensors"
            )
        );
        assert_eq!(
            juergen.sha256,
            Format::CoreMl
                .voice_file(Language::German, "juergen")
                .unwrap()
                .sha256
        );
    }

    #[test]
    fn a_pack_is_present_once_every_file_is() {
        let cache = tempfile::tempdir().unwrap();
        assert!(!present(cache.path(), Language::German, "juergen"));
        for f in required(Language::German, "juergen").unwrap() {
            let path = cache.path().join(f.file.as_ref());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"").unwrap();
        }
        assert!(present(cache.path(), Language::German, "juergen"));
        assert!(!present(cache.path(), Language::German, "charles"));
        assert!(!present(cache.path(), Language::English, "juergen"));
        assert_eq!(
            Format::CoreMl.dir(cache.path(), Language::German).unwrap(),
            cache.path().join("pocket-tts-coreml/v2.1/german")
        );
        assert_eq!(
            Format::Onnx.dir(cache.path(), Language::German).unwrap(),
            cache.path().join("pocket-tts-onnx/onnx/german")
        );
        assert_eq!(
            Format::CoreMl.dir(cache.path(), Language::Dutch).unwrap(),
            cache
                .path()
                .join("pocket-tts-coreml-lineofflight/v2.1/dutch")
        );
    }

    #[test]
    fn this_system_s_packs_are_core_ml_s_on_a_mac_and_onnx_s_elsewhere() {
        let here = if cfg!(target_os = "macos") {
            Format::CoreMl
        } else {
            Format::Onnx
        };
        assert_eq!(HERE, here);
        let charles = voice_file(Language::English, "charles").unwrap();
        assert_eq!(
            charles.file,
            here.voice_file(Language::English, "charles").unwrap().file
        );
        assert_eq!(Format::CoreMl.engine(), "Core ML");
        assert_eq!(Format::Onnx.engine(), "ONNX Runtime");
    }
}
