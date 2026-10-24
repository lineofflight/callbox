//! What the ignored tests of each backend say, where they leave it, and
//! the cache they read: the bake-off's sentences and others, clips under
//! `target/pocket-parakeet/`, and links to the packs.

use super::SAMPLE_RATE;
use super::packs::{LINEOFFLIGHT_DIR, LINEOFFLIGHT_ONNX_DIR};
#[cfg(target_os = "macos")]
use crate::language::Language;
use crate::models::ModelFile;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// The bake-off's English sentences (`target/tts-bakeoff/sentences.json`).
pub const ENGLISH: [&str; 5] = [
    "Done. The tests pass.",
    "The suite now runs in 42 seconds, down from 3 minutes, and the last release went out on March 3, 2026.",
    "I've pushed the fix to the README and bumped Kubernetes to 1.31.",
    "The failure was a race between the two listeners, not the parser. I've put a lock around the socket, and the test that caught it now passes fifty runs in a row.",
    "Well, that's one way to find out the config file was empty.",
];

/// The bake-off's Dutch sentence and 4 more as an agent speaks, one with
/// a number (`scripts/pocket-reference.sh`'s).
pub const DUTCH: [&str; 5] = [
    "Ik heb de bug gevonden en de tests slagen weer.",
    "De nieuwe versie staat klaar, maar ik wil eerst de documentatie nog even bijwerken.",
    "Het script draait nu in 12 seconden in plaats van bijna een volle minuut.",
    "Er zat een fout in de configuratie, waardoor de server bij het opstarten steeds vastliep.",
    "Zal ik de wijzigingen samenvoegen met de hoofdtak, of wil je ze eerst zelf bekijken?",
];

/// The bake-off's French sentence and 4 more, as `DUTCH`.
pub const FRENCH: [&str; 5] = [
    "J'ai trouvé le bug et les tests passent à nouveau.",
    "La nouvelle version est prête, mais je voudrais d'abord mettre à jour la documentation.",
    "Le script tourne maintenant en 12 secondes au lieu d'une minute entière.",
    "Il y avait une erreur dans la configuration, et le serveur se bloquait à chaque démarrage.",
    "Veux-tu que je fusionne les modifications dans la branche principale, ou préfères-tu les relire d'abord ?",
];

/// The bake-off's Spanish and German sentences, and its sentence said in
/// Portuguese and Italian, each in the voice Kyutai's PyTorch speaks it in
/// for the references Task 4b-iii made of the four languages it converted
/// (`target/pocket-packs/scripts/pocket-reference.sh`).
#[cfg(target_os = "macos")]
pub const CONVERTED: [(Language, &str, &str); 4] = [
    (
        Language::Spanish,
        "lola",
        "Encontré el error y las pruebas vuelven a pasar.",
    ),
    (
        Language::Portuguese,
        "charles",
        "Encontrei o erro e os testes voltam a passar.",
    ),
    (
        Language::German,
        "juergen",
        "Ich habe den Fehler gefunden, und die Tests laufen wieder durch.",
    ),
    (
        Language::Italian,
        "giovanni",
        "Ho trovato l'errore e i test passano di nuovo.",
    ),
];

/// Kyutai's PyTorch clips of `CONVERTED`, beside the packs converted.
#[cfg(target_os = "macos")]
pub fn converted_references() -> PathBuf {
    target("pocket-packs").join("reference")
}

/// The repository's `target/<dir>`.
fn target(dir: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(dir)
}

/// A cache of links, read and never written: lineofflight's packs from
/// `target/pocket-packs/`, where they were converted; their ONNX bundles'
/// voices are Kyutai's files the conversion fetched.
pub fn linked() -> tempfile::TempDir {
    let packs = target("pocket-packs");
    let cache = tempfile::tempdir().unwrap();
    let at = |dir: &str| cache.path().join(dir);
    link(&packs.join("coreml"), &at(LINEOFFLIGHT_DIR));
    link(
        &packs.join("onnx/onnx"),
        &at(LINEOFFLIGHT_ONNX_DIR).join("onnx"),
    );
    let kyutai = packs.join("sources/kyutai/pocket-tts-without-voice-cloning/languages");
    for model in [
        "dutch",
        "french",
        "english_2026-10",
        "spanish",
        "portuguese",
        "german",
        "italian",
    ] {
        link(
            &kyutai.join(model).join("embeddings"),
            &at(LINEOFFLIGHT_ONNX_DIR).join("voices").join(model),
        );
    }
    cache
}

/// `at` as a link to the directory `to`.
fn link(to: &Path, at: &Path) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(to, at).unwrap();
}

/// `target/pocket-parakeet/<dir>`, made if it is not there.
pub fn out(dir: &str) -> PathBuf {
    let dir = target("pocket-parakeet").join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn write(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut wav = hound::WavWriter::create(path, spec).unwrap();
    for &s in samples {
        wav.write_sample(s).unwrap();
    }
    wav.finalize().unwrap();
}

pub fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |p, s| p.max(s.abs()))
}

/// The RMS of `samples`, in dB, for the level checks, which hold a
/// backend to Core ML or to Kyutai's own, on a Mac.
#[cfg(target_os = "macos")]
pub fn level(samples: &[f32]) -> f32 {
    20.0 * crate::engine::rms(samples).log10()
}

/// The middle of `values`.
#[cfg(target_os = "macos")]
pub fn middle(mut values: Vec<f32>) -> f32 {
    values.sort_by(f32::total_cmp);
    values[values.len() / 2]
}

/// A fetch that fetches nothing: each file in `cache` is checked against
/// its pin, as a fetch checks it, and a test reads the models alone.
pub fn pinned(cache: PathBuf) -> impl Fn(&[ModelFile]) -> Result<()> + Send + Sync + 'static {
    move |files| {
        for file in files {
            common::verify::verify(&cache.join(file.file.as_ref()), file.sha256, file.min_bytes)
                .context("a test fetches nothing")?;
        }
        Ok(())
    }
}
