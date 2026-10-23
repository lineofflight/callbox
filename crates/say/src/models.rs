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

/// The models every voice shares. The voice itself is `voice_model`. Each
/// link names the revision its hash was taken from, so a file replaced
/// upstream can't break a first start; a newer model is a new release.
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

/// Every file say needs to speak with `voice`.
pub fn required(voice: &Voice) -> Vec<ModelFile> {
    let mut files = MODELS.to_vec();
    files.push(voice_model(voice));
    files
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

/// Where a shared model (`kokoro`) is cached.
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
        ensure(&client, &dir, &model, progress).await?;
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
    ensure(&client, &dir, &model, &mut |_, _, _| {}).await?;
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
    ensure(&client, dir, model, progress).await?;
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
async fn ensure(
    client: &reqwest::Client,
    dir: &Path,
    model: &ModelFile,
    progress: &mut (dyn FnMut(&str, u64, Option<u64>) + Send),
) -> anyhow::Result<()> {
    ensure_on(cfg!(windows), client, dir, model, progress).await
}

/// As `ensure`, locking as Windows does when `windows`.
async fn ensure_on(
    windows: bool,
    client: &reqwest::Client,
    dir: &Path,
    model: &ModelFile,
    progress: &mut (dyn FnMut(&str, u64, Option<u64>) + Send),
) -> anyhow::Result<()> {
    let target = dir.join(model.file.as_ref());
    if verify(&target, model.sha256, model.min_bytes).is_ok() {
        return Ok(());
    }
    let partial = target.with_extension("part");
    // Held for the rest of this call; dropping it (including on an
    // early return) releases the lock.
    let _lock = lock_part(&lock_file(&partial, windows))?;
    // The other downloader may have finished, and renamed the part
    // file away, while this one waited for the lock.
    if verify(&target, model.sha256, model.min_bytes).is_ok() {
        return Ok(());
    }
    // A download that was cut off left its bytes in the part file, and
    // this one carries on after them. If the whole then fails
    // verification they were not this file's, and it is fetched again
    // from 0, once: over the part file, which the lock guards.
    let have = std::fs::metadata(&partial).map(|m| m.len()).unwrap_or(0);
    download(client, model, &partial, have, progress).await?;
    let mut verified = verify(&partial, model.sha256, model.min_bytes);
    if have > 0 && verified.is_err() {
        tracing::warn!(
            "the resumed download of {} failed verification; fetching it again from 0",
            model.name
        );
        download(client, model, &partial, 0, progress).await?;
        verified = verify(&partial, model.sha256, model.min_bytes);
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
        let names: Vec<_> = required(heart).iter().map(|m| m.name).collect();
        assert_eq!(names, ["kokoro", "voice"]);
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
