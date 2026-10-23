//! Pocket's packs, one per language, in the two conversions say speaks
//! through. On a Mac, FluidInference's Core ML (`FluidInference/pocket-tts-coreml`,
//! CC BY 4.0): under `v2.1/<pack>/`, the four models and the constants, and
//! a state file per voice; Mimi's initial state at the root, which every pack
//! shares. Elsewhere, KevinAHM's ONNX export (`KevinAHM/pocket-tts-onnx`,
//! CC BY 4.0): under `onnx/<bundle>/`, four graphs, the tokenizer and
//! `bundle.json`, with Kyutai's own state of each voice
//! (`kyutai/pocket-tts-without-voice-cloning`). The cache mirrors each
//! repository's paths under its directory, but for Kyutai's voices, kept as
//! `voices/<bundle>/<voice>.safetensors` beside the bundles. Every file is
//! pinned, in `files` and `onnx_files`, by `scripts/pin-models.py`.

use super::{files, onnx_files};
use crate::language::Language;
use crate::models::ModelFile;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// A repository say fetches files from: at a revision, into a directory
/// of the cache, each file pinned as `(path, sha256, size)`.
struct Source {
    repo: &'static str,
    revision: &'static str,
    dir: &'static str,
    files: &'static [(&'static str, &'static str, u64)],
}

pub const REVISION: &str = "b51c4854305532b182026259092cc53e4b600f49";
/// The Core ML packs' directory in the cache.
pub const DIR: &str = "pocket-tts-coreml";
pub const ONNX_REVISION: &str = "58a6d00cf13d239b6748cb0769f35c580a8f606c";
/// The ONNX bundles' directory in the cache, and their voices'.
pub const ONNX_DIR: &str = "pocket-tts-onnx";

/// FluidInference's Core ML packs.
const COREML: Source = Source {
    repo: "FluidInference/pocket-tts-coreml",
    revision: REVISION,
    dir: DIR,
    files: files::FILES,
};
/// KevinAHM's ONNX bundles.
const ONNX: Source = Source {
    repo: "KevinAHM/pocket-tts-onnx",
    revision: ONNX_REVISION,
    dir: ONNX_DIR,
    files: onnx_files::BUNDLES,
};
/// Kyutai's states of the voices, a set for each bundle.
const VOICES: Source = Source {
    repo: "kyutai/pocket-tts-without-voice-cloning",
    revision: "a7056f505a4a8ca72d8b5fb1440071d6f1a35739",
    dir: ONNX_DIR,
    files: onnx_files::VOICES,
};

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

/// Whose conversion of Pocket a pack is: what speaks it, and so its files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// FluidInference's, through Core ML.
    CoreMl,
    /// KevinAHM's, through ONNX Runtime.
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

    fn source(self) -> &'static Source {
        match self {
            Format::CoreMl => &COREML,
            Format::Onnx => &ONNX,
        }
    }

    /// `language`'s pack's directory in its repository.
    fn path(self, language: Language) -> Option<String> {
        let pack = language.pack()?;
        Some(match self {
            Format::CoreMl => format!("v2.1/{pack}"),
            Format::Onnx => format!("onnx/{}", bundle(pack)),
        })
    }

    /// Where `language`'s pack is under `cache`, if Pocket speaks it.
    pub fn dir(self, cache: &Path, language: Language) -> Option<PathBuf> {
        Some(cache.join(self.source().dir).join(self.path(language)?))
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
        let Some(root) = self.path(language).map(|p| format!("{p}/")) else {
            return Vec::new();
        };
        let source = self.source();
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
            .map(|row| file(source, shown(language), row, row.0))
            .collect()
    }

    /// `voice`'s state for `language`'s pack, if it is pinned.
    pub fn voice_file(self, language: Language, voice: &str) -> Result<ModelFile> {
        let found = language.pack().and_then(|pack| {
            let (source, path, cached) = match self {
                Format::CoreMl => {
                    let path = format!("v2.1/{pack}/constants_bin/{voice}.safetensors");
                    (&COREML, path.clone(), path)
                }
                Format::Onnx => {
                    let bundle = bundle(pack);
                    (
                        &VOICES,
                        format!("languages/{bundle}/embeddings/{voice}.safetensors"),
                        format!("voices/{bundle}/{voice}.safetensors"),
                    )
                }
            };
            let row = source.files.iter().find(|(p, ..)| *p == path)?;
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

/// The ONNX bundle of the pack FluidInference names `pack`: KevinAHM names
/// English's by its model, of April 2026.
fn bundle(pack: &str) -> &str {
    match pack {
        "english" => "english_2026-04",
        pack => pack,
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
        Language::Hindi | Language::Japanese => "Pocket TTS",
    }
}

/// The pinned file `path` of `source`, cached at `cached` under its
/// directory.
fn file(
    source: &Source,
    name: &'static str,
    &(path, sha256, size): &(&'static str, &'static str, u64),
    cached: &str,
) -> ModelFile {
    ModelFile {
        name,
        file: format!("{}/{cached}", source.dir).into(),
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

    #[test]
    fn a_core_ml_pack_is_its_models_constants_and_mimi_state() {
        for language in Language::ALL {
            let files = Format::CoreMl.pack(language);
            let Some(name) = language.pack() else {
                assert!(files.is_empty(), "{language:?}");
                continue;
            };
            for model in MODELS {
                for part in ["coremldata.bin", "model.mil", "weights/weight.bin"] {
                    let path = format!("{DIR}/v2.1/{name}/{model}/{part}");
                    assert!(files.iter().any(|f| f.file == path), "{path}");
                }
            }
            for constant in CONSTANTS {
                let path = format!("{DIR}/v2.1/{name}/constants_bin/{constant}");
                assert!(files.iter().any(|f| f.file == path), "{path}");
            }
            let state = files
                .iter()
                .filter(|f| f.file.starts_with(&format!("{DIR}/{MIMI_STATE}/")))
                .count();
            assert_eq!(state, 26, "{language:?}");
            assert!(
                !files.iter().any(|f| f.file.ends_with(".safetensors")),
                "voices are fetched on their own"
            );
            assert!(files.iter().all(|f| f.name == shown(language)));
            assert!(files.iter().all(|f| f.url.contains(REVISION)));
        }
    }

    #[test]
    fn an_onnx_pack_is_its_bundle_s_graphs_tokenizer_and_manifest() {
        for language in Language::ALL {
            let files = Format::Onnx.pack(language);
            let Some(name) = language.pack() else {
                assert!(files.is_empty(), "{language:?}");
                continue;
            };
            let bundle = if name == "english" {
                "english_2026-04"
            } else {
                name
            };
            let mut found: Vec<String> = files.iter().map(|f| f.file.to_string()).collect();
            found.sort();
            let mut wanted: Vec<String> = GRAPHS
                .iter()
                .chain(&[MANIFEST, "tokenizer.model"])
                .map(|f| format!("{ONNX_DIR}/onnx/{bundle}/{f}"))
                .collect();
            wanted.sort();
            assert_eq!(found, wanted, "{language:?}");
            for f in &files {
                let path = f.file.strip_prefix(&format!("{ONNX_DIR}/")).unwrap();
                assert_eq!(
                    f.url,
                    format!(
                        "https://huggingface.co/KevinAHM/pocket-tts-onnx/resolve/{ONNX_REVISION}/{path}"
                    )
                );
                assert_eq!(f.sha256.len(), 64);
            }
            assert!(files.iter().all(|f| f.name == shown(language)));
        }
        assert_eq!(
            Format::Onnx.dir(Path::new("/c"), Language::English),
            Some(PathBuf::from("/c/pocket-tts-onnx/onnx/english_2026-04"))
        );
    }

    #[test]
    fn every_voice_is_pinned_in_every_pack_of_both_formats() {
        for format in [Format::CoreMl, Format::Onnx] {
            for language in Language::ALL.into_iter().filter(|l| l.pack().is_some()) {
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
            "pocket-tts-onnx/voices/english_2026-04/charles.safetensors"
        );
        assert_eq!(
            charles.url,
            "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve/a7056f505a4a8ca72d8b5fb1440071d6f1a35739/languages/english_2026-04/embeddings/charles.safetensors"
        );
        assert_eq!(charles.name, "voice");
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
