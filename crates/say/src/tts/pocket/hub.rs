//! What `callbox clone` fetches from Kyutai's repositories on Hugging Face,
//! by range: Mimi's encoder from the gated one, with the user's own
//! token under Kyutai's terms, and each pack's projection from the open
//! one, each tensor checked against its pin (`clone_files`). `curl`
//! fetches them, as listen fetches its model, and is told the token in a
//! config it reads from stdin: a process listing shows a command's
//! arguments.

use super::clone_files::{
    DOWNSAMPLE, DOWNSAMPLE_FILE, ENCODER, GATED_FILE, GATED_REPO, GATED_REVISION, OPEN_REPO,
    OPEN_REVISION, PROJECTION, Pin,
};
use super::safetensors::{self, Dtype};
use anyhow::{Context, Result, bail, ensure};
use common::verify::sha256_hex;
use std::ffi::OsString;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

/// What a refused or missing token comes to.
pub const TERMS: &str = "the weights with voice cloning are gated: accept Kyutai's terms at https://huggingface.co/kyutai/pocket-tts and run `hf auth login`, then try again";

/// The user's Hugging Face token. Never shown: its `Debug` hides it, and
/// it has no `Display`.
pub struct Token(String);

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(…)")
    }
}

/// The token the `hf` CLI keeps, from the environment `env` and the home
/// directory `home`: `HF_TOKEN`, else the file `HF_TOKEN_PATH` names,
/// else the file `$HF_HOME/token`, else `~/.cache/huggingface/token`.
/// Each is trimmed, and one that is empty or holds a space or anything
/// but ASCII is passed over.
pub fn token(env: impl Fn(&str) -> Option<OsString>, home: &Path) -> Option<Token> {
    let file = |path: PathBuf| std::fs::read_to_string(path).ok();
    let variable = env("HF_TOKEN").and_then(|token| token.into_string().ok());
    let path = || {
        let path = env("HF_TOKEN_PATH").filter(|path| !path.is_empty())?;
        file(PathBuf::from(path))
    };
    let hf_home = || {
        let dir = env("HF_HOME").filter(|dir| !dir.is_empty())?;
        file(PathBuf::from(dir).join("token"))
    };
    [
        variable,
        path(),
        hf_home(),
        file(home.join(".cache/huggingface/token")),
    ]
    .into_iter()
    .flatten()
    .find_map(|token| {
        let token = token.trim();
        (!token.is_empty() && token.bytes().all(|b| b.is_ascii_graphic()))
            .then(|| Token(token.to_string()))
    })
}

/// A range of a file to fetch, `start..end`, with the token when the file
/// is gated.
pub struct Fetch<'a> {
    pub url: String,
    pub range: (u64, u64),
    pub token: Option<&'a Token>,
}

/// curl fetching `fetch` into `out`, and the config it reads on stdin:
/// the URL, and the token in a header, which curl keeps from any other
/// host a redirect leads to. Only the config holds the token, and `-q`
/// keeps a `~/.curlrc` from logging it or sending it on.
pub fn command(fetch: &Fetch, out: &Path) -> (Command, String) {
    let (start, end) = fetch.range;
    let mut command = Command::new(curl());
    command
        .args([
            "-q",
            "-sS",
            "-f",
            "-L",
            "--max-time",
            "600",
            "--retry",
            "2",
            "-r",
        ])
        .arg(format!("{start}-{}", end.saturating_sub(1)))
        .arg("-o")
        .arg(out)
        .args(["-w", "%{http_code}", "-K", "-"]);
    let mut config = format!("url = {}\n", quoted(&fetch.url));
    if let Some(Token(token)) = fetch.token {
        config += &format!(
            "header = {}\n",
            quoted(&format!("Authorization: Bearer {token}"))
        );
    }
    (command, config)
}

/// `value` as a curl config's quoted string.
fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// curl: on Windows the system's own, as every program say runs there.
fn curl() -> PathBuf {
    #[cfg(windows)]
    if let Some(curl) = crate::windows::system("curl.exe") {
        return curl;
    }
    PathBuf::from("curl")
}

/// Fetch `fetch`'s range into `out`, by way of `<out>.part`, which takes
/// `out`'s name once it is whole and is removed otherwise. A 401 or 403
/// is `TERMS`; any other failure names the status or curl's exit.
pub fn fetch(fetch: &Fetch, out: &Path) -> Result<()> {
    let part = part(out);
    let fetched = run(fetch, &part).and_then(|()| Ok(std::fs::rename(&part, out)?));
    if fetched.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    fetched
}

/// `<out>.part`.
fn part(out: &Path) -> PathBuf {
    let mut part = out.as_os_str().to_owned();
    part.push(".part");
    part.into()
}

fn run(fetch: &Fetch, part: &Path) -> Result<()> {
    let (start, end) = fetch.range;
    tracing::debug!("fetching bytes {start}..{end} of {}", fetch.url);
    if let Some(parent) = part.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let (mut command, config) = command(fetch, part);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("running curl")?;
    // Dropped once written, so curl reads to the end of its config.
    let written = child
        .stdin
        .take()
        .context("curl's stdin")?
        .write_all(config.as_bytes());
    let output = child.wait_with_output().context("running curl")?;
    written.context("telling curl what to fetch")?;
    let status = String::from_utf8_lossy(&output.stdout);
    let status = status.trim();
    if matches!(status, "401" | "403") {
        bail!(TERMS);
    }
    let url = &fetch.url;
    if !output.status.success() {
        if status.parse::<u16>().is_ok_and(|code| code >= 400) {
            bail!("could not fetch {url}: HTTP {status}");
        }
        // What curl said, which names neither the header nor the token,
        // but stays out should it ever.
        let said = String::from_utf8_lossy(&output.stderr);
        let said = said.lines().next().unwrap_or_default();
        let said = match fetch.token {
            Some(Token(token)) => said.replace(token.as_str(), "…"),
            None => said.to_string(),
        };
        let code = output
            .status
            .code()
            .map_or("a signal".into(), |c| c.to_string());
        bail!("could not fetch {url}: curl exited with {code}: {said}");
    }
    let got = std::fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    let asked = end.saturating_sub(start);
    ensure!(
        got == asked,
        "{url} sent {got} bytes, not the {asked} asked for"
    );
    Ok(())
}

/// Where `callbox clone` keeps Mimi's encoder in the cache: the 42 tensors
/// of the gated file and the downsampling, under their names without
/// `mimi.`, BF16 as fetched.
pub const ENCODER_DIR: &str = "pocket-tts-encoder";
pub const ENCODER_FILE: &str = "mimi-encoder.safetensors";

/// Mimi's encoder in `cache`, fetched the first time with `token`: the
/// file, once each tensor in it is as pinned.
pub fn ensure_encoder(cache: &Path, token: Option<&Token>) -> Result<PathBuf> {
    ensure_encoder_from(cache, token, &HUB)
}

/// Whether `cache` holds Mimi's encoder as pinned, so a clone needs no
/// token: told before a recording, not after it. Fetches nothing.
pub fn encoder_cached(cache: &Path) -> bool {
    encoder_held(cache, &HUB)
}

/// A pack's own weights a voice's conditioning goes through.
pub struct Projection {
    /// `speaker_proj_weight`, `[1024, 32]`: 32,768 values.
    pub speaker_proj: Vec<f32>,
    /// `bos_before_voice`, `[1, 1, 1024]`.
    pub bos_before_voice: Vec<f32>,
}

/// Where each pack's projection is kept in the cache, a file a pack.
pub const CLONE_DIR: &str = "pocket-tts-clone";

/// `pack`'s projection in `cache`, fetched from the open repository the
/// first time: no token is needed.
pub fn ensure_projection(cache: &Path, pack: &str) -> Result<Projection> {
    ensure_projection_from(cache, pack, &HUB)
}

/// Where the tensors are fetched from and what they are pinned to.
struct Source<'a> {
    /// `https://huggingface.co`, or a test's server.
    hub: &'a str,
    /// The gated repository, revision and file Mimi's encoder is in.
    gated: (&'a str, &'a str, &'a str),
    encoder: &'a [Pin],
    /// The open repository and revision.
    open: (&'a str, &'a str),
    /// The open file the downsampling is in, and it.
    downsample: (&'a str, &'a Pin),
    projection: &'a [(&'a str, [Pin; 2])],
}

/// Kyutai's repositories on the Hub, as `clone_files` pins them.
const HUB: Source<'static> = Source {
    hub: "https://huggingface.co",
    gated: (GATED_REPO, GATED_REVISION, GATED_FILE),
    encoder: ENCODER,
    open: (OPEN_REPO, OPEN_REVISION),
    downsample: (DOWNSAMPLE_FILE, &DOWNSAMPLE),
    projection: PROJECTION,
};

fn encoder_held(cache: &Path, source: &Source) -> bool {
    let pins: Vec<&Pin> = source.encoder.iter().chain([source.downsample.1]).collect();
    holds(&cache.join(ENCODER_DIR).join(ENCODER_FILE), &pins)
}

fn ensure_encoder_from(cache: &Path, token: Option<&Token>, source: &Source) -> Result<PathBuf> {
    let dir = cache.join(ENCODER_DIR);
    let file = dir.join(ENCODER_FILE);
    let (open, downsample) = source.downsample;
    if encoder_held(cache, source) {
        return Ok(file);
    }
    let Some(token) = token else { bail!(TERMS) };
    let (Some(first), Some(last)) = (source.encoder.first(), source.encoder.last()) else {
        bail!("no tensor of Mimi's encoder is pinned");
    };
    let (repo, revision, gated) = source.gated;
    let encoder = Fetch {
        url: source.url(repo, revision, gated),
        range: (first.start, last.end),
        token: Some(token),
    };
    let encoder = take(&encoder, &scratch(&dir, "encoder"), source.encoder)?;
    let (repo, revision) = source.open;
    let downsampling = Fetch {
        url: source.url(repo, revision, open),
        range: (downsample.start, downsample.end),
        token: None,
    };
    let downsampling = take(&downsampling, &scratch(&dir, "downsample"), [downsample])?;
    let tensors: Vec<_> = encoder.iter().chain(&downsampling).map(tensor).collect();
    keep(&file, &safetensors::write(&tensors))?;
    tracing::info!("fetched Mimi's encoder into {}", dir.display());
    Ok(file)
}

fn ensure_projection_from(cache: &Path, pack: &str, source: &Source) -> Result<Projection> {
    let Some((_, pins)) = source.projection.iter().find(|(name, _)| *name == pack) else {
        bail!("no projection is pinned for the pack {pack}");
    };
    let dir = cache.join(CLONE_DIR);
    let file = dir.join(format!("{pack}.safetensors"));
    let [speaker, bos] = pins;
    if !holds(&file, &[speaker, bos]) {
        let (repo, revision) = source.open;
        let url = source.url(
            repo,
            revision,
            &format!("languages/{pack}/model.safetensors"),
        );
        let mut tensors = Vec::new();
        for pin in pins {
            let range = Fetch {
                url: url.clone(),
                range: (pin.start, pin.end),
                token: None,
            };
            tensors.extend(take(&range, &scratch(&dir, pack), [pin])?);
        }
        let tensors: Vec<_> = tensors.iter().map(tensor).collect();
        keep(&file, &safetensors::write(&tensors))?;
        tracing::info!("fetched the projection of {pack} into {}", dir.display());
    }
    let bytes = std::fs::read(&file)?;
    let tensors = safetensors::read(&bytes)?;
    let values = |pin: &Pin| {
        let name = unprefixed(pin.name);
        let tensor = tensors.iter().find(|(n, ..)| n == name);
        safetensors::f32_of(tensor.with_context(|| format!("no {name} in {}", file.display()))?)
    };
    Ok(Projection {
        speaker_proj: values(speaker)?,
        bos_before_voice: values(bos)?,
    })
}

impl Source<'_> {
    fn url(&self, repo: &str, revision: &str, file: &str) -> String {
        format!("{}/{repo}/resolve/{revision}/{file}", self.hub)
    }
}

/// A tensor's name in callbox's files: its model's prefix, `mimi.` or
/// `flow_lm.`, dropped.
fn unprefixed(name: &str) -> &str {
    name.split_once('.').map_or(name, |(_, rest)| rest)
}

/// Whether the file at `path` holds each of `pins`, under its name in
/// callbox's files, as pinned.
fn holds(path: &Path, pins: &[&Pin]) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let Ok(tensors) = safetensors::read(&bytes) else {
        return false;
    };
    pins.iter().all(|pin| {
        tensors.iter().any(|(name, dtype, shape, data)| {
            name == unprefixed(pin.name)
                && dtype.name() == pin.dtype
                && shape == pin.shape
                && sha256_hex(data) == pin.sha256
        })
    })
}

/// A scratch file in `dir` for a range of `what`, named for this process
/// and this fetch, so `callbox clone` and the daemon fetching the same
/// pack's at once never share one.
fn scratch(dir: &Path, what: &str) -> PathBuf {
    static FETCHES: AtomicU64 = AtomicU64::new(0);
    let n = FETCHES.fetch_add(1, Ordering::Relaxed);
    dir.join(format!("{what}.{}-{n}.range", std::process::id()))
}

/// `fetch`'s range by way of the file `scratch`, which is removed, then
/// each of `pins` in it: its bytes, once they are as pinned.
fn take<'p>(
    fetch: &Fetch,
    scratch: &Path,
    pins: impl IntoIterator<Item = &'p Pin>,
) -> Result<Vec<(&'p Pin, Vec<u8>)>> {
    let fetched = self::fetch(fetch, scratch).and_then(|()| Ok(std::fs::read(scratch)?));
    let _ = std::fs::remove_file(scratch);
    let bytes = fetched?;
    let at = |offset: u64| {
        let offset = offset.checked_sub(fetch.range.0)?;
        usize::try_from(offset).ok()
    };
    pins.into_iter()
        .map(|pin| {
            let data = at(pin.start)
                .zip(at(pin.end))
                .and_then(|(start, end)| bytes.get(start..end))
                .with_context(|| format!("the tensor {} is outside the range fetched", pin.name))?;
            ensure!(
                sha256_hex(data) == pin.sha256,
                "the tensor {} fetched from {} is not the one pinned",
                pin.name,
                fetch.url
            );
            Ok((pin, data.to_vec()))
        })
        .collect()
}

/// A tensor fetched, as `safetensors::write` takes it.
fn tensor<'a>((pin, data): &'a (&Pin, Vec<u8>)) -> (&'a str, Dtype, &'a [usize], &'a [u8]) {
    (
        unprefixed(pin.name),
        Dtype::parse(pin.dtype),
        pin.shape,
        data,
    )
}

/// `bytes` written to `path` by way of `<path>.part`, so a file cut short
/// is never taken for it.
fn keep(path: &Path, bytes: &[u8]) -> Result<()> {
    let part = part(path);
    let kept = std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, path));
    if kept.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    Ok(kept?)
}

#[cfg(test)]
mod tests {
    use super::super::tests::logged;
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    /// A request the server was sent: its path, and its `Range` and
    /// `Authorization` headers.
    #[derive(Debug, Clone)]
    struct Asked {
        path: String,
        range: Option<String>,
        authorization: Option<String>,
    }

    /// What the server answers.
    #[derive(Clone)]
    enum Answer {
        /// The bytes of the body a `Range` asks for, with a 206.
        Ranged(Vec<u8>),
        /// As `Ranged`, hanging up halfway through.
        Cut(Vec<u8>),
        /// This status, and nothing else.
        Status(u16),
    }

    /// Answers every request on a port of its own, noting each.
    struct Server {
        port: u16,
        asked: Arc<Mutex<Vec<Asked>>>,
    }

    impl Server {
        fn start(answer: Answer) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let asked = Arc::new(Mutex::new(Vec::new()));
            let noted = Arc::clone(&asked);
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let mut request = Vec::new();
                    let mut buf = [0u8; 4096];
                    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                        match stream.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => request.extend_from_slice(&buf[..n]),
                        }
                    }
                    let request = String::from_utf8_lossy(&request).into_owned();
                    let header = |name: &str| {
                        request.lines().find_map(|line| {
                            let (key, value) = line.split_once(':')?;
                            key.eq_ignore_ascii_case(name)
                                .then(|| value.trim().to_string())
                        })
                    };
                    let asked = Asked {
                        path: request.split(' ').nth(1).unwrap_or_default().to_string(),
                        range: header("range"),
                        authorization: header("authorization"),
                    };
                    let range = asked.range.as_deref().and_then(|range| {
                        let (start, end) = range.strip_prefix("bytes=")?.split_once('-')?;
                        Some((start.parse::<usize>().ok()?, end.parse::<usize>().ok()? + 1))
                    });
                    noted.lock().unwrap().push(asked);
                    let (status, body, sent) = match &answer {
                        Answer::Status(code) => (*code, &[][..], 0),
                        Answer::Ranged(body) | Answer::Cut(body) => {
                            let (start, end) = range.unwrap_or((0, body.len()));
                            let body = &body[start..end.min(body.len())];
                            let sent = match answer {
                                Answer::Cut(_) => body.len() / 2,
                                _ => body.len(),
                            };
                            (if range.is_some() { 206 } else { 200 }, body, sent)
                        }
                    };
                    let head = format!(
                        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body[..sent]);
                }
            });
            Self { port, asked }
        }

        fn url(&self, path: &str) -> String {
            format!("http://127.0.0.1:{}{path}", self.port)
        }

        fn asked(&self) -> Vec<Asked> {
            self.asked.lock().unwrap().clone()
        }
    }

    /// An environment of `vars` alone.
    fn vars(vars: &[(&'static str, &str)]) -> impl Fn(&str) -> Option<OsString> + use<> {
        let vars: Vec<(&str, OsString)> = vars.iter().map(|(k, v)| (*k, v.into())).collect();
        move |name| {
            vars.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.clone())
        }
    }

    fn secret(home: &Path, env: impl Fn(&str) -> Option<OsString>) -> Option<String> {
        token(env, home).map(|token| token.0)
    }

    #[test]
    fn the_token_comes_from_the_variable_then_its_path_then_hf_home_then_the_default_file() {
        let home = tempfile::tempdir().unwrap();
        let hf_home = home.path().join("hf");
        let default = home.path().join(".cache/huggingface/token");
        let path = home.path().join("elsewhere/token");
        std::fs::create_dir_all(default.parent().unwrap()).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&hf_home).unwrap();
        std::fs::write(&default, "hf_default\n").unwrap();
        std::fs::write(&path, "hf_path\n").unwrap();
        std::fs::write(hf_home.join("token"), " hf_home \n").unwrap();
        let (hf_home, path) = (hf_home.to_str().unwrap(), path.to_str().unwrap());
        let home = home.path();

        let all = vars(&[
            ("HF_TOKEN", "hf_variable"),
            ("HF_TOKEN_PATH", path),
            ("HF_HOME", hf_home),
        ]);
        assert_eq!(secret(home, all).as_deref(), Some("hf_variable"));
        let both = vars(&[("HF_TOKEN_PATH", path), ("HF_HOME", hf_home)]);
        assert_eq!(secret(home, both).as_deref(), Some("hf_path"));
        let missing = home.join("missing").to_str().unwrap().to_string();
        let missing = vars(&[("HF_TOKEN_PATH", &missing), ("HF_HOME", hf_home)]);
        assert_eq!(
            secret(home, missing).as_deref(),
            Some("hf_home"),
            "a path to no file falls back to HF_HOME's"
        );
        let hf = vars(&[("HF_HOME", hf_home)]);
        assert_eq!(secret(home, hf).as_deref(), Some("hf_home"));
        assert_eq!(secret(home, vars(&[])).as_deref(), Some("hf_default"));
        let empty = home.join("empty");
        let elsewhere = vars(&[("HF_HOME", empty.to_str().unwrap())]);
        assert_eq!(
            secret(home, elsewhere).as_deref(),
            Some("hf_default"),
            "an HF_HOME without a token falls back to the default file"
        );
        std::fs::remove_file(&default).unwrap();
        assert_eq!(secret(home, vars(&[])), None);
    }

    #[test]
    fn an_empty_token_is_none() {
        let home = tempfile::tempdir().unwrap();
        let default = home.path().join(".cache/huggingface/token");
        std::fs::create_dir_all(default.parent().unwrap()).unwrap();
        std::fs::write(&default, "\n").unwrap();
        let home = home.path();

        assert_eq!(secret(home, vars(&[("HF_TOKEN", "")])), None);
        assert_eq!(secret(home, vars(&[("HF_TOKEN", " \n")])), None);
        assert_eq!(
            secret(home, vars(&[("HF_TOKEN", "hf_a b")])),
            None,
            "two words"
        );
        std::fs::write(&default, "hf_default").unwrap();
        assert_eq!(
            secret(home, vars(&[("HF_TOKEN", "")])).as_deref(),
            Some("hf_default"),
            "an empty variable is no variable"
        );
    }

    #[test]
    fn a_token_s_quotes_are_escaped_in_the_config() {
        let token = Token(r#"hf_"a\b"#.into());
        let fetch = Fetch {
            url: "https://example.com/a".into(),
            range: (0, 1),
            token: Some(&token),
        };
        let (_, config) = command(&fetch, Path::new("out"));
        assert_eq!(
            config,
            "url = \"https://example.com/a\"\nheader = \"Authorization: Bearer hf_\\\"a\\\\b\"\n"
        );
    }

    #[test]
    fn the_token_never_reaches_the_arguments_logs_or_errors() {
        let token = Token("hf_SECRET".into());
        assert_eq!(format!("{token:?}"), "Token(…)");
        let server = Server::start(Answer::Status(401));
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("range");
        let fetch = Fetch {
            url: server.url("/kyutai/pocket-tts/resolve/main/model.safetensors"),
            range: (8, 16),
            token: Some(&token),
        };

        let (command, config) = command(&fetch, &out);
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let out_arg = out.to_string_lossy().into_owned();
        assert_eq!(
            args,
            [
                "-q",
                "-sS",
                "-f",
                "-L",
                "--max-time",
                "600",
                "--retry",
                "2",
                "-r",
                "8-15",
                "-o",
                &out_arg,
                "-w",
                "%{http_code}",
                "-K",
                "-",
            ]
        );
        assert!(
            command.get_envs().next().is_none(),
            "nor in its environment"
        );
        assert!(
            config.contains("Authorization: Bearer hf_SECRET"),
            "{config}"
        );

        let mut result = None;
        let log = logged(|| result = Some(super::fetch(&fetch, &out)));
        let error = result.unwrap().unwrap_err();
        assert_eq!(error.to_string(), TERMS);
        assert!(!format!("{error:?}").contains("SECRET"), "{error:?}");
        assert!(log.contains("fetching bytes 8..16 of"), "{log}");
        assert!(!log.contains("SECRET"), "{log}");
        assert_eq!(
            server.asked()[0].authorization.as_deref(),
            Some("Bearer hf_SECRET"),
            "the token reaches the server, in its header"
        );
        assert!(!out.exists() && !PathBuf::from(format!("{out_arg}.part")).exists());

        let cut = Server::start(Answer::Cut(vec![0; 100_000]));
        let failed = Fetch {
            url: cut.url("/model.safetensors"),
            range: (0, 100_000),
            ..fetch
        };
        let mut result = None;
        let log = logged(|| result = Some(super::fetch(&failed, &out)));
        let error = format!("{:?}", result.unwrap().unwrap_err());
        assert!(error.contains("curl exited with"), "{error}");
        assert!(
            !error.contains("SECRET"),
            "nor in curl's own words: {error}"
        );
        assert!(!log.contains("SECRET"), "{log}");
    }

    /// `values` as BF16, each the top half of its F32.
    fn bf16(values: &[f32]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|v| ((v.to_bits() >> 16) as u16).to_le_bytes())
            .collect()
    }

    /// A model file as Kyutai's is laid out, small: a pack's projection,
    /// Mimi's downsampling and two tensors of its encoder.
    fn model() -> Vec<u8> {
        let tensors: [(&str, &[usize], Vec<f32>); 5] = [
            ("flow_lm.bos_before_voice", &[1, 1, 2], vec![0.5, -0.5]),
            (
                "flow_lm.speaker_proj_weight",
                &[2, 2],
                vec![1.0, 2.0, 3.0, 4.0],
            ),
            (
                "mimi.downsample.conv.conv.weight",
                &[2, 1],
                vec![-1.0, -2.0],
            ),
            ("mimi.encoder.model.0.conv.weight", &[2, 3], vec![0.25; 6]),
            (
                "mimi.encoder_transformer.layers.0.norm1.weight",
                &[4],
                vec![8.0; 4],
            ),
        ];
        let bytes: Vec<Vec<u8>> = tensors.iter().map(|(.., v)| bf16(v)).collect();
        let tensors: Vec<_> = tensors
            .iter()
            .zip(&bytes)
            .map(|((name, shape, _), bytes)| (*name, Dtype::Bf16, *shape, bytes.as_slice()))
            .collect();
        safetensors::write(&tensors)
    }

    fn leak(text: impl Into<String>) -> &'static str {
        Box::leak(text.into().into_boxed_str())
    }

    /// The tensors of `file` under `prefix`, pinned where they are in it.
    fn pins(file: &[u8], prefix: &str) -> Vec<Pin> {
        safetensors::read(file)
            .unwrap()
            .into_iter()
            .filter(|(name, ..)| name.starts_with(prefix))
            .map(|(name, dtype, shape, data)| {
                let start = (data.as_ptr() as usize - file.as_ptr() as usize) as u64;
                Pin {
                    name: leak(name),
                    dtype: leak(dtype.name()),
                    shape: Box::leak(shape.into_boxed_slice()),
                    start,
                    end: start + data.len() as u64,
                    sha256: leak(common::verify::sha256_hex(data)),
                }
            })
            .collect()
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    #[test]
    fn each_fetch_has_a_scratch_file_of_its_own() {
        let dir = Path::new("cache");
        let (one, two) = (scratch(dir, "german"), scratch(dir, "german"));
        assert_ne!(one, two);
        for path in [&one, &two] {
            assert_eq!(path.parent(), Some(dir));
            let name = path.file_name().unwrap().to_str().unwrap();
            let pid = std::process::id();
            assert!(name.starts_with(&format!("german.{pid}-")), "{name}");
            assert!(name.ends_with(".range"), "{name}");
        }
    }

    #[test]
    fn a_ranged_fetch_takes_the_bytes_asked_for() {
        let body: Vec<u8> = (0..=255).collect();
        let server = Server::start(Answer::Ranged(body.clone()));
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("a/range");
        let range = Fetch {
            url: server.url("/file"),
            range: (10, 20),
            token: None,
        };

        fetch(&range, &out).unwrap();

        assert_eq!(std::fs::read(&out).unwrap(), &body[10..20]);
        let asked = server.asked();
        assert_eq!(asked[0].range.as_deref(), Some("bytes=10-19"));
        assert_eq!(asked[0].authorization, None, "no token, no header");
        assert_eq!(names(&dir.path().join("a")), ["range"]);
    }

    #[test]
    fn a_refused_token_says_to_accept_the_terms() {
        let token = Token("hf_test".into());
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("range");
        for code in [401, 403, 404] {
            let server = Server::start(Answer::Status(code));
            let refused = Fetch {
                url: server.url("/file"),
                range: (0, 8),
                token: Some(&token),
            };
            let error = fetch(&refused, &out).unwrap_err().to_string();
            if code == 404 {
                assert!(error.contains("HTTP 404"), "{error}");
            } else {
                assert_eq!(error, TERMS, "{code}");
            }
            assert!(names(dir.path()).is_empty(), "{code}");
        }
    }

    #[test]
    fn a_fetch_cut_short_leaves_no_file() {
        let server = Server::start(Answer::Cut(vec![7; 100_000]));
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("range");
        let cut = Fetch {
            url: server.url("/file"),
            range: (0, 100_000),
            token: None,
        };
        let error = fetch(&cut, &out).unwrap_err().to_string();
        assert!(error.contains("curl exited with 18"), "{error}");
        assert!(!out.exists());
        assert!(names(dir.path()).is_empty(), "no .part either");
    }

    #[test]
    fn ensure_encoder_writes_the_43_tensors_once_and_checks_them_after() {
        let model = model();
        let server = Server::start(Answer::Ranged(model.clone()));
        let hub = server.url("");
        let encoder = pins(&model, "mimi.encoder");
        let downsample = pins(&model, "mimi.downsample").remove(0);
        let source = Source {
            hub: &hub,
            encoder: &encoder,
            downsample: (DOWNSAMPLE_FILE, &downsample),
            ..HUB
        };
        let cache = tempfile::tempdir().unwrap();
        let cache = cache.path();
        let token = Token("hf_test".into());

        let error = ensure_encoder_from(cache, None, &source).unwrap_err();
        assert_eq!(error.to_string(), TERMS, "no token");
        assert!(server.asked().is_empty());
        assert!(!encoder_held(cache, &source));

        let path = ensure_encoder_from(cache, Some(&token), &source).unwrap();
        assert!(encoder_held(cache, &source), "a clone needs no token now");
        assert_eq!(path, cache.join(ENCODER_DIR).join(ENCODER_FILE));
        let written = std::fs::read(&path).unwrap();
        let tensors = safetensors::read(&written).unwrap();
        let original = safetensors::read(&model).unwrap();
        let unprefixed: Vec<_> = original
            .iter()
            .filter(|(name, ..)| name.starts_with("mimi."))
            .map(|(name, dtype, shape, data)| {
                (
                    name["mimi.".len()..].to_string(),
                    dtype.clone(),
                    shape.clone(),
                    *data,
                )
            })
            .collect();
        assert_eq!(
            tensors, unprefixed,
            "under their names without mimi., BF16 as fetched"
        );
        let asked = server.asked();
        assert_eq!(
            asked.len(),
            2,
            "the encoder in one range, then the downsampling"
        );
        assert_eq!(
            asked[0].path,
            format!("/{GATED_REPO}/resolve/{GATED_REVISION}/{GATED_FILE}")
        );
        let range = format!("bytes={}-{}", encoder[0].start, encoder[1].end - 1);
        assert_eq!(asked[0].range.as_deref(), Some(range.as_str()));
        assert_eq!(asked[0].authorization.as_deref(), Some("Bearer hf_test"));
        assert_eq!(
            asked[1].path,
            format!("/{OPEN_REPO}/resolve/{OPEN_REVISION}/{DOWNSAMPLE_FILE}")
        );
        assert_eq!(asked[1].authorization, None, "the open file needs no token");
        assert_eq!(names(&cache.join(ENCODER_DIR)), [ENCODER_FILE]);

        assert_eq!(ensure_encoder_from(cache, None, &source).unwrap(), path);
        assert_eq!(server.asked().len(), 2, "once there, fetched no more");

        let mut flipped = written.clone();
        *flipped.last_mut().unwrap() ^= 1;
        std::fs::write(&path, flipped).unwrap();
        assert!(!encoder_held(cache, &source), "a byte flipped");
        ensure_encoder_from(cache, Some(&token), &source).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), written);
        assert_eq!(server.asked().len(), 4, "a byte flipped, fetched again");
    }

    #[test]
    fn a_tensor_unlike_its_pin_is_not_kept() {
        let model = model();
        let server = Server::start(Answer::Ranged(model.clone()));
        let hub = server.url("");
        let mut encoder = pins(&model, "mimi.encoder");
        encoder[1].sha256 = leak("0".repeat(64));
        let downsample = pins(&model, "mimi.downsample").remove(0);
        let source = Source {
            hub: &hub,
            encoder: &encoder,
            downsample: (DOWNSAMPLE_FILE, &downsample),
            ..HUB
        };
        let cache = tempfile::tempdir().unwrap();
        let token = Token("hf_test".into());

        let error = ensure_encoder_from(cache.path(), Some(&token), &source)
            .unwrap_err()
            .to_string();

        assert!(error.contains(encoder[1].name), "{error}");
        assert!(names(&cache.path().join(ENCODER_DIR)).is_empty());
    }

    #[test]
    fn ensure_projection_reads_two_tensors() {
        let model = model();
        let server = Server::start(Answer::Ranged(model.clone()));
        let hub = server.url("");
        let [bos, speaker]: [Pin; 2] = pins(&model, "flow_lm.").try_into().ok().unwrap();
        let projection = [("english_2026-10", [speaker, bos])];
        let source = Source {
            hub: &hub,
            projection: &projection,
            ..HUB
        };
        let cache = tempfile::tempdir().unwrap();
        let cache = cache.path();

        let read = ensure_projection_from(cache, "english_2026-10", &source).unwrap();

        assert_eq!(read.speaker_proj, [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(read.bos_before_voice, [0.5, -0.5]);
        let asked = server.asked();
        assert_eq!(asked.len(), 2, "a range a tensor");
        let path = format!(
            "/{OPEN_REPO}/resolve/{OPEN_REVISION}/languages/english_2026-10/model.safetensors"
        );
        assert!(asked.iter().all(|a| a.path == path), "{asked:?}");
        assert!(asked.iter().all(|a| a.authorization.is_none()));
        assert_eq!(
            names(&cache.join(CLONE_DIR)),
            ["english_2026-10.safetensors"]
        );

        let again = ensure_projection_from(cache, "english_2026-10", &source).unwrap();
        assert_eq!(again.speaker_proj, read.speaker_proj);
        assert_eq!(server.asked().len(), 2, "read from the cache");
        assert!(ensure_projection_from(cache, "klingon", &source).is_err());
    }

    /// What `scripts/pin-tensors.py` was checked against.
    #[test]
    fn the_pins_are_where_kyutai_s_files_put_them() {
        assert_eq!(ENCODER.len(), 42);
        assert_eq!(
            (ENCODER[0].start, ENCODER[41].end),
            (200_514_188, 218_963_660)
        );
        for (a, b) in ENCODER.iter().zip(&ENCODER[1..]) {
            assert_eq!(a.end, b.start, "{} and {} are one range", a.name, b.name);
        }
        assert!(
            ENCODER
                .iter()
                .all(|p| p.name.starts_with("mimi.encoder") && p.dtype == "BF16")
        );
        assert_eq!(
            (DOWNSAMPLE.name, DOWNSAMPLE.start, DOWNSAMPLE.end),
            (
                "mimi.downsample.conv.conv.weight",
                199_465_612,
                ENCODER[0].start
            )
        );
        let packs: Vec<_> = PROJECTION.iter().map(|(pack, _)| *pack).collect();
        assert_eq!(
            packs,
            [
                "english_2026-10",
                "french",
                "german",
                "spanish",
                "portuguese",
                "italian",
                "dutch"
            ]
        );
        for (pack, [speaker, bos]) in PROJECTION {
            assert_eq!(
                (speaker.name, speaker.start, speaker.end),
                ("flow_lm.speaker_proj_weight", 27_810_890, 27_876_426),
                "{pack}"
            );
            assert_eq!(
                (bos.name, bos.start, bos.end),
                ("flow_lm.bos_before_voice", 24_904, 26_952),
                "{pack}"
            );
        }
        let pins = ENCODER.iter().chain([&DOWNSAMPLE]);
        let pins = pins.chain(PROJECTION.iter().flat_map(|(_, pins)| pins));
        for pin in pins {
            assert_eq!(pin.sha256.len(), 64, "{}", pin.name);
            let values: usize = pin.shape.iter().product();
            assert_eq!(pin.end - pin.start, 2 * values as u64, "{}", pin.name);
        }
    }
}
