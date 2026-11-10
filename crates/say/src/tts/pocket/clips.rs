//! What the ignored tests of each backend say, where they leave it, and
//! the cache they read: the bake-off's sentences and others, clips under
//! `target/pocket-parakeet/`, and links to the packs.

use super::SAMPLE_RATE;
use super::packs::{KOKORO_DIR, LINEOFFLIGHT_DIR, LINEOFFLIGHT_ONNX_DIR};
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
/// for the references (`scripts/pocket-reference.sh`'s).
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

/// The repository's `target/<dir>`.
pub fn target(dir: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(dir)
}

/// A cache of links, read and never written: lineofflight's packs from
/// `target/pocket-packs/`, where they were converted, their ONNX bundles'
/// voices Kyutai's files the conversion fetched; or, where that tree is
/// not, from voice's own cache, English's once `voice models speech
/// --fetch` has fetched it and another language's once voice has spoken
/// it. Kokoro's voices come from the cache either way, once voice has
/// spoken in them.
pub fn linked() -> tempfile::TempDir {
    linked_from(
        &target("pocket-packs"),
        &crate::models::cache_dir().unwrap(),
    )
}

/// As `linked`, from the conversion tree `packs` where it is, else from
/// whichever of lineofflight's two directories `cache` holds.
fn linked_from(packs: &Path, cache: &Path) -> tempfile::TempDir {
    let linked = tempfile::tempdir().unwrap();
    let at = |dir: &str| linked.path().join(dir);
    if cache.join(KOKORO_DIR).is_dir() {
        link(&cache.join(KOKORO_DIR), &at(KOKORO_DIR));
    }
    if !packs.is_dir() {
        for dir in [LINEOFFLIGHT_DIR, LINEOFFLIGHT_ONNX_DIR] {
            if cache.join(dir).is_dir() {
                link(&cache.join(dir), &at(dir));
            }
        }
        return linked;
    }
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
    linked
}

/// Fails unless `language`'s pack is whole in `cache`, a cache `linked`
/// made, naming where it is missing: a test fetches nothing, where say
/// would fetch it in the background and not speak.
pub fn whole(cache: &Path, language: Language) {
    let dir = super::packs::dir(cache, language).unwrap();
    // Where the links lead: the deepest of its directories that is there.
    let there = dir.ancestors().find(|d| d.exists()).unwrap();
    let real = std::fs::canonicalize(there)
        .unwrap()
        .join(dir.strip_prefix(there).unwrap());
    assert!(
        super::packs::all_in(cache, &super::packs::pack(language)),
        "Pocket's {} pack is missing from {}: voice fetches it the first time it speaks {0}",
        language.name(),
        real.display()
    );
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

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` at `dir/path`, its directories made.
    fn put(dir: &Path, path: &str, text: &str) {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(dir: &Path, path: &str) -> String {
        std::fs::read_to_string(dir.join(path)).unwrap()
    }

    #[test]
    fn the_conversion_tree_is_linked_where_it_is() {
        let packs = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        put(packs.path(), "coreml/v2.1/german/x", "converted");
        put(packs.path(), "onnx/onnx/german/y", "exported");
        put(
            packs.path(),
            "sources/kyutai/pocket-tts-without-voice-cloning/languages/german/embeddings/juergen.safetensors",
            "kyutai's",
        );
        put(
            cache.path(),
            &format!("{LINEOFFLIGHT_DIR}/v2.1/german/x"),
            "fetched",
        );
        put(
            cache.path(),
            &format!("{KOKORO_DIR}/german/af_heart.safetensors"),
            "kokoro's",
        );
        let linked = linked_from(packs.path(), cache.path());
        let linked = linked.path();
        assert_eq!(
            read(linked, &format!("{LINEOFFLIGHT_DIR}/v2.1/german/x")),
            "converted"
        );
        assert_eq!(
            read(linked, &format!("{KOKORO_DIR}/german/af_heart.safetensors")),
            "kokoro's",
            "Kokoro's voices are fetched, never converted"
        );
        assert_eq!(
            read(linked, &format!("{LINEOFFLIGHT_ONNX_DIR}/onnx/german/y")),
            "exported"
        );
        assert_eq!(
            read(
                linked,
                &format!("{LINEOFFLIGHT_ONNX_DIR}/voices/german/juergen.safetensors")
            ),
            "kyutai's"
        );
    }

    #[test]
    fn the_cache_is_linked_where_the_conversion_tree_is_not() {
        let root = tempfile::tempdir().unwrap();
        let packs = root.path().join("pocket-packs");
        let cache = root.path().join("cache");
        put(
            &cache,
            &format!("{LINEOFFLIGHT_DIR}/v2.1/german/x"),
            "fetched",
        );
        put(
            &cache,
            &format!("{LINEOFFLIGHT_DIR}/voices/german/juergen.safetensors"),
            "voice",
        );
        let linked = linked_from(&packs, &cache);
        let linked = linked.path();
        assert_eq!(
            read(linked, &format!("{LINEOFFLIGHT_DIR}/v2.1/german/x")),
            "fetched"
        );
        assert_eq!(
            read(
                linked,
                &format!("{LINEOFFLIGHT_DIR}/voices/german/juergen.safetensors")
            ),
            "voice"
        );
        assert!(
            !linked.join(LINEOFFLIGHT_ONNX_DIR).exists(),
            "a directory the cache lacks is not linked"
        );
        assert!(!linked.join(KOKORO_DIR).exists());
        put(
            &cache,
            &format!("{KOKORO_DIR}/german/af_heart.safetensors"),
            "kokoro's",
        );
        let linked = linked_from(&packs, &cache);
        assert_eq!(
            read(
                linked.path(),
                &format!("{KOKORO_DIR}/german/af_heart.safetensors")
            ),
            "kokoro's"
        );
        put(
            &cache,
            &format!("{LINEOFFLIGHT_ONNX_DIR}/onnx/german/y"),
            "fetched",
        );
        let linked = linked_from(&packs, &cache);
        assert_eq!(
            read(
                linked.path(),
                &format!("{LINEOFFLIGHT_ONNX_DIR}/onnx/german/y")
            ),
            "fetched"
        );
        assert!(!packs.exists(), "nothing is made where the tree is not");
    }

    #[test]
    fn a_pack_the_cache_lacks_fails_naming_its_path() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        std::fs::create_dir_all(cache.join(LINEOFFLIGHT_DIR)).unwrap();
        std::fs::create_dir_all(cache.join(LINEOFFLIGHT_ONNX_DIR)).unwrap();
        let linked = linked_from(&root.path().join("pocket-packs"), &cache);
        let missing = std::panic::catch_unwind(|| whole(linked.path(), Language::German))
            .expect_err("German is not in the cache");
        let message = missing
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        let dir = crate::tts::pocket::packs::dir(&cache, Language::German).unwrap();
        let dir = std::fs::canonicalize(&cache)
            .unwrap()
            .join(dir.strip_prefix(&cache).unwrap());
        assert!(message.contains("German"), "{message}");
        assert!(
            message.contains(&dir.display().to_string()),
            "{message} names {}",
            dir.display()
        );
    }
}
