//! `callbox clone`: a voice of your own, made from a recording of you (see
//! `say::clone`): a WAV file, or you reading a passage, recorded through
//! the daemon, which holds the Microphone grant.

use crate::daemon::protocol::{self, NO_MICROPHONE, RECORD_RATE, RECORD_SECONDS, Request, outcome};
use crate::out;
use anyhow::{Context, Result, anyhow, bail};
use common::ipc;
use listen::grants::Microphone;
use say::clone::{CONSENT, clone_from_samples};
use say::tts::pocket::hub::{self, Token};
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::path::Path;
use std::time::Duration;

/// What you read as callbox records you: a little over 10 s of plain
/// speech, so the recording ends mid-passage and is cut back to a pause.
pub const PASSAGE: &str = "Here is a short passage to read in your normal voice, at your own pace. The morning train was late again, so I walked along the river and watched the rowers pass under the bridge.";

/// Each step of the countdown; short in tests, which wait it out.
const BEAT: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_secs(1)
};

/// How long callbox may take to answer, opening the microphone, and then
/// between takes.
const WITHIN: Duration = Duration::from_secs(5);

/// Makes the voice `name` of the WAV file `from`, Kyutai's line first,
/// then each step and how to use it; without a file, of you, recorded
/// through the daemon at `socket`.
pub fn run(name: &str, from: Option<&Path>, socket: &Path) -> Result<()> {
    let cache = common::paths::cache_dir();
    let token = hub::token(|name| std::env::var_os(name), &common::paths::home());
    let (samples, rate, channels) = take(
        name,
        from,
        socket,
        &cache,
        token.as_ref(),
        &mut std::io::stdout(),
    )?;
    clone_from_samples(
        &cache,
        &common::paths::voices_dir(),
        name,
        &samples,
        rate,
        channels,
        token.as_ref(),
        &mut |line| out!("{line}"),
    )?;
    out!(
        "`{name}` is yours: pick it in `callbox config`, or set it with `callbox config set speech.voice {name}`, and hear it with `callbox say --voice {name} hello`; other languages are made the first time an agent speaks them."
    );
    Ok(())
}

/// What `run` makes the voice `name` of: its samples, rate and channels,
/// written about on `out`. Refused before anything is read or recorded
/// where the clone could not finish: with no `token` while Mimi's
/// encoder is not in `cache`, or, to record, with callbox at `socket` not
/// running or unable to hear you.
fn take(
    name: &str,
    from: Option<&Path>,
    socket: &Path,
    cache: &Path,
    token: Option<&Token>,
    out: &mut dyn Write,
) -> Result<(Vec<f32>, u32, usize)> {
    // A recording prints it with the passage, once the name is good.
    if from.is_some() {
        writeln!(out, "{CONSENT}")?;
    }
    say::voices::valid_id(name).map_err(|why| anyhow!(why))?;
    if token.is_none() && !hub::encoder_cached(cache) {
        bail!(hub::TERMS);
    }
    match from {
        Some(wav) => read(wav),
        None => {
            hearing(socket)?;
            Ok((record(socket, out)?, RECORD_RATE, 1))
        }
    }
}

/// Why callbox at `socket` cannot record you, if it cannot: it is not
/// running, or it has no Microphone grant, which a Mac's status alone
/// reports.
fn hearing(socket: &Path) -> Result<()> {
    let status =
        protocol::status(socket).context("callbox is not running; `callbox start` starts it")?;
    if status
        .grants
        .is_some_and(|grants| grants.microphone != Microphone::Granted)
    {
        bail!(NO_MICROPHONE);
    }
    Ok(())
}

/// Records you through the daemon at `socket`, `RECORD_SECONDS` of you
/// reading `PASSAGE`, at `RECORD_RATE`: Kyutai's line, the passage and a
/// countdown first, then the seconds as they come, on `out`, in place
/// when stdout is a terminal. The samples, fewer should the microphone
/// stop.
pub fn record(socket: &Path, out: &mut dyn Write) -> Result<Vec<f32>> {
    writeln!(
        out,
        "{CONSENT}\n\nRead this aloud once recording starts:\n\n{PASSAGE}\n"
    )?;
    for count in ["Recording in 3", "2", "1"] {
        writeln!(out, "{count}")?;
        out.flush()?;
        std::thread::sleep(BEAT);
    }
    let connection = ipc::connect_within(socket, &Request::Record.line(), WITHIN)?;
    let mut reader = BufReader::new(connection);
    let mut answer = String::new();
    reader
        .read_line(&mut answer)
        .map_err(|e| ipc::unanswered(e, WITHIN))?;
    anyhow::ensure!(
        !answer.is_empty(),
        "callbox closed the connection without answering"
    );
    outcome(answer.trim_end())?;
    let in_place = std::io::stdout().is_terminal();
    let per_second = (RECORD_RATE * 4) as usize;
    let mut bytes = Vec::with_capacity(per_second * RECORD_SECONDS as usize);
    let mut buffer = [0u8; 16_384];
    let mut shown = None;
    loop {
        let seconds = bytes.len() / per_second;
        if shown != Some(seconds) {
            let line = format!("recording… {seconds} of {RECORD_SECONDS} s");
            if in_place {
                write!(out, "\r{line}")?;
            } else {
                writeln!(out, "{line}")?;
            }
            out.flush()?;
            shown = Some(seconds);
        }
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => bytes.extend_from_slice(&buffer[..n]),
            Err(e) => return Err(ipc::unanswered(e, WITHIN)),
        }
    }
    if in_place {
        writeln!(out)?;
    }
    let (whole, _) = bytes.as_chunks::<4>();
    Ok(whole.iter().map(|b| f32::from_le_bytes(*b)).collect())
}

/// The WAV file at `path`, of any rate and channels, 8 to 32-bit integers
/// or floats: its samples interleaved, from -1 to 1, its rate and its
/// channels.
fn read(path: &Path) -> Result<(Vec<f32>, u32, usize)> {
    let read = || -> hound::Result<_> {
        let mut wav = hound::WavReader::open(path)?;
        let spec = wav.spec();
        let samples = match spec.sample_format {
            hound::SampleFormat::Float => wav.samples::<f32>().collect::<hound::Result<_>>()?,
            hound::SampleFormat::Int => {
                let full = (1u64 << spec.bits_per_sample.saturating_sub(1)) as f32;
                wav.samples::<i32>()
                    .map(|s| s.map(|s| s as f32 / full))
                    .collect::<hound::Result<_>>()?
            }
        };
        Ok((samples, spec.sample_rate, usize::from(spec.channels)))
    };
    read().with_context(|| format!("read {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::protocol::{DaemonStatus, PartStatus};
    use common::ipc::Connection;
    use listen::grants::{Grants, Microphone};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    /// A socket in `dir` whose daemon answers `record` with `play`.
    fn daemon(dir: &Path, play: impl Fn(Box<dyn Connection>) + Send + Sync + 'static) -> PathBuf {
        let socket = dir.join("d.sock");
        let play = std::sync::Arc::new(play);
        ipc::serve(&socket, move |line, connection| {
            if line == "record" {
                let play = play.clone();
                std::thread::spawn(move || play(connection));
            }
        })
        .unwrap();
        socket
    }

    #[test]
    fn the_client_prints_the_passage_and_counts_down_then_takes_the_samples() {
        let dir = tempfile::tempdir().unwrap();
        let sent: Vec<f32> = (0..2_400).map(|i| i as f32 / 2_400.0).collect();
        let bytes: Vec<u8> = sent.iter().flat_map(|s| s.to_le_bytes()).collect();
        let socket = daemon(dir.path(), move |mut client| {
            let _ = writeln!(client, "ok");
            // Split within a sample, as a stream may be.
            let _ = client.write_all(&bytes[..4_802]);
            std::thread::sleep(std::time::Duration::from_millis(20));
            let _ = client.write_all(&bytes[4_802..]);
        });
        let mut out = Vec::new();
        let samples = record(&socket, &mut out).unwrap();
        assert_eq!(samples, sent);
        let out = String::from_utf8(out).unwrap();
        for said in [CONSENT, PASSAGE, "3", "2", "1", "10 s"] {
            assert!(out.contains(said), "{said:?} not in {out:?}");
        }
        let (consent, passage, one) = (
            out.find(CONSENT).unwrap(),
            out.find(PASSAGE).unwrap(),
            out.find("1").unwrap(),
        );
        assert!(consent < passage && passage < one, "{out}");
    }

    /// A socket in `dir` whose daemon answers `status` with `grants`, and
    /// nothing else; and the lines it is sent.
    fn status_of(dir: &Path, grants: Option<Grants>) -> (PathBuf, Arc<Mutex<Vec<String>>>) {
        let socket = dir.join("s.sock");
        let asked = Arc::<Mutex<Vec<String>>>::default();
        let noted = asked.clone();
        let status = DaemonStatus {
            version: "0".into(),
            pid: 1,
            say: PartStatus::default(),
            listen: PartStatus::default(),
            grants,
        };
        let status = serde_json::to_string(&status).unwrap();
        ipc::serve(&socket, move |line, mut connection| {
            if line == "status" {
                let _ = writeln!(connection, "{status}");
            }
            noted.lock().unwrap().push(line);
        })
        .unwrap();
        (socket, asked)
    }

    /// A token, though no real one.
    fn token(home: &Path) -> Option<hub::Token> {
        hub::token(|name| (name == "HF_TOKEN").then(|| "hf_test".into()), home)
    }

    #[test]
    fn with_no_token_and_no_encoder_a_clone_is_refused_before_it_records() {
        let dir = tempfile::tempdir().unwrap();
        let (socket, asked) = status_of(dir.path(), Some(Grants::BOTH));
        let cache = dir.path().join("cache");
        let mut out = Vec::new();
        let e = take("me", None, &socket, &cache, None, &mut out).unwrap_err();
        assert_eq!(e.to_string(), hub::TERMS);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "",
            "no passage, no countdown"
        );
        assert!(asked.lock().unwrap().is_empty(), "callbox not asked");
    }

    #[test]
    fn a_callbox_that_cannot_record_you_is_found_out_before_the_countdown() {
        let dir = tempfile::tempdir().unwrap();
        let (cache, token) = (dir.path().join("cache"), token(dir.path()));
        let mut out = Vec::new();
        let none = dir.path().join("none.sock");
        let e = take("me", None, &none, &cache, token.as_ref(), &mut out).unwrap_err();
        assert_eq!(
            e.to_string(),
            "callbox is not running; `callbox start` starts it"
        );
        let unheard = Grants {
            accessibility: true,
            microphone: Microphone::NotAsked,
        };
        let (socket, asked) = status_of(dir.path(), Some(unheard));
        let e = take("me", None, &socket, &cache, token.as_ref(), &mut out).unwrap_err();
        assert_eq!(e.to_string(), NO_MICROPHONE);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "",
            "no passage, no countdown"
        );
        assert_eq!(*asked.lock().unwrap(), ["status"], "no recording asked for");
    }

    #[test]
    fn a_refusal_from_the_daemon_is_the_error() {
        let dir = tempfile::tempdir().unwrap();
        let socket = daemon(dir.path(), |mut client| {
            let _ = writeln!(
                client,
                "error: callbox has no Microphone grant; `callbox dictation on` asks for it"
            );
        });
        let e = record(&socket, &mut Vec::new()).unwrap_err();
        assert_eq!(
            e.to_string(),
            "callbox has no Microphone grant; `callbox dictation on` asks for it"
        );
    }

    /// `samples` written to a WAV file of `spec` in `dir`.
    fn wav<S: hound::Sample + Copy>(
        dir: &Path,
        spec: hound::WavSpec,
        samples: &[S],
    ) -> std::path::PathBuf {
        let path = dir.join(format!(
            "{}-{:?}.wav",
            spec.bits_per_sample, spec.sample_format
        ));
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for &s in samples {
            writer.write_sample(s).unwrap();
        }
        writer.finalize().unwrap();
        path
    }

    #[test]
    fn a_wav_of_any_rate_channels_and_depth_is_read_as_floats() {
        let dir = tempfile::tempdir().unwrap();
        let spec = |channels, sample_rate, bits_per_sample, sample_format| hound::WavSpec {
            channels,
            sample_rate,
            bits_per_sample,
            sample_format,
        };
        let int = hound::SampleFormat::Int;
        let stereo = wav(
            dir.path(),
            spec(2, 48_000, 16, int),
            &[16_384i16, -32_768, 0, 8_192],
        );
        assert_eq!(
            read(&stereo).unwrap(),
            (vec![0.5, -1.0, 0.0, 0.25], 48_000, 2)
        );
        let eight = wav(dir.path(), spec(1, 16_000, 8, int), &[64i8, -128]);
        assert_eq!(read(&eight).unwrap(), (vec![0.5, -1.0], 16_000, 1));
        let wide = wav(dir.path(), spec(1, 44_100, 32, int), &[1i32 << 30]);
        assert_eq!(read(&wide).unwrap().0, [0.5]);
        let float = wav(
            dir.path(),
            spec(1, 24_000, 32, hound::SampleFormat::Float),
            &[0.25f32, -0.75],
        );
        assert_eq!(read(&float).unwrap(), (vec![0.25, -0.75], 24_000, 1));
        let e = read(&dir.path().join("none.wav")).unwrap_err();
        assert!(format!("{e:#}").contains("none.wav"), "{e:#}");
    }
}
