//! Pocket's packs, one per language, as FluidInference's Core ML
//! conversion (`FluidInference/pocket-tts-coreml`, CC BY 4.0) lays them
//! out: under `v2.1/<pack>/`, the four models and the constants, and a
//! state file per voice; Mimi's initial state at the root, which every pack
//! shares. The cache mirrors the repository's paths under `DIR`. Every
//! file is pinned in `files`, by `scripts/pin-models.py`.

use super::files::FILES;
use crate::language::Language;
use crate::models::ModelFile;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub const REVISION: &str = "b51c4854305532b182026259092cc53e4b600f49";
/// The packs' directory in the cache.
pub const DIR: &str = "pocket-tts-coreml";
/// A pack's models, in the order a frame runs them: the text into the
/// KV cache, the transformer a step, the flow to a latent, Mimi to audio.
pub const MODELS: [&str; 4] = [
    "cond_prefill_ane.mlmodelc",
    "flowlm_step_ane.mlmodelc",
    "flow_decoder_fused.mlmodelc",
    "mimi_decoder.mlmodelc",
];
/// A pack's constants, in its `constants_bin`.
const CONSTANTS: [&str; 3] = ["tokenizer.model", "text_embed_table.bin", "bos_emb.bin"];
/// Mimi's initial state, a file a tensor; one that is missing is zeros.
pub const MIMI_STATE: &str = "constants_bin/mimi_init_state";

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

fn file(
    name: &'static str,
    &(path, sha256, size): &(&'static str, &'static str, u64),
) -> ModelFile {
    ModelFile {
        name,
        file: format!("{DIR}/{path}").into(),
        url: format!(
            "https://huggingface.co/FluidInference/pocket-tts-coreml/resolve/{REVISION}/{path}"
        )
        .into(),
        sha256,
        min_bytes: size,
    }
}

/// Where `language`'s pack is under `cache`, if Pocket speaks it.
pub fn dir(cache: &Path, language: Language) -> Option<PathBuf> {
    Some(cache.join(DIR).join("v2.1").join(language.pack()?))
}

/// Every file of `language`'s pack but its voices: its models and
/// constants, and Mimi's initial state. None for a language without one.
pub fn pack(language: Language) -> Vec<ModelFile> {
    let Some(pack) = language.pack() else {
        return Vec::new();
    };
    let root = format!("v2.1/{pack}/");
    FILES
        .iter()
        .filter(|(path, ..)| {
            path.starts_with(&format!("{MIMI_STATE}/"))
                || path.strip_prefix(&root).is_some_and(|rest| {
                    MODELS.iter().any(|m| rest.starts_with(&format!("{m}/")))
                        || CONSTANTS
                            .iter()
                            .any(|c| rest == format!("constants_bin/{c}"))
                })
        })
        .map(|row| file(shown(language), row))
        .collect()
}

/// `voice`'s state for `language`'s pack, if it is pinned.
pub fn voice_file(language: Language, voice: &str) -> Result<ModelFile> {
    let path = language
        .pack()
        .map(|pack| format!("v2.1/{pack}/constants_bin/{voice}.safetensors"));
    FILES
        .iter()
        .find(|(p, ..)| Some(*p) == path.as_deref())
        .map(|row| file("voice", row))
        .with_context(|| format!("{voice} is not a voice of the {} pack", language.name()))
}

/// Every file say needs to speak `language` in `voice`.
pub fn required(language: Language, voice: &str) -> Result<Vec<ModelFile>> {
    let mut files = pack(language);
    files.push(voice_file(language, voice)?);
    Ok(files)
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
    fn a_pack_is_its_models_constants_and_mimi_state() {
        for language in Language::ALL {
            let files = pack(language);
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
    fn every_voice_is_pinned_in_every_pack() {
        for language in Language::ALL.into_iter().filter(|l| l.pack().is_some()) {
            for voice in ["charles", "alba", "juergen", "estelle", "giovanni"] {
                let file = voice_file(language, voice).unwrap();
                assert_eq!(file.sha256.len(), 64);
                assert!(file.min_bytes > 1_000_000, "{voice}: {}", file.min_bytes);
            }
            assert!(voice_file(language, "cosette").is_err(), "not CC BY or CC0");
            assert!(voice_file(language, "../english/x").is_err());
        }
        assert!(voice_file(Language::Hindi, "charles").is_err());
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
            dir(cache.path(), Language::German).unwrap(),
            cache.path().join("pocket-tts-coreml/v2.1/german")
        );
    }
}
