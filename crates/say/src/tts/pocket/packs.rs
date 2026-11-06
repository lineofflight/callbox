//! Pocket's packs, one per language, in the two conversions say speaks
//! through, each pinned file by file (`lineofflight_files` and
//! `onnx_files`, by `scripts/pin-models.py`), of Kyutai's newer models. On
//! a Mac, Core ML: lineofflight's (`lineofflight/pocket-tts-coreml`),
//! converted with FluidInference's recipe, under `v2.1/<pack>/` the four
//! models and the constants, and a state file per voice; Mimi's initial
//! state at the root, which every pack shares. Elsewhere, ONNX:
//! lineofflight's (`lineofflight/pocket-tts-onnx`), by lomotron's exporter
//! in KevinAHM's layout, under `onnx/<bundle>/` four graphs, the tokenizer
//! and `bundle.json`.
//!
//! A voice is a state of the model its pack is, one file for both formats.
//! One cloned from Kokoro's is lineofflight's, from its repository of
//! every Kokoro voice (`lineofflight/pocket-tts-kokoro-voices`), as
//! `<pack>/<Kokoro's name>.safetensors`. Kyutai's are a Core ML pack's own
//! file where it has one, else Kyutai's
//! (`kyutai/pocket-tts-without-voice-cloning`), the same files, kept as
//! `voices/<pack>/<voice>.safetensors` beside the packs. The cache mirrors
//! each repository's paths under its directory.

use super::{lineofflight_files, onnx_files};
use crate::language::Language;
use crate::models::ModelFile;
use crate::voices;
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
    /// Its pins, in a table or more.
    tables: &'static [&'static [Pin]],
}

impl Source {
    /// Every file pinned.
    fn files(&self) -> impl Iterator<Item = &'static Pin> {
        self.tables.iter().flat_map(|table| table.iter())
    }

    /// The pin of the file at `path`, if it is one.
    fn pin(&self, path: &str) -> Option<&'static Pin> {
        self.files().find(|(p, ..)| *p == path)
    }
}

/// The commit the fourth upload of `target/pocket-packs/coreml` made to
/// lineofflight's Core ML repository. It holds the voices cloned from
/// Kokoro's too, which say now takes from `KOKORO_REVISION`.
pub const LINEOFFLIGHT_REVISION: &str = "689a7e321f65109ccbc51869bb6a73f16268ca95";
/// lineofflight's Core ML packs' directory in the cache.
pub const LINEOFFLIGHT_DIR: &str = "pocket-tts-coreml-lineofflight";
/// As `LINEOFFLIGHT_REVISION`, for `target/pocket-packs/onnx`.
pub const LINEOFFLIGHT_ONNX_REVISION: &str = "828270feafd9e608eefdb0213c35c27b138a058d";
/// lineofflight's ONNX bundles' directory in the cache.
pub const LINEOFFLIGHT_ONNX_DIR: &str = "pocket-tts-onnx-lineofflight";
/// The commit that uploaded lineofflight's repository of Kokoro's voices.
pub const KOKORO_REVISION: &str = "5992e828561afeff628010413d01623615ff5636";
/// Its directory in the cache.
pub const KOKORO_DIR: &str = "pocket-tts-kokoro-voices-lineofflight";

/// The voices say offers of those cloned from Kokoro's: each id, and
/// Kokoro's name for it, its file's in `KOKORO`.
const KOKORO_VOICES: [(&str, &str); 8] = [
    ("emma", "bf_emma"),
    ("heart", "af_heart"),
    ("bella", "af_bella"),
    ("nicole", "af_nicole"),
    ("siwis", "ff_siwis"),
    ("alex", "em_alex"),
    ("dora", "pf_dora"),
    ("sara", "if_sara"),
];

/// lineofflight's Core ML packs.
static COREML: Source = Source {
    repo: "lineofflight/pocket-tts-coreml",
    revision: LINEOFFLIGHT_REVISION,
    dir: LINEOFFLIGHT_DIR,
    tables: &[lineofflight_files::COREML],
};
/// lineofflight's ONNX bundles, of the same models.
static ONNX: Source = Source {
    repo: "lineofflight/pocket-tts-onnx",
    revision: LINEOFFLIGHT_ONNX_REVISION,
    dir: LINEOFFLIGHT_ONNX_DIR,
    tables: &[lineofflight_files::ONNX],
};
/// lineofflight's states of every Kokoro voice, a folder a pack, which
/// both formats read.
static KOKORO: Source = Source {
    repo: "lineofflight/pocket-tts-kokoro-voices",
    revision: KOKORO_REVISION,
    dir: KOKORO_DIR,
    tables: &[lineofflight_files::KOKORO],
};
/// Kyutai's states of the voices, a set for each model: pinned from its
/// repository, and for the models Task 4b-iii converted from the copy it
/// fetched. Kept beside the pack that reads them, not under a directory
/// of its own.
static KYUTAI: Source = Source {
    repo: "kyutai/pocket-tts-without-voice-cloning",
    revision: "a7056f505a4a8ca72d8b5fb1440071d6f1a35739",
    dir: "",
    tables: &[onnx_files::VOICES, lineofflight_files::VOICES],
};

/// A language's pack in one format: its repository, and its directory
/// there, which is the model's in Kyutai's.
struct Pack {
    source: &'static Source,
    dir: &'static str,
}

/// Kyutai's model `dir`: lineofflight's pack and bundle of it.
const fn lineofflight(dir: &'static str) -> (Pack, Pack) {
    (
        Pack {
            source: &COREML,
            dir,
        },
        Pack { source: &ONNX, dir },
    )
}

/// The pack each language is spoken from, on Core ML and on ONNX: the one
/// table to change to speak a language from another. Each is Kyutai's
/// newer model of it, English's of 2026-10 and the others' with 6 layers,
/// which hold the round trips at least as well as FluidInference's and
/// KevinAHM's conversions of its April models did, and Spanish and
/// Portuguese where those broke.
static PACKS: [(Language, (Pack, Pack)); 7] = [
    (Language::English, lineofflight("english_2026-10")),
    (Language::French, lineofflight("french")),
    (Language::German, lineofflight("german")),
    (Language::Spanish, lineofflight("spanish")),
    (Language::Portuguese, lineofflight("portuguese")),
    (Language::Italian, lineofflight("italian")),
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
    /// Through Core ML: lineofflight's packs.
    CoreMl,
    /// Through ONNX Runtime: lineofflight's bundles.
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

    /// The name of `language`'s pack, its directory's, if Pocket speaks
    /// it: `english_2026-10`, `french`... A user's voice keeps its state
    /// for each pack in a file of this name.
    pub fn pack_name(self, language: Language) -> Option<&'static str> {
        self.pack_of(language).map(|pack| pack.dir)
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
            .files()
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

    /// `voice`'s state for `language`'s pack, if one is pinned: for a
    /// voice cloned from Kokoro's, lineofflight's; else a Core ML pack's
    /// own, in its constants, or Kyutai's for its model.
    pub fn voice_file(self, language: Language, voice: &str) -> Result<ModelFile> {
        let found = self.pack_of(language).and_then(|pack| {
            if let Some((_, name)) = KOKORO_VOICES.iter().find(|(id, _)| *id == voice) {
                let path = format!("{}/{name}.safetensors", pack.dir);
                let row = KOKORO.pin(&path)?;
                let cached = format!("{}/{path}", KOKORO.dir);
                return Some(file(&KOKORO, "voice", row, &cached));
            }
            let own = format!("v2.1/{}/constants_bin/{voice}.safetensors", pack.dir);
            if let Some(row) = pack.source.pin(&own) {
                let cached = format!("{}/{own}", pack.source.dir);
                return Some(file(pack.source, "voice", row, &cached));
            }
            let path = format!("languages/{}/embeddings/{voice}.safetensors", pack.dir);
            let row = KYUTAI.pin(&path)?;
            let cached = format!(
                "{}/voices/{}/{voice}.safetensors",
                pack.source.dir, pack.dir
            );
            Some(file(&KYUTAI, "voice", row, &cached))
        });
        found.with_context(|| format!("{voice} is not a voice of the {} pack", language.name()))
    }

    /// Every file say needs to speak `language` in `voice`: for one of the
    /// user's own, which comes from its folder, the default voice's state,
    /// which speaks a language it has none of.
    pub fn required(self, language: Language, voice: &str) -> Result<Vec<ModelFile>> {
        let voice = match voices::find(voice) {
            Some(own) if voices::is_own(own) => voices::DEFAULT,
            _ => voice,
        };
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
                (German, Some((ours, "german")), Some((ours_onnx, "german"))),
                (
                    Spanish,
                    Some((ours, "spanish")),
                    Some((ours_onnx, "spanish"))
                ),
                (
                    Portuguese,
                    Some((ours, "portuguese")),
                    Some((ours_onnx, "portuguese"))
                ),
                (
                    Italian,
                    Some((ours, "italian")),
                    Some((ours_onnx, "italian"))
                ),
                (Dutch, Some((ours, "dutch")), Some((ours_onnx, "dutch"))),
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

    /// Kyutai's 6-layer Spanish, Portuguese, German and Italian, converted
    /// in Task 4b-iii: each pack and bundle from lineofflight's
    /// repositories, its measuring voice the pack's own state, and on ONNX
    /// Kyutai's, the same file.
    #[test]
    fn spanish_portuguese_german_and_italian_come_from_lineofflight_s_repositories() {
        for (language, dir, voice, state, main) in [
            (
                Language::Spanish,
                "spanish",
                "lola",
                "967b8f08639345ff5ad1a912a5542fe421518c3f80b87d52078c6726348ab1e7",
                "6ac12c7e93729bf63262c4c687cc8f475f7218ab41121575bb92a316f77e84c0",
            ),
            (
                Language::Portuguese,
                "portuguese",
                "charles",
                "26654297467c0a3541a37c8e64be9cbad7a78d86bc8f8b51e58874e7eecfd800",
                "a3e04c7aeb7bb15897c22280be70d96d297dcc3d0a291fa2b3d164e1f6336978",
            ),
            (
                Language::German,
                "german",
                "juergen",
                "65104a25b2aa797c50b2cee555cb75deb6abba10169168b95857227a054126d1",
                "6f1854a443dafd96773263a420b9dc140083c4ed75d6c55e541c4ab69b7b1790",
            ),
            (
                Language::Italian,
                "italian",
                "giovanni",
                "5cede7852c7076f611750e4a8d3c95d19c6386852abc55940b3279f775fc5f9b",
                "e30718f322128d550ebf38ca4c808c93d068e5bcb92f1158673f13136e599fd1",
            ),
        ] {
            let coreml = Format::CoreMl.pack(language);
            assert!(
                coreml.iter().all(|f| {
                    f.file.starts_with("pocket-tts-coreml-lineofflight/")
                        && f.url.starts_with(&format!(
                            "https://huggingface.co/lineofflight/pocket-tts-coreml/resolve/{LINEOFFLIGHT_REVISION}/"
                        ))
                }),
                "{language:?}"
            );
            let model = format!(
                "pocket-tts-coreml-lineofflight/v2.1/{dir}/flowlm_step_ane.mlmodelc/weights/weight.bin"
            );
            assert!(coreml.iter().any(|f| f.file == model), "{model}");
            let own = Format::CoreMl.voice_file(language, voice).unwrap();
            assert_eq!(
                own.file,
                format!(
                    "pocket-tts-coreml-lineofflight/v2.1/{dir}/constants_bin/{voice}.safetensors"
                )
            );
            assert_eq!(own.sha256, state, "{language:?}");

            let onnx = Format::Onnx.pack(language);
            let int8 = onnx
                .iter()
                .find(|f| f.file.ends_with("/flow_lm_main_int8.onnx"))
                .unwrap();
            assert_eq!(
                int8.url,
                format!(
                    "https://huggingface.co/lineofflight/pocket-tts-onnx/resolve/{LINEOFFLIGHT_ONNX_REVISION}/onnx/{dir}/flow_lm_main_int8.onnx"
                )
            );
            assert_eq!(int8.sha256, main, "{language:?}");
            let kyutai = Format::Onnx.voice_file(language, voice).unwrap();
            assert_eq!(
                kyutai.file,
                format!("pocket-tts-onnx-lineofflight/voices/{dir}/{voice}.safetensors")
            );
            assert_eq!(
                kyutai.url,
                format!(
                    "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve/a7056f505a4a8ca72d8b5fb1440071d6f1a35739/languages/{dir}/embeddings/{voice}.safetensors"
                )
            );
            assert_eq!(kyutai.sha256, state, "{language:?}");
        }
    }

    /// The states of the voices cloned from Kokoro's come from lineofflight's
    /// repository of every Kokoro voice, under Kokoro's own names, one
    /// file for both formats, cached under its own directory.
    #[test]
    fn kokoro_s_voices_come_from_lineofflight_s_kokoro_repository_in_both_formats() {
        let kokoro = [
            ("emma", "bf_emma"),
            ("heart", "af_heart"),
            ("bella", "af_bella"),
            ("nicole", "af_nicole"),
            ("siwis", "ff_siwis"),
            ("alex", "em_alex"),
            ("dora", "pf_dora"),
            ("sara", "if_sara"),
        ];
        for (voice, name) in kokoro {
            for language in Language::offered() {
                let pack = Format::CoreMl.pack_name(language).unwrap();
                let coreml = Format::CoreMl.voice_file(language, voice).unwrap();
                assert_eq!(
                    coreml.file,
                    format!("pocket-tts-kokoro-voices-lineofflight/{pack}/{name}.safetensors")
                );
                assert_eq!(
                    coreml.url,
                    format!(
                        "https://huggingface.co/lineofflight/pocket-tts-kokoro-voices/resolve/{KOKORO_REVISION}/{pack}/{name}.safetensors"
                    )
                );
                assert_eq!(coreml.name, "voice");
                let onnx = Format::Onnx.voice_file(language, voice).unwrap();
                let same = |f: &ModelFile| (f.file.clone(), f.url.clone(), f.sha256, f.min_bytes);
                assert_eq!(same(&onnx), same(&coreml), "{voice} in {language:?}");
            }
        }
        let state = |language, voice| {
            let file = Format::CoreMl.voice_file(language, voice).unwrap();
            (file.sha256, file.min_bytes)
        };
        assert_eq!(
            state(Language::English, "emma"),
            (
                "43526b1969f4c3f53052b7b30c77bb644fc2e6908ba8fda016905587e27dc4ec",
                12_240_696
            ),
            "her English state, made from 20 s of Kokoro's"
        );
        assert_eq!(
            state(Language::Spanish, "emma"),
            (
                "28509cf3bbde532de32b6b4099246ca70f2129883a174f34cff9215c1f2d64dd",
                6_195_000
            ),
            "her Spanish state, made from the first 10 s of the same"
        );
        assert_eq!(
            state(Language::English, "heart"),
            (
                "9b7d5e371ff836a117aae9f2cf9e9291b1dcbdd6c778201fab04fe2d5889a7fd",
                5_211_960
            )
        );
    }

    /// Each voice credited to Kokoro is fetched by the name it is credited
    /// with.
    #[test]
    fn every_voice_cloned_from_kokoro_s_is_fetched_by_kokoro_s_name() {
        let credited: Vec<_> = voices::in_order()
            .filter_map(|v| {
                let name = v
                    .origin
                    .strip_prefix("Kokoro ")?
                    .strip_suffix(" (hexgrad)")?;
                Some((v.id, name))
            })
            .collect();
        assert_eq!(credited.len(), KOKORO_VOICES.len());
        for (id, name) in credited {
            assert!(KOKORO_VOICES.contains(&(id, name)), "{id}: {name}");
        }
    }

    /// Kokoro's voices only by their own names, and only the 8 voice
    /// offers: the repository holds every Kokoro voice, but no other is
    /// one of voice's.
    #[test]
    fn only_the_kokoro_voices_voice_offers_are_fetched_from_its_repository() {
        for format in [Format::CoreMl, Format::Onnx] {
            for voice in ["bf_emma", "af_sky", "sky", "pm_alex"] {
                assert!(
                    format.voice_file(Language::English, voice).is_err(),
                    "{voice}"
                );
            }
            let charles = format.voice_file(Language::English, "charles").unwrap();
            assert!(!charles.url.contains("kokoro"), "{}", charles.url);
        }
    }

    /// The commit that uploaded lineofflight's repository of Kokoro's
    /// voices.
    #[test]
    fn kokoro_s_voices_are_pinned_at_their_repository_s_first_upload() {
        assert_eq!(KOKORO_REVISION, "5992e828561afeff628010413d01623615ff5636");
        assert_eq!(KOKORO_DIR, "pocket-tts-kokoro-voices-lineofflight");
    }

    /// The commits the fourth upload of `target/pocket-packs/` made, the
    /// one with every voice cloned from Kokoro's.
    #[test]
    fn lineofflight_s_revisions_are_their_fourth_upload() {
        assert_eq!(
            LINEOFFLIGHT_REVISION,
            "689a7e321f65109ccbc51869bb6a73f16268ca95"
        );
        assert_eq!(
            LINEOFFLIGHT_ONNX_REVISION,
            "828270feafd9e608eefdb0213c35c27b138a058d"
        );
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
            Some(PathBuf::from("/c/pocket-tts-onnx-lineofflight/onnx/german"))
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

    /// Kyutai made daan's states for its newer models, every pack's: a
    /// Core ML pack without his state, English's, takes Kyutai's.
    #[test]
    fn daan_speaks_every_language() {
        for format in [Format::CoreMl, Format::Onnx] {
            let speaks: Vec<_> = Language::offered()
                .filter(|&l| format.voice_file(l, "daan").is_ok())
                .collect();
            assert_eq!(speaks, Language::ALL, "{format:?}");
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
        let german = Format::CoreMl.voice_file(Language::German, "daan").unwrap();
        assert_eq!(
            german.file,
            "pocket-tts-coreml-lineofflight/v2.1/german/constants_bin/daan.safetensors"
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
            cache
                .path()
                .join("pocket-tts-coreml-lineofflight/v2.1/german")
        );
        assert_eq!(
            Format::Onnx.dir(cache.path(), Language::German).unwrap(),
            cache
                .path()
                .join("pocket-tts-onnx-lineofflight/onnx/german")
        );
        assert_eq!(
            Format::CoreMl.dir(cache.path(), Language::Dutch).unwrap(),
            cache
                .path()
                .join("pocket-tts-coreml-lineofflight/v2.1/dutch")
        );
    }

    /// As a user's voice keeps its state for each, in its folder.
    #[test]
    fn a_pack_is_named_by_its_directory() {
        for format in [Format::CoreMl, Format::Onnx] {
            let names: Vec<_> = Language::ALL
                .into_iter()
                .map(|l| format.pack_name(l).unwrap())
                .collect();
            assert_eq!(
                names,
                [
                    "english_2026-10",
                    "french",
                    "german",
                    "spanish",
                    "portuguese",
                    "italian",
                    "dutch"
                ],
                "{format:?}"
            );
        }
    }

    /// A user's voice comes from its folder; the default voice's state is
    /// what speaks a language it has none of.
    #[test]
    fn a_user_voice_needs_its_pack_and_the_default_voice() {
        let voices = tempfile::tempdir().unwrap();
        std::fs::create_dir(voices.path().join("required-me")).unwrap();
        assert_eq!(crate::voices::scan(voices.path()), 1);
        let files = |voice| -> Vec<_> {
            Format::CoreMl
                .required(Language::German, voice)
                .unwrap()
                .into_iter()
                .map(|f| f.file)
                .collect()
        };
        assert_eq!(files("required-me"), files("charles"));
        assert!(
            Format::CoreMl
                .required(Language::German, "cosette")
                .is_err()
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
