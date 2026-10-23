//! Model files live in the OS cache directory, downloaded on first run:
//! Pocket TTS's English pack and the voice say starts with. Single binary
//! means one executable, not one file. Another language's pack, and a
//! voice first needed later, such as a project's, download when they are
//! first spoken (see `tts::pocket`).

use crate::language::Language;
use crate::tts::pocket::packs;
use crate::voices::Voice;
use anyhow::{Context, bail};
use reqwest::StatusCode;
use reqwest::header::RANGE;
use std::borrow::Cow;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Pocket's pins, beside the download that fetches them.
pub use crate::tts::pocket::packs::{
    DIR as POCKET_DIR, LINEOFFLIGHT_DIR as POCKET_LINEOFFLIGHT_DIR,
    LINEOFFLIGHT_ONNX_DIR as POCKET_LINEOFFLIGHT_ONNX_DIR,
    LINEOFFLIGHT_ONNX_REVISION as POCKET_LINEOFFLIGHT_ONNX_REVISION,
    LINEOFFLIGHT_REVISION as POCKET_LINEOFFLIGHT_REVISION, ONNX_DIR as POCKET_ONNX_DIR,
    ONNX_REVISION as POCKET_ONNX_REVISION, REVISION as POCKET_REVISION, pack, present, required,
    voice_file,
};

#[derive(Debug, Clone)]
pub struct ModelFile {
    /// What `voice models`, the Status tab and a download's progress call
    /// it: "Pocket TTS, English", or "voice".
    pub name: &'static str,
    pub file: Cow<'static, str>,
    pub url: Cow<'static, str>,
    pub sha256: &'static str,
    pub min_bytes: u64,
}

/// What `voice models` and the Status tab list: each language's pack say
/// offers, by its name, where it is under `dir` and whether all of it is
/// there; then `voice`, by its English state.
pub fn listed(voice: &Voice, dir: &Path) -> Vec<(&'static str, PathBuf, bool)> {
    let mut rows: Vec<_> = Language::offered()
        .filter_map(|language| {
            let files = pack(language);
            let name = files.first()?.name;
            let at = packs::dir(dir, language)?;
            Some((name, at, packs::all_in(dir, &files)))
        })
        .collect();
    if let Ok(file) = voice_file(Language::English, voice.id) {
        let at = dir.join(file.file.as_ref());
        let present = at.is_file();
        rows.push((file.name, at, present));
    }
    rows
}

/// voice's cache directory (see `common::paths`), where the models are.
pub fn cache_dir() -> anyhow::Result<PathBuf> {
    Ok(common::paths::cache_dir())
}

/// Where `file` is cached.
pub fn path(file: &ModelFile) -> anyhow::Result<PathBuf> {
    Ok(cache_dir()?.join(file.file.as_ref()))
}

/// Downloads each of `files` into the cache directory that is missing
/// there or fails verification, resuming a download cut off: Pocket's
/// packs and voices.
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
    use sha2::{Digest, Sha256};
    use std::io::Read;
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
            sha256: Box::leak(format!("{:x}", Sha256::digest(body)).into_boxed_str()),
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
        let part = Path::new("cache").join("tokenizer.part");
        assert_eq!(lock_file(&part, false), part);
        assert_eq!(
            lock_file(&part, true),
            Path::new("cache").join("tokenizer.lock")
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
        let sha256 = format!("{:x}", Sha256::digest(&body));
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
        assert!(common::verify::verify(&target, model.sha256, model.min_bytes).is_ok());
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
    fn listed_is_a_row_a_language_s_pack_and_one_for_the_voice() {
        let dir = tempfile::tempdir().unwrap();
        let voice = crate::voices::default_voice();
        let rows = listed(voice, dir.path());
        let names: Vec<_> = rows.iter().map(|(name, ..)| *name).collect();
        assert_eq!(
            names,
            [
                "Pocket TTS, English",
                "Pocket TTS, French",
                "Pocket TTS, German",
                "Pocket TTS, Spanish",
                "Pocket TTS, Portuguese",
                "Pocket TTS, Italian",
                "Pocket TTS, Dutch",
                "voice",
            ]
        );
        assert!(rows.iter().all(|(.., present)| !present));
        let (german, charles) = here();
        assert_eq!(
            rows[2].1,
            dir.path().join(german),
            "a pack by its directory"
        );
        assert_eq!(
            rows[7].1,
            dir.path().join(charles),
            "the voice by its English state"
        );

        for file in pack(Language::German) {
            let path = dir.path().join(file.file.as_ref());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        let present: Vec<_> = listed(voice, dir.path())
            .into_iter()
            .map(|(.., present)| present)
            .collect();
        assert_eq!(
            present,
            [false, false, true, false, false, false, false, false]
        );
    }

    /// German's pack and charles's English state, as this system caches
    /// them: Core ML's on a Mac, ONNX's elsewhere.
    fn here() -> (&'static str, &'static str) {
        if cfg!(target_os = "macos") {
            (
                "pocket-tts-coreml/v2.1/german",
                "pocket-tts-coreml-lineofflight/v2.1/english_2026-10/constants_bin/charles.safetensors",
            )
        } else {
            (
                "pocket-tts-onnx/onnx/german",
                "pocket-tts-onnx-lineofflight/voices/english_2026-10/charles.safetensors",
            )
        }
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
        let charles = voice_file(Language::English, "charles").unwrap();
        assert_eq!(path(&charles).unwrap(), dir.join(here().1));
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}
