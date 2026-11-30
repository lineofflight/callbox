//! A voice cloned from a recording, heard back by listen's Parakeet v3
//! beside Kyutai's own state of the voice from the same recording: Emma's
//! 10 s prompt and the state Kyutai's package made of it, in
//! `target/emma-clone/`.

mod common;

use common::sentences::{SENTENCES, read};
use common::{pinned, round_trip_on};
use say::clone::clone_from_samples;
use say::language::Language;
use say::tts::pocket::{Pocket, hub, packs, safetensors};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The repository's `target/emma-clone/<file>`.
fn emma(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/emma-clone")
        .join(file)
}

/// A cache of links to callbox's own, which a test reads and never writes:
/// lineofflight's packs, as `clips::linked` links them, and each file of
/// Mimi's encoder and the projections, so a file fetched would land here;
/// their directories empty where callbox's cache has none.
fn linked() -> tempfile::TempDir {
    let cache = say::models::cache_dir().unwrap();
    let linked = tempfile::tempdir().unwrap();
    for dir in [packs::LINEOFFLIGHT_DIR, packs::LINEOFFLIGHT_ONNX_DIR] {
        if cache.join(dir).is_dir() {
            link(&cache.join(dir), &linked.path().join(dir));
        }
    }
    for dir in [hub::ENCODER_DIR, hub::CLONE_DIR] {
        std::fs::create_dir(linked.path().join(dir)).unwrap();
        let Ok(files) = std::fs::read_dir(cache.join(dir)) else {
            continue;
        };
        for file in files {
            let file = file.unwrap();
            link(
                &file.path(),
                &linked.path().join(dir).join(file.file_name()),
            );
        }
    }
    linked
}

fn link(to: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    if to.is_dir() {
        std::os::windows::fs::symlink_dir(to, at).unwrap();
    } else {
        std::os::windows::fs::symlink_file(to, at).unwrap();
    }
}

/// A WAV file's samples, its rate and its channels.
fn wav(path: &Path) -> (Vec<f32>, u32, usize) {
    let mut wav = hound::WavReader::open(path).unwrap();
    let spec = wav.spec();
    assert_eq!(spec.sample_format, hound::SampleFormat::Int);
    let full = (1u64 << (spec.bits_per_sample - 1)) as f32;
    let samples = wav
        .samples::<i32>()
        .map(|s| s.unwrap() as f32 / full)
        .collect();
    (samples, spec.sample_rate, usize::from(spec.channels))
}

/// How far `ours` is from `theirs`, K and V of every layer, as a share of
/// `theirs`'s level, over the positions both hold.
fn apart(ours: &Path, theirs: &Path) -> (usize, usize, f64) {
    let read = |path: &Path| safetensors::snapshot(&std::fs::read(path).unwrap()).unwrap();
    let (ours, theirs) = (read(ours), read(theirs));
    let (mut off, mut level) = (0f64, 0f64);
    for ((k, v), (tk, tv)) in ours.layers.iter().zip(&theirs.layers) {
        for (a, b) in k.iter().zip(tk).chain(v.iter().zip(tv)) {
            off += f64::from(a - b).powi(2);
            level += f64::from(*b).powi(2);
        }
    }
    (ours.positions, theirs.positions, (off / level).sqrt())
}

#[test]
#[ignore = "needs Mimi's encoder and English's projection in the cache, as a callbox clone leaves them, English's pack and listen's model"]
fn a_clone_of_emma_is_heard_about_as_well_as_kyutai_s_state() {
    let cache = linked();
    let voices = tempfile::tempdir().unwrap();
    let (samples, rate, channels) = wav(&emma("emma-prompt-10s.wav"));
    let started = Instant::now();
    // No token: an encoder in the cache that fails its pins is an error,
    // never a fetch.
    let made = clone_from_samples(
        cache.path(),
        voices.path(),
        "emma-clone",
        &samples,
        rate,
        channels,
        None,
        &mut |line| eprintln!("{line}"),
    )
    .unwrap();
    let took = started.elapsed();
    eprintln!(
        "cloned {:.2} s of speech in {took:.2?}: {:?}",
        made.seconds, made.languages
    );
    assert!(made.languages.contains(&Language::English));
    let reference = voices.path().join("emma-ref");
    std::fs::create_dir(&reference).unwrap();
    let kyutai = emma("states-10s/english_2026-10.safetensors");
    std::fs::copy(&kyutai, reference.join("english_2026-10.safetensors")).unwrap();
    let (positions, theirs, off) = apart(&made.dir.join("english_2026-10.safetensors"), &kyutai);
    eprintln!(
        "the clone's English state: {positions} positions against Kyutai's {theirs}, {:.3}% apart",
        100.0 * off
    );
    assert_eq!(say::voices::scan(voices.path()), 2);
    let pocket = Pocket::load(cache.path(), pinned(cache.path().to_path_buf()))
        .unwrap()
        .with_user_voices(voices.path().to_path_buf());
    let voice = |id| say::voices::find(id).unwrap();
    let ours = round_trip_on(
        &pocket,
        voice("emma-clone"),
        Language::English,
        "en_emma-clone",
        &SENTENCES,
        read,
    );
    let kyutai = round_trip_on(
        &pocket,
        voice("emma-ref"),
        Language::English,
        "en_emma-ref",
        &SENTENCES,
        read,
    );
    eprintln!(
        "Emma cloned by callbox: {:.2}% of words misheard; by Kyutai's package: {:.2}%",
        100.0 * ours,
        100.0 * kyutai
    );
    assert!(
        ours <= kyutai + 0.02,
        "{:.2}% against {:.2}%",
        100.0 * ours,
        100.0 * kyutai
    );
}
