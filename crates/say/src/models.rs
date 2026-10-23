//! Model files live in the OS cache directory, downloaded on first run.
//! Single binary means one executable, not one file. A voice first needed
//! later, such as a project's, downloads when it first speaks, and the
//! Japanese dictionary when Japanese is first spoken.

use crate::voices::Voice;
use anyhow::{Context, bail};
use reqwest::StatusCode;
use reqwest::header::RANGE;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct ModelFile {
    pub name: &'static str,
    pub file: Cow<'static, str>,
    pub url: Cow<'static, str>,
    pub sha256: &'static str,
    pub min_bytes: u64,
}

/// The models every voice shares on Linux and Windows, where ONNX Runtime
/// speaks; a Mac fetches the Core ML chain instead (`coreml_files`). The
/// voice itself is `voice_model`. Each link names the revision its hash
/// was taken from, so a file replaced upstream can't break a first start;
/// a newer model is a new release.
pub const MODELS: [ModelFile; 1] = [ModelFile {
    // fp16 emits NaN for ordinary text (e.g. "Testing psst.", "Sure, I
    // can help with that.") often enough to be a real hazard, not a
    // corner case; fp32 was clean on every phrase tried.
    name: "kokoro",
    file: Cow::Borrowed("kokoro-v1.0-fp32.onnx"),
    url: Cow::Borrowed(
        "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/1939ad2a8e416c0acfeecc08a694d14ef25f2231/onnx/model.onnx",
    ),
    sha256: "8fbea51ea711f2af382e88c833d9e288c6dc82ce5e98421ea61c058ce21a34cb",
    min_bytes: 300_000_000,
}];

/// A Kokoro voice's style table, cached as `kokoro-voice-<id>.bin`.
pub fn voice_model(voice: &Voice) -> ModelFile {
    ModelFile {
        name: "voice",
        file: format!("kokoro-voice-{}.bin", voice.id).into(),
        url: format!(
            "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/1939ad2a8e416c0acfeecc08a694d14ef25f2231/voices/{}.bin",
            voice.id
        )
        .into(),
        sha256: voice.sha256,
        min_bytes: voice.bytes,
    }
}

/// Whether say speaks through Core ML here, on the Neural Engine, and so
/// fetches its chain instead of the ONNX model: on a Mac. The ONNX engine
/// is still built there, for the round trips to hold it to its rates
/// when its model is in the cache.
pub const COREML_HERE: bool = cfg!(target_os = "macos");

/// The directory in the cache that holds the Core ML chain, named for the
/// Hugging Face repository it comes from.
pub const COREML_DIR: &str = "kokoro-82m-coreml";

/// The revision of `FluidInference/kokoro-82m-coreml` the chain's hashes
/// were taken from.
const COREML_REVISION: &str = "e61d9ee79a01ad4ebf6b3d8bcfe2a03f6b8da105";

/// The chain's compiled models in the order they run (see `tts::coreml`).
/// Prosody, Noise and the Tail are the `_v2` exports FluidAudio loads:
/// the prosody computed in fp32, whose fp16 export spoiled the first words
/// of a long sentence; the noise's phase corrected; the inverse STFT
/// normalised to the reference's level.
pub const COREML_STAGES: [&str; 7] = [
    "KokoroAlbert.mlmodelc",
    "KokoroPostAlbert.mlmodelc",
    "KokoroAlignment.mlmodelc",
    "KokoroProsody_v2.mlmodelc",
    "KokoroNoise_v2.mlmodelc",
    "KokoroVocoder.mlmodelc",
    "KokoroTail_v2.mlmodelc",
];

/// Every file of the chain under `COREML_DIR`, with its sha256 and size
/// at `COREML_REVISION`.
#[rustfmt::skip]
const COREML_FILES: [(&str, &str, u64); 28] = [
    ("KokoroAlbert.mlmodelc/analytics/coremldata.bin", "14a61873d8759a38b79c93f9021ae865f408f56301209a0168dbfc2283265ccd", 243),
    ("KokoroAlbert.mlmodelc/coremldata.bin", "70b6d2f8429229f6800dda9480341669f7ac0eabf05a82934d8632ab2b4b63a6", 433),
    ("KokoroAlbert.mlmodelc/model.mil", "2038154d06a20e399a8ae35ec5c9242702cb23db8dd24dde7679cd53708e4eae", 101_485),
    ("KokoroAlbert.mlmodelc/weights/weight.bin", "36089a39359b800d3e2c60e5e8ac9217d8f2d1010a8b9273192290e621f1fabc", 5_718_848),
    ("KokoroPostAlbert.mlmodelc/analytics/coremldata.bin", "6640044c875505382edbc361cdd56f3f1c30f082953e0f9473a31ae3f71e6c43", 243),
    ("KokoroPostAlbert.mlmodelc/coremldata.bin", "86de3ab0c1e8c6f8842b57bc24695a5099590c49b864e3fa2737b1fb5b15ba3b", 556),
    ("KokoroPostAlbert.mlmodelc/model.mil", "450b73a3b179e1702e7b2210bad008eac20d58b2d6076e3c2de76290a66e5fef", 60_047),
    ("KokoroPostAlbert.mlmodelc/weights/weight.bin", "e4f300a23cc2e05d38680d9fc94681cc722d445076d1d248f83255122ba091c8", 13_806_464),
    ("KokoroAlignment.mlmodelc/analytics/coremldata.bin", "f6074d1039a9151d0f97dc6ec9ee0cd9c7b865f1af646d718ab38b659fa84f3f", 243),
    ("KokoroAlignment.mlmodelc/coremldata.bin", "9a0fb4a536f665a052914d7f17b0e6ac80a3614f702e4be87ac0302c1143a4ea", 484),
    ("KokoroAlignment.mlmodelc/model.mil", "eb3a618bda0cdf95cdffab586ef5c76333d0d0a1dcb881190b3ef414f3421b3e", 8_194),
    ("KokoroAlignment.mlmodelc/weights/weight.bin", "2e7d69128b59d615fc3d3cf85637a687235fc086b1eb136359adb11a61615f6b", 4_128),
    ("KokoroProsody_v2.mlmodelc/analytics/coremldata.bin", "804d7d2e9a8fed345cedb57da61bd27fdd95db22a070cfa7d42ccd4f8e80a443", 243),
    ("KokoroProsody_v2.mlmodelc/coremldata.bin", "db8776a4896f690fd254cdb68a4551c168411c9b3fb98219630215bc3c357986", 421),
    ("KokoroProsody_v2.mlmodelc/model.mil", "e6acad9f44d70b1dba0aea6a5d25ee4edf68fe8f2933399ee81f70ace61cbc8b", 73_353),
    ("KokoroProsody_v2.mlmodelc/weights/weight.bin", "70eea4cd2523992fa1fea840e31ab6f4fdd69c1598e220985a2ae6ea5da1e944", 8_513_664),
    ("KokoroNoise_v2.mlmodelc/analytics/coremldata.bin", "53af6bf61482f6002bdb6e3a62f30774cde6e96411aebd888222a34b369f3d04", 243),
    ("KokoroNoise_v2.mlmodelc/coremldata.bin", "9911047f924b41f8b92811c32c50b7c718bd7b0c14842b3bc1b66b9ffe341a19", 440),
    ("KokoroNoise_v2.mlmodelc/model.mil", "60233949d896f15ef38aea19afda558935d7569fa77a3ca4babddd3ffe845a36", 93_152),
    ("KokoroNoise_v2.mlmodelc/weights/weight.bin", "1102fc2d31dfcfe3de3978a4c78b65202ff8b0a4d55a9304213bd4e8bda66bc2", 4_580_160),
    ("KokoroVocoder.mlmodelc/analytics/coremldata.bin", "1cc4f1e6436597c6d458a845570d9d0ace458813ff90f225d08e0e713496b463", 243),
    ("KokoroVocoder.mlmodelc/coremldata.bin", "71bac80d2f2f077fefc0d66cdc39c0faaa96540b3a6149093ef29de01b1f8764", 626),
    ("KokoroVocoder.mlmodelc/model.mil", "52f2febec45094e78a5948a3a47f023be8fc57cfd48cc99e8d4c358a13674ef2", 309_000),
    ("KokoroVocoder.mlmodelc/weights/weight.bin", "6d1f96eb50218ab687b12d6d862d2ae854c12b7165c3cd9b6b5cef261ef02ff1", 48_889_920),
    ("KokoroTail_v2.mlmodelc/analytics/coremldata.bin", "a06e4b91c2b8a8be3ff701558a5f1f6484921f948202663fe6df78f248d42222", 243),
    ("KokoroTail_v2.mlmodelc/coremldata.bin", "527271f6df56cc308a5f89374c92108aef7b837ab15f0ba4900d555588dbd905", 392),
    ("KokoroTail_v2.mlmodelc/model.mil", "b0b8fd573bac76ba7eb85730eeb25538fc7f1c666ecbf939fd4b3a4ad4495ad7", 7_014),
    ("KokoroTail_v2.mlmodelc/weights/weight.bin", "8ede31ec20df7d86a124287ac12d13507651e2a693e9d4f35f0e7f92cba422c7", 81_088),
];

/// The Core ML chain, file by file, fetched and verified like every model:
/// Kokoro, as a Mac has it.
pub fn coreml_files() -> Vec<ModelFile> {
    COREML_FILES
        .iter()
        .map(|&(path, sha256, bytes)| ModelFile {
            name: "kokoro",
            file: format!("{COREML_DIR}/{path}").into(),
            url: format!(
                "https://huggingface.co/FluidInference/kokoro-82m-coreml/resolve/{COREML_REVISION}/ANE/{path}"
            )
            .into(),
            sha256,
            min_bytes: bytes,
        })
        .collect()
}

/// Whether every file of the Core ML chain is in the cache directory
/// `dir`.
pub fn coreml_present(dir: &Path) -> bool {
    coreml_files()
        .iter()
        .all(|f| dir.join(f.file.as_ref()).is_file())
}

/// Every file say needs to speak with `voice`: Kokoro as this system runs
/// it, and the voice.
pub fn required(voice: &Voice) -> Vec<ModelFile> {
    let mut files = if COREML_HERE {
        coreml_files()
    } else {
        MODELS.to_vec()
    };
    files.push(voice_model(voice));
    files
}

/// What `voice models` and the Status tab list: each model `voice` needs
/// by its name, once; where it is under `dir`, a directory for one of
/// many files; and whether all of it is there.
pub fn listed(voice: &Voice, dir: &Path) -> Vec<(&'static str, PathBuf, bool)> {
    listed_from(&required(voice), dir)
}

fn listed_from(files: &[ModelFile], dir: &Path) -> Vec<(&'static str, PathBuf, bool)> {
    let mut rows: Vec<(&'static str, PathBuf, bool)> = Vec::new();
    for model in files {
        let file = Path::new(model.file.as_ref());
        let present = dir.join(file).is_file();
        match rows.iter_mut().find(|(name, ..)| *name == model.name) {
            Some(row) => row.2 &= present,
            None => {
                let shown = file
                    .components()
                    .next()
                    .map_or(file, |c| Path::new(c.as_os_str()));
                rows.push((model.name, dir.join(shown), present));
            }
        }
    }
    rows
}

/// `(new file name, old upstream file name)`. Renamed in place so a cache
/// filled before file names were made explicit does not re-download.
const LEGACY_NAMES: [(&str, &str); 2] = [
    ("kokoro-v1.0-fp32.onnx", "model.onnx"),
    ("kokoro-voice-bf_emma.bin", "bf_emma.bin"),
];

/// voice's cache directory (see `common::paths`), where the models are.
pub fn cache_dir() -> anyhow::Result<PathBuf> {
    Ok(common::paths::cache_dir())
}

/// Where the ONNX model `name` (`kokoro`) is cached. On a Mac nothing
/// fetches it; the round trips run on it there with `SAY_ENGINE=onnx`
/// when it has been put there.
pub fn path(name: &str) -> anyhow::Result<PathBuf> {
    let model = MODELS
        .iter()
        .find(|m| m.name == name)
        .with_context(|| format!("unknown model {name}"))?;
    Ok(cache_dir()?.join(model.file.as_ref()))
}

/// Where `voice` is cached.
pub fn voice_path(voice: &Voice) -> anyhow::Result<PathBuf> {
    Ok(cache_dir()?.join(voice_model(voice).file.as_ref()))
}

/// Renames files left by a cache filled before file names were made
/// explicit. Only runs when the new name is missing, so it never clobbers a
/// fresh download.
fn migrate_legacy_names(dir: &Path) {
    for (new_name, old_name) in LEGACY_NAMES {
        let new_path = dir.join(new_name);
        let old_path = dir.join(old_name);
        if !new_path.exists()
            && old_path.exists()
            && let Err(e) = std::fs::rename(&old_path, &new_path)
        {
            tracing::warn!(
                "migrate {} to {}: {e:#}",
                old_path.display(),
                new_path.display()
            );
        }
    }
}

pub fn verify(path: &Path, expected_sha256: &str, min_bytes: u64) -> anyhow::Result<()> {
    let meta = std::fs::metadata(path).with_context(|| format!("{} is missing", path.display()))?;
    if meta.len() < min_bytes {
        bail!(
            "{} is {} bytes, expected at least {}",
            path.display(),
            meta.len(),
            min_bytes
        );
    }
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = hex::encode(hasher.finalize());
    if actual != expected_sha256 {
        bail!(
            "{} sha256 {} does not match {}",
            path.display(),
            actual,
            expected_sha256
        );
    }
    Ok(())
}

/// Download every model `voice` needs that is missing or fails
/// verification. Other voices already cached are left alone. Call from
/// `voice models` or before the runtime starts.
pub async fn ensure_all(
    voice: &Voice,
    progress: &mut (dyn FnMut(&str, u64, Option<u64>) + Send),
) -> anyhow::Result<()> {
    let dir = cache_dir()?;
    std::fs::create_dir_all(&dir)?;
    migrate_legacy_names(&dir);
    let client = reqwest::Client::new();
    for model in required(voice) {
        ensure_file(&client, &dir, &model, progress).await?;
    }
    let stale_vocab = dir.join("config.json");
    if stale_vocab.exists()
        && let Err(e) = std::fs::remove_file(&stale_vocab)
    {
        tracing::warn!("remove stale {}: {e:#}", stale_vocab.display());
    }
    Ok(())
}

/// Where `voice` is cached, downloading it first, verified like every
/// model, when it is missing or fails verification. For a voice first
/// needed after startup, such as a project's; the download is logged and
/// gives up after a minute.
pub async fn ensure_voice(voice: &Voice) -> anyhow::Result<PathBuf> {
    let dir = cache_dir()?;
    let model = voice_model(voice);
    let target = dir.join(model.file.as_ref());
    if verify(&target, model.sha256, model.min_bytes).is_ok() {
        return Ok(target);
    }
    tracing::info!("downloading voice {}", voice.id);
    std::fs::create_dir_all(&dir)?;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .build()?;
    ensure_file(&client, &dir, &model, &mut |_, _, _| {}).await?;
    tracing::info!("voice {} ready", voice.id);
    Ok(target)
}

/// naist-jdic as jpreprocess 0.15 builds it, the dictionary Japanese is
/// read with: a gzipped tar of one `naist-jdic` directory, 76 MB unpacked.
pub const DICTIONARY: ModelFile = ModelFile {
    name: "naist-jdic",
    file: Cow::Borrowed("naist-jdic-jpreprocess-0.15.0.tar.gz"),
    url: Cow::Borrowed(
        "https://github.com/jpreprocess/jpreprocess/releases/download/v0.15.0/naist-jdic-jpreprocess.tar.gz",
    ),
    sha256: "8a930bbc57bf4adcf521d53544c7dc9ab8ab3aa997a591b1b1608dc5539017b8",
    min_bytes: 28_668_638,
};

/// Where `DICTIONARY` unpacks, named for the jpreprocess that reads it.
const DICTIONARY_DIR: &str = "naist-jdic-0.15.0";

/// The dictionary's directory in the cache, unpacked there or not yet:
/// `voice models` reads it as present or missing.
pub fn dictionary_dir() -> anyhow::Result<PathBuf> {
    Ok(cache_dir()?.join(DICTIONARY_DIR))
}

/// The dictionary's licence notices, which the archive lacks, kept beside
/// it as `NOTICE.txt`.
const DICTIONARY_NOTICE: &str = include_str!("../assets/jpreprocess/NOTICE-naist-jdic.txt");

/// The Japanese dictionary's directory, downloaded, verified and unpacked
/// first when it is missing, as `voice models` fetches it. The download
/// gives up after 5 minutes.
pub async fn ensure_dictionary(
    progress: &mut (dyn FnMut(&str, u64, Option<u64>) + Send),
) -> anyhow::Result<PathBuf> {
    fetch_dictionary(&cache_dir()?, &DICTIONARY, progress).await
}

/// As `ensure_dictionary`, for the dictionary `model` is the archive of,
/// in `dir`. One lock is held from the download to the unpacked directory,
/// so a second fetcher running at once (`voice models` beside the daemon)
/// waits for the first's whole directory instead of unpacking over it in
/// the staging directory they share.
async fn fetch_dictionary(
    dir: &Path,
    model: &ModelFile,
    progress: &mut (dyn FnMut(&str, u64, Option<u64>) + Send),
) -> anyhow::Result<PathBuf> {
    let target = dir.join(DICTIONARY_DIR);
    if target.is_dir() {
        return Ok(target);
    }
    std::fs::create_dir_all(dir)?;
    // Its own file, never renamed or removed, unlike the archive's part
    // file: a lock on a file that moves no longer guards its old path.
    let _lock = lock_part(&dir.join(format!("{DICTIONARY_DIR}.lock")))?;
    // The other fetcher may have finished while this one waited.
    if target.is_dir() {
        return Ok(target);
    }
    tracing::info!("downloading the Japanese dictionary");
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(300))
        .build()?;
    ensure_file(&client, dir, model, progress).await?;
    let archive = dir.join(model.file.as_ref());
    let target = unpack(&archive, dir)?;
    if let Err(e) = std::fs::remove_file(&archive) {
        tracing::warn!("remove {}: {e:#}", archive.display());
    }
    tracing::info!("Japanese dictionary ready");
    Ok(target)
}

/// As `ensure_dictionary`, on a runtime of its own, for a thread outside
/// any, such as the one Japanese loads its dictionary on. Blocks.
pub fn dictionary() -> anyhow::Result<PathBuf> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(ensure_dictionary(&mut |_, _, _| {}))
}

/// Unpacks the dictionary `archive` into `dir` by way of a staging
/// directory, so its own appears only once complete, notices and all.
/// Every release of it is a gzipped tar, which the `tar` that macOS, Linux
/// and Windows ship unpacks, so no crate is needed to.
fn unpack(archive: &Path, dir: &Path) -> anyhow::Result<PathBuf> {
    let staging = dir.join(format!("{DICTIONARY_DIR}.part"));
    let unpacked = (|| {
        if staging.exists() {
            std::fs::remove_dir_all(&staging)?;
        }
        std::fs::create_dir_all(&staging)?;
        // Safe as long as the archive is the pinned one, its hash checked,
        // and tar keeps its default of refusing absolute and `..` paths,
        // as bsdtar and GNU tar do.
        let tar = tar()?;
        // Named from `dir`, where both are as a rule: Windows' tar takes
        // its arguments in the system's code page, which the path of a
        // profile need not fit, and these names always do.
        let here = |path: &'_ Path| path.strip_prefix(dir).unwrap_or(path).to_path_buf();
        let ran = std::process::Command::new(&tar)
            .current_dir(dir)
            .arg("-xzf")
            .arg(here(archive))
            .arg("-C")
            .arg(here(&staging))
            .output()
            .with_context(|| format!("run {}", tar.display()))?;
        if !ran.status.success() {
            // What tar said, which a daemon nobody sees would lose.
            let said = String::from_utf8_lossy(&ran.stderr);
            let said = match said.trim() {
                "" => ran.status.to_string(),
                said => said.to_string(),
            };
            bail!("tar could not unpack {}: {said}", archive.display());
        }
        let unpacked = staging.join("naist-jdic");
        std::fs::write(unpacked.join("NOTICE.txt"), DICTIONARY_NOTICE)?;
        let target = dir.join(DICTIONARY_DIR);
        std::fs::rename(&unpacked, &target)?;
        anyhow::Ok(target)
    })();
    if staging.exists()
        && let Err(e) = std::fs::remove_dir_all(&staging)
    {
        tracing::warn!("remove {}: {e:#}", staging.display());
    }
    unpacked
}

/// The `tar` that unpacks the dictionary: see `tar_on`.
fn tar() -> anyhow::Result<PathBuf> {
    #[cfg(windows)]
    let own = crate::windows::system("tar.exe");
    #[cfg(not(windows))]
    let own = None;
    tar_on(cfg!(windows), own)
}

/// The `tar` to run: whichever `PATH` finds, but on Windows only `own`,
/// the one in its system directory, by its full path. From Git Bash,
/// which Claude Code runs in there, `PATH` finds GNU tar first, and that
/// takes the `C:` of a path for a host; so without `own` there is none.
fn tar_on(windows: bool, own: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    match (windows, own) {
        (false, _) => Ok("tar".into()),
        (true, Some(own)) => Ok(own),
        (true, None) => bail!(
            "Windows did not say where its system directory is, so there is no tar.exe to run"
        ),
    }
}

/// Downloads `model` into `dir` unless a copy that passes verification is
/// already there. An exclusive lock on the `.part` file, or on Windows on
/// a file beside it (see `lock_file`), makes this safe against a second
/// downloader of the same model running at once (`voice models` racing
/// the daemon's own first download): the second waits for the first to
/// finish, then finds the finished, verified file instead of also
/// downloading it. A download that was cut off is resumed from its
/// `.part` file, and the whole file verified as ever.
async fn ensure_file(
    client: &reqwest::Client,
    dir: &Path,
    model: &ModelFile,
    progress: &mut (dyn FnMut(&str, u64, Option<u64>) + Send),
) -> anyhow::Result<()> {
    ensure_on(cfg!(windows), client, dir, model, progress).await
}

/// Downloads each of `files` into the cache directory that is missing
/// there or fails verification, resuming a download cut off, as
/// `ensure_all` does for Kokoro: Pocket's packs and voices, say.
pub async fn ensure(
    files: &[ModelFile],
    progress: &mut (dyn FnMut(&str, u64, Option<u64>) + Send),
) -> anyhow::Result<()> {
    let dir = cache_dir()?;
    // No whole-transfer limit, as a pack is hundreds of MB, but a stall of
    // a minute fails it, so it is tried again rather than waited on.
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(60))
        .build()?;
    for file in files {
        ensure_file(&client, &dir, file, progress).await?;
    }
    Ok(())
}

/// As `ensure_file`, locking as Windows does when `windows`.
async fn ensure_on(
    windows: bool,
    client: &reqwest::Client,
    dir: &Path,
    model: &ModelFile,
    progress: &mut (dyn FnMut(&str, u64, Option<u64>) + Send),
) -> anyhow::Result<()> {
    let target = dir.join(model.file.as_ref());
    if common::verify::verify(&target, model.sha256, model.min_bytes).is_ok() {
        return Ok(());
    }
    // A file of a model of many lives in a directory of its own.
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let partial = target.with_extension("part");
    // Held for the rest of this call; dropping it (including on an
    // early return) releases the lock.
    let _lock = lock_part(&lock_file(&partial, windows))?;
    // The other downloader may have finished, and renamed the part
    // file away, while this one waited for the lock.
    if common::verify::verify(&target, model.sha256, model.min_bytes).is_ok() {
        return Ok(());
    }
    // A download that was cut off left its bytes in the part file, and
    // this one carries on after them. If the whole then fails
    // verification they were not this file's, and it is fetched again
    // from 0, once: over the part file, which the lock guards.
    let have = std::fs::metadata(&partial).map(|m| m.len()).unwrap_or(0);
    download(client, model, &partial, have, progress).await?;
    let mut verified = common::verify::verify(&partial, model.sha256, model.min_bytes);
    if have > 0 && verified.is_err() {
        tracing::warn!(
            "the resumed download of {} failed verification; fetching it again from 0",
            model.name
        );
        download(client, model, &partial, 0, progress).await?;
        verified = common::verify::verify(&partial, model.sha256, model.min_bytes);
    }
    verified.with_context(|| {
        format!(
            "downloaded {} failed verification; delete it and retry",
            model.name
        )
    })?;
    std::fs::rename(&partial, &target)?;
    Ok(())
}

/// The file a download into `partial` locks: the part file itself, or on
/// Windows a `.lock` file beside it, never renamed or removed. A lock
/// there keeps every other handle from the file's bytes, the one
/// `download` writes them through included.
fn lock_file(partial: &Path, windows: bool) -> PathBuf {
    if windows {
        partial.with_extension("lock")
    } else {
        partial.to_path_buf()
    }
}

/// Exclusively, and blockingly, locks `path`'s file, creating it empty
/// first if it does not exist, so at most one download of it, or of what
/// it stands for, runs at a time. Released when the returned handle is
/// dropped.
#[cfg(unix)]
fn lock_part(path: &Path) -> anyhow::Result<std::fs::File> {
    use std::os::unix::io::AsRawFd;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .with_context(|| format!("open {}", path.display()))?;
    // SAFETY: `file`'s descriptor is valid for the call, which only
    // blocks this thread until the lock is free; it never touches the
    // file's contents.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
        bail!(
            "lock {}: {}",
            path.display(),
            std::io::Error::last_os_error()
        );
    }
    Ok(file)
}

/// As above, with the lock std takes where there is no `flock`. On
/// Windows it is mandatory, so `path` is never a file anything reads or
/// writes: see `lock_file`.
#[cfg(not(unix))]
fn lock_part(path: &Path) -> anyhow::Result<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .with_context(|| format!("open {}", path.display()))?;
    if let Err(e) = file.lock() {
        bail!("lock {}: {e}", path.display());
    }
    Ok(file)
}

/// Fetches `model` into `to`, which already holds its first `from` bytes,
/// asking for the rest only. A server with nothing after them answers 416,
/// and `to` is left as it is; one that ignores `Range` answers 200 with
/// the whole file, which replaces them.
async fn download(
    client: &reqwest::Client,
    model: &ModelFile,
    to: &Path,
    from: u64,
    progress: &mut (dyn FnMut(&str, u64, Option<u64>) + Send),
) -> anyhow::Result<()> {
    let mut request = client.get(model.url.as_ref());
    if from > 0 {
        request = request.header(RANGE, format!("bytes={from}-"));
    }
    let resp = request.send().await?;
    if from > 0 && resp.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        return Ok(());
    }
    let mut resp = resp.error_for_status()?;
    let mut done = match resp.status() {
        StatusCode::PARTIAL_CONTENT => from,
        _ => 0,
    };
    let total = resp.content_length().map(|rest| done + rest);
    let mut file = if done > 0 {
        std::fs::OpenOptions::new().append(true).open(to)?
    } else {
        std::fs::File::create(to)?
    };
    while let Some(chunk) = resp.chunk().await? {
        file.write_all(&chunk)?;
        done += chunk.len() as u64;
        progress(model.name, done, total);
    }
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::Barrier;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Serves `body` over HTTP to every connection it accepts, counting
    /// how many it handled.
    struct TestServer {
        port: u16,
        requests: Arc<AtomicUsize>,
        /// The byte each request asked to start from with `Range`, if it
        /// did.
        asked: Arc<Mutex<Vec<Option<usize>>>>,
    }

    impl TestServer {
        /// Always answers with the whole body, as a server that ignores
        /// `Range`.
        fn start(body: Vec<u8>) -> Self {
            Self::serve(body, false, None)
        }

        /// Answers a `Range` with the rest of the body from there when
        /// `ranged`, as the model hosts do, and hangs up `cut` bytes into
        /// its first answer's body.
        fn serve(body: Vec<u8>, ranged: bool, cut: Option<usize>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let requests = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&requests);
            let asked = Arc::new(Mutex::new(Vec::new()));
            let noted = Arc::clone(&asked);
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let first = counted.fetch_add(1, Ordering::SeqCst) == 0;
                    let (body, noted) = (body.clone(), Arc::clone(&noted));
                    std::thread::spawn(move || {
                        let mut buf = [0u8; 4096];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let request = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                        let from = request.lines().find_map(|line| {
                            let from = line.strip_prefix("range: bytes=")?;
                            from.strip_suffix('-')?.parse::<usize>().ok()
                        });
                        noted.lock().unwrap().push(from);
                        let (status, rest) = match from.filter(|_| ranged) {
                            Some(from) if from >= body.len() => {
                                ("416 Range Not Satisfiable", &[][..])
                            }
                            Some(from) => ("206 Partial Content", &body[from..]),
                            None => ("200 OK", &body[..]),
                        };
                        let head = format!(
                            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            rest.len()
                        );
                        let sent = cut
                            .filter(|_| first)
                            .map_or(rest.len(), |n| n.min(rest.len()));
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&rest[..sent]);
                    });
                }
            });
            Self {
                port,
                requests,
                asked,
            }
        }

        fn asked(&self) -> Vec<Option<usize>> {
            self.asked.lock().unwrap().clone()
        }
    }

    /// `body` as the model the server on `port` serves, pinned to its
    /// hash.
    fn pinned(file: &'static str, port: u16, body: &[u8]) -> ModelFile {
        ModelFile {
            name: "test",
            file: Cow::Borrowed(file),
            url: format!("http://127.0.0.1:{port}/{file}").into(),
            sha256: Box::leak(hex::encode(Sha256::digest(body)).into_boxed_str()),
            min_bytes: body.len() as u64,
        }
    }

    /// What the resuming tests download.
    fn body() -> Vec<u8> {
        (0..200_000u32).map(|i| (i % 251) as u8).collect()
    }

    /// `ensure` for `model` in `dir`, with every progress report it made.
    fn fetch(dir: &Path, model: &ModelFile) -> anyhow::Result<Vec<(u64, Option<u64>)>> {
        fetch_on(cfg!(windows), dir, model)
    }

    /// As `fetch`, locking as Windows does when `windows`.
    fn fetch_on(
        windows: bool,
        dir: &Path,
        model: &ModelFile,
    ) -> anyhow::Result<Vec<(u64, Option<u64>)>> {
        let mut reports = Vec::new();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(ensure_on(
                windows,
                &reqwest::Client::new(),
                dir,
                model,
                &mut |_, done, total| reports.push((done, total)),
            ))?;
        Ok(reports)
    }

    #[test]
    fn two_downloaders_of_the_same_model_do_not_corrupt_each_other() {
        race(cfg!(windows));
    }

    /// As on Windows, where a lock on the part file would keep the
    /// download itself from writing it.
    #[test]
    fn two_downloaders_locking_beside_the_part_file_do_not_corrupt_each_other() {
        assert_eq!(
            race(true),
            ["race-test.bin", "race-test.lock"],
            "the lock stays, and the part file is gone"
        );
    }

    #[test]
    fn a_download_locks_its_part_file_or_on_windows_a_file_beside_it() {
        let part = Path::new("cache").join("kokoro-v1.0-fp32.part");
        assert_eq!(lock_file(&part, false), part);
        assert_eq!(
            lock_file(&part, true),
            Path::new("cache").join("kokoro-v1.0-fp32.lock")
        );
    }

    /// The lock beside it leaves the part file as the last download did.
    #[test]
    fn a_download_locked_beside_its_part_file_carries_on_from_it() {
        let dir = tempfile::tempdir().unwrap();
        let body = body();
        let server = TestServer::serve(body.clone(), true, None);
        let model = pinned("beside.bin", server.port, &body);
        std::fs::write(dir.path().join("beside.part"), &body[..1000]).unwrap();

        fetch_on(true, dir.path(), &model).unwrap();

        assert_eq!(std::fs::read(dir.path().join("beside.bin")).unwrap(), body);
        assert_eq!(server.asked(), [Some(1000)], "the rest only");
        assert_eq!(names(dir.path()), ["beside.bin", "beside.lock"]);
    }

    /// Two threads racing `ensure` for the same model, locking as
    /// Windows does when `windows`, must not both truncate the same
    /// `.part` file: the second should wait for the first, then find the
    /// finished, verified download rather than fetching it again. What
    /// they leave behind.
    fn race(windows: bool) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let sha256 = hex::encode(Sha256::digest(&body));
        let server = TestServer::start(body.clone());
        let model = ModelFile {
            name: "race-test",
            file: Cow::Borrowed("race-test.bin"),
            url: format!("http://127.0.0.1:{}/model.bin", server.port).into(),
            sha256: Box::leak(sha256.into_boxed_str()),
            min_bytes: body.len() as u64,
        };

        let barrier = Arc::new(Barrier::new(2));
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let dir = dir.path().to_path_buf();
                let model = model.clone();
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap();
                    let client = reqwest::Client::new();
                    barrier.wait();
                    rt.block_on(ensure_on(windows, &client, &dir, &model, &mut |_, _, _| {}))
                })
            })
            .collect();

        for h in handles {
            h.join().unwrap().unwrap();
        }

        let target = dir.path().join("race-test.bin");
        assert!(verify(&target, model.sha256, model.min_bytes).is_ok());
        assert_eq!(
            server.requests.load(Ordering::SeqCst),
            1,
            "the second downloader should find the first's finished file, not fetch it again"
        );
        names(dir.path())
    }

    #[test]
    fn a_download_that_was_cut_off_carries_on_from_its_part_file() {
        let dir = tempfile::tempdir().unwrap();
        let body = body();
        let server = TestServer::serve(body.clone(), true, Some(80_000));
        let model = pinned("cut.bin", server.port, &body);

        assert!(fetch(dir.path(), &model).is_err(), "cut off");
        let part = dir.path().join("cut.part");
        let had = std::fs::metadata(&part).unwrap().len() as usize;
        assert!(0 < had && had <= 80_000, "{had} bytes kept");
        let reports = fetch(dir.path(), &model).unwrap();

        assert_eq!(std::fs::read(dir.path().join("cut.bin")).unwrap(), body);
        assert!(!part.exists());
        assert_eq!(
            server.asked(),
            [None, Some(had)],
            "the second request should ask for the rest only"
        );
        let whole = body.len() as u64;
        assert!(reports[0].0 > had as u64, "progress counts what was kept");
        assert_eq!(reports.last(), Some(&(whole, Some(whole))));
    }

    /// The bytes a resumed download kept are trusted no further than the
    /// hash of the whole file.
    #[test]
    fn a_part_file_that_ends_in_a_wrong_hash_is_fetched_again_from_0() {
        let dir = tempfile::tempdir().unwrap();
        let body = body();
        let server = TestServer::serve(body.clone(), true, None);
        let model = pinned("wrong.bin", server.port, &body);
        std::fs::write(dir.path().join("wrong.part"), vec![0xff; 1000]).unwrap();

        fetch(dir.path(), &model).unwrap();

        assert_eq!(std::fs::read(dir.path().join("wrong.bin")).unwrap(), body);
        assert_eq!(server.asked(), [Some(1000), None]);
    }

    #[test]
    fn a_file_that_never_matches_its_hash_is_fetched_from_0_once_and_not_used() {
        let dir = tempfile::tempdir().unwrap();
        let body = body();
        let server = TestServer::serve(body.clone(), true, None);
        let model = ModelFile {
            sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
            ..pinned("never.bin", server.port, &body)
        };
        std::fs::write(dir.path().join("never.part"), &body[..1000]).unwrap();

        assert!(fetch(dir.path(), &model).is_err());

        assert!(!dir.path().join("never.bin").exists());
        assert_eq!(server.asked(), [Some(1000), None], "from 0 once, no more");
    }

    /// A 200 is the whole file, whatever was asked for: written after the
    /// bytes kept, it would never verify.
    #[test]
    fn a_server_that_ignores_range_replaces_the_part_file() {
        let dir = tempfile::tempdir().unwrap();
        let body = body();
        let server = TestServer::start(body.clone());
        let model = pinned("whole.bin", server.port, &body);
        std::fs::write(dir.path().join("whole.part"), &body[..1000]).unwrap();

        let reports = fetch(dir.path(), &model).unwrap();

        assert_eq!(std::fs::read(dir.path().join("whole.bin")).unwrap(), body);
        assert_eq!(
            server.asked(),
            [Some(1000)],
            "one answer was enough: it replaced the part file"
        );
        let whole = body.len() as u64;
        assert_eq!(reports.last(), Some(&(whole, Some(whole))));
    }

    /// Left by a download that finished but was stopped before it was
    /// verified and renamed: the server has nothing after it, a 416.
    #[test]
    fn a_part_file_that_is_already_whole_is_used_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let body = body();
        let server = TestServer::serve(body.clone(), true, None);
        let model = pinned("done.bin", server.port, &body);
        std::fs::write(dir.path().join("done.part"), &body).unwrap();

        fetch(dir.path(), &model).unwrap();

        assert_eq!(std::fs::read(dir.path().join("done.bin")).unwrap(), body);
        assert_eq!(server.asked(), [Some(body.len())]);
    }

    #[test]
    fn a_file_inside_a_model_directory_is_fetched_into_it() {
        let dir = tempfile::tempdir().unwrap();
        let body = body();
        let server = TestServer::start(body.clone());
        let model = pinned(
            "chain/Stage.mlmodelc/weights/weight.bin",
            server.port,
            &body,
        );
        fetch(dir.path(), &model).unwrap();
        let fetched = dir.path().join("chain/Stage.mlmodelc/weights/weight.bin");
        assert_eq!(std::fs::read(&fetched).unwrap(), body);
        assert!(!fetched.with_extension("part").exists());
    }

    #[test]
    fn the_core_ml_chain_is_pinned_file_by_file() {
        let files = coreml_files();
        assert_eq!(files.len(), 7 * 4, "7 models of 4 files");
        let mut seen = std::collections::HashSet::new();
        for f in &files {
            assert_eq!(f.name, "kokoro", "Kokoro, as a Mac has it");
            let inside = f
                .file
                .strip_prefix("kokoro-82m-coreml/")
                .unwrap_or_else(|| panic!("{} is outside the chain's directory", f.file));
            assert_eq!(
                f.url.as_ref(),
                format!(
                    "https://huggingface.co/FluidInference/kokoro-82m-coreml/resolve/e61d9ee79a01ad4ebf6b3d8bcfe2a03f6b8da105/ANE/{inside}"
                ),
                "pinned to the revision, under ANE"
            );
            assert_eq!(f.sha256.len(), 64, "{}", f.file);
            assert!(
                f.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
                "{}",
                f.file
            );
            assert!(f.min_bytes > 0, "{}", f.file);
            assert!(seen.insert(f.file.clone()), "{} twice", f.file);
        }
        for stage in COREML_STAGES {
            assert!(stage.ends_with(".mlmodelc"), "{stage}");
            for part in ["coremldata.bin", "model.mil", "weights/weight.bin"] {
                let file = format!("kokoro-82m-coreml/{stage}/{part}");
                assert!(files.iter().any(|f| f.file == file), "{file} missing");
            }
        }
        assert!(
            COREML_STAGES.contains(&"KokoroProsody_v2.mlmodelc"),
            "the fp32 prosody"
        );
        assert!(
            COREML_STAGES.contains(&"KokoroTail_v2.mlmodelc"),
            "the level fix"
        );
    }

    #[test]
    fn listed_names_each_model_once_and_a_chain_by_its_directory() {
        let dir = tempfile::tempdir().unwrap();
        let onnx = MODELS.to_vec();
        assert_eq!(
            listed_from(&onnx, dir.path()),
            vec![("kokoro", dir.path().join("kokoro-v1.0-fp32.onnx"), false)]
        );
        std::fs::write(dir.path().join("kokoro-v1.0-fp32.onnx"), b"x").unwrap();
        assert!(
            listed_from(&onnx, dir.path())[0].2,
            "the ONNX model is there"
        );

        let chain = coreml_files();
        assert_eq!(
            listed_from(&chain, dir.path()),
            vec![("kokoro", dir.path().join("kokoro-82m-coreml"), false)],
            "28 files, one row, by its directory"
        );
        for f in chain.iter().skip(1) {
            let path = dir.path().join(f.file.as_ref());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        assert!(
            !listed_from(&chain, dir.path())[0].2,
            "a chain short of a file is not there"
        );
        assert!(!coreml_present(dir.path()));
        let first = dir.path().join(chain[0].file.as_ref());
        std::fs::create_dir_all(first.parent().unwrap()).unwrap();
        std::fs::write(first, b"x").unwrap();
        assert!(listed_from(&chain, dir.path())[0].2, "whole now");
        assert!(coreml_present(dir.path()));
    }

    #[test]
    fn cache_dir_ends_with_voice() {
        let dir = cache_dir().unwrap();
        // `%LOCALAPPDATA%\voice\cache` on Windows.
        let end = if cfg!(windows) {
            "voice/cache"
        } else {
            "voice"
        };
        assert!(dir.ends_with(end), "{dir:?}");
        assert!(path("kokoro").unwrap().starts_with(&dir));
        assert!(path("whisper").is_err(), "say only speaks");
    }

    #[test]
    fn every_model_has_a_hash_and_https_url() {
        for voice in &crate::voices::VOICES {
            for m in required(voice) {
                assert!(m.url.starts_with("https://"), "{}", m.name);
                assert!(
                    !m.url.contains("/resolve/main/"),
                    "{} follows a branch, which can change under its hash",
                    m.name
                );
                assert_eq!(m.sha256.len(), 64, "{} needs a pinned sha256", m.name);
                assert!(m.min_bytes > 0);
            }
        }
    }

    #[test]
    fn a_voice_is_fetched_by_id_and_cached_under_its_own_name() {
        let heart = crate::voices::find("af_heart").unwrap();
        let m = voice_model(heart);
        assert_eq!(m.file, "kokoro-voice-af_heart.bin");
        assert_eq!(
            m.url,
            "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/1939ad2a8e416c0acfeecc08a694d14ef25f2231/voices/af_heart.bin"
        );
        assert_eq!((m.sha256, m.min_bytes), (heart.sha256, heart.bytes));
        assert_eq!(
            voice_path(heart).unwrap(),
            cache_dir().unwrap().join("kokoro-voice-af_heart.bin")
        );

        // The default keeps the file name and hash it was pinned with, so
        // an existing cache stays valid.
        let emma = voice_model(crate::voices::default_voice());
        assert_eq!(emma.file, "kokoro-voice-bf_emma.bin");
        assert_eq!(
            emma.sha256,
            "669fe0647f9dd04fcab92f1439a40eeb4c8b4ab1f82e4996fe3d918ce4a63b73"
        );
        let mut names: Vec<_> = required(heart).iter().map(|m| m.name).collect();
        names.dedup();
        assert_eq!(names, ["kokoro", "voice"]);
        let kokoro: Vec<_> = required(heart)
            .iter()
            .filter(|m| m.name == "kokoro")
            .map(|m| m.file.to_string())
            .collect();
        if COREML_HERE {
            assert_eq!(kokoro.len(), 28, "the Core ML chain, not the ONNX model");
            assert!(kokoro.iter().all(|f| f.starts_with("kokoro-82m-coreml/")));
        } else {
            assert_eq!(kokoro, ["kokoro-v1.0-fp32.onnx"]);
        }
    }

    #[test]
    fn verify_rejects_short_and_mismatched_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x.bin");
        std::fs::File::create(&file)
            .unwrap()
            .write_all(b"hello")
            .unwrap();
        // sha256("hello")
        let good = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert!(verify(&file, good, 5).is_ok());
        assert!(verify(&file, good, 6).is_err(), "too short");
        assert!(verify(&file, &"0".repeat(64), 5).is_err(), "hash mismatch");
        assert!(verify(&dir.path().join("missing"), good, 1).is_err());
    }

    #[test]
    fn migrate_renames_old_files_and_leaves_new_ones_alone() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("model.onnx"), b"kokoro").unwrap();
        // Already migrated: the new name wins, the old one is untouched.
        std::fs::write(dir.path().join("kokoro-voice-bf_emma.bin"), b"new").unwrap();
        std::fs::write(dir.path().join("bf_emma.bin"), b"old").unwrap();

        migrate_legacy_names(dir.path());

        assert_eq!(
            std::fs::read(dir.path().join("kokoro-v1.0-fp32.onnx")).unwrap(),
            b"kokoro"
        );
        assert!(!dir.path().join("model.onnx").exists());
        assert_eq!(
            std::fs::read(dir.path().join("kokoro-voice-bf_emma.bin")).unwrap(),
            b"new"
        );
        assert!(dir.path().join("bf_emma.bin").exists(), "not clobbered");
    }

    #[test]
    fn the_dictionary_is_pinned_to_the_jpreprocess_that_reads_it() {
        assert!(DICTIONARY.url.starts_with("https://"));
        assert_eq!(DICTIONARY.sha256.len(), 64);
        let version = jpreprocess::VERSION;
        assert!(
            DICTIONARY.url.contains(&format!("/v{version}/")),
            "{}",
            DICTIONARY.url
        );
        assert!(DICTIONARY.file.contains(version));
        assert!(DICTIONARY_DIR.ends_with(version));
    }

    /// A gzipped tar of a `naist-jdic` directory holding one file, as the
    /// release is.
    fn archive(dir: &Path) -> PathBuf {
        let src = dir.join("src");
        std::fs::create_dir_all(src.join("naist-jdic")).unwrap();
        std::fs::write(src.join("naist-jdic/dict.da"), b"words").unwrap();
        let archive = dir.join("dictionary.tar.gz");
        let status = std::process::Command::new(tar().unwrap())
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&src)
            .arg("naist-jdic")
            .status()
            .unwrap();
        assert!(status.success());
        archive
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// From Git Bash `PATH` finds GNU tar before Windows' own, and GNU
    /// tar takes the `C:` of a path for a host.
    #[test]
    fn windows_runs_its_own_tar_by_its_full_path_or_none() {
        let own = PathBuf::from(r"C:\Windows\System32\tar.exe");
        assert_eq!(tar_on(true, Some(own.clone())).unwrap(), own);
        let none = tar_on(true, None).unwrap_err().to_string();
        assert_eq!(
            none,
            "Windows did not say where its system directory is, so there is no tar.exe to run"
        );
        // Elsewhere whichever `PATH` finds, as ever.
        assert_eq!(tar_on(false, None).unwrap(), Path::new("tar"));
        assert_eq!(tar_on(false, Some(own)).unwrap(), Path::new("tar"));

        let here = tar().unwrap();
        if cfg!(windows) {
            assert!(here.is_absolute() && here.ends_with("tar.exe"), "{here:?}");
        } else {
            assert_eq!(here, Path::new("tar"));
        }
    }

    #[test]
    fn the_dictionary_unpacks_whole_into_its_own_directory_with_its_notices() {
        let dir = tempfile::tempdir().unwrap();
        let archive = archive(dir.path());
        let cache = dir.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();

        let target = unpack(&archive, &cache).unwrap();

        assert_eq!(target, cache.join(DICTIONARY_DIR));
        assert_eq!(std::fs::read(target.join("dict.da")).unwrap(), b"words");
        let notice = std::fs::read_to_string(target.join("NOTICE.txt")).unwrap();
        assert!(notice.contains("Nara Institute of Science and Technology"));
        assert_eq!(names(&cache), [DICTIONARY_DIR], "no staging left");
    }

    #[test]
    fn a_dictionary_that_fails_to_unpack_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("dictionary.tar.gz");
        std::fs::write(&archive, b"not a tar").unwrap();
        let cache = dir.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();

        let why = unpack(&archive, &cache).unwrap_err().to_string();
        // What tar said for itself, which a hidden daemon's log would
        // otherwise never hold, and not only how it ended. GNU tar lets
        // gzip speak first, so no more is asked of the words than that.
        let said = why.rsplit_once(&format!("{}: ", archive.display()));
        let said = said.expect(&why).1;
        assert!(
            !said.trim().is_empty() && !said.starts_with("exit "),
            "{why}"
        );
        assert!(names(&cache).is_empty(), "{:?}", names(&cache));
    }

    /// `voice models` beside a daemon fetching the dictionary: the second
    /// must wait for the first's whole directory, not unpack over it in
    /// the staging directory they share.
    #[test]
    fn two_fetchers_of_the_dictionary_do_not_unpack_over_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let body = std::fs::read(archive(dir.path())).unwrap();
        let server = TestServer::start(body.clone());
        let model = pinned("dictionary-test.tar.gz", server.port, &body);
        let cache = dir.path().join("cache");

        let barrier = Arc::new(Barrier::new(2));
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let (cache, model) = (cache.clone(), model.clone());
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap();
                    barrier.wait();
                    rt.block_on(fetch_dictionary(&cache, &model, &mut |_, _, _| {}))
                })
            })
            .collect();

        for h in handles {
            let target = h.join().unwrap().unwrap();
            assert_eq!(names(&target), ["NOTICE.txt", "dict.da"]);
        }
        assert_eq!(
            server.requests.load(Ordering::SeqCst),
            1,
            "the second fetcher should find the first's directory, not fetch it again"
        );
        let mut left = vec![DICTIONARY_DIR.to_string(), format!("{DICTIONARY_DIR}.lock")];
        if cfg!(windows) {
            // The lock beside the archive's part file: see `lock_file`.
            left.insert(0, "dictionary-test.tar.lock".into());
        }
        assert_eq!(names(&cache), left, "no archive or staging left");
    }

    #[test]
    fn migrate_is_a_no_op_on_an_empty_dir() {
        let dir = tempfile::tempdir().unwrap();
        migrate_legacy_names(dir.path());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
