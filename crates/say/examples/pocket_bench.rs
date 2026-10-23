//! Scratch: measures Pocket TTS as say runs it on a Mac, through Core ML,
//! or with `--onnx` through ONNX Runtime, as every other system runs it.
//!
//! cargo run --release -p say --example pocket_bench -- [--temperature 0.3] [--runs 5]
//!     [--flowlm cpu|gpu|ane] [--onnx] [--label <dir>] [--all-languages]
//!
//! Speaks the bake-off's 5 English sentences in charles and alba and its
//! German one in juergen, a piece at a time as say does (`sentences::pieces`),
//! a warm-up and then `--runs` times each. For each: the audio made; the
//! wall time for all of it; until the first frame was decoded, which a
//! player taking frames could start on; until the first piece was done,
//! which say starts on; the process's CPU time per second of audio; the
//! level of the audio before say brings it to its peak; and the time
//! spent in each model a frame. Each run's audio, as say plays it, its
//! pieces 0.3 s apart, goes to `target/pocket-parakeet/bench/<label>/`,
//! `t<temperature>` unless given, for the ear: listen's v3 makes words up
//! across pieces joined with no pause. `--flowlm` puts Core ML's FlowLM
//! elsewhere than say does. Then the resident set with English loaded and,
//! with `--all-languages`, with every pack loaded, each from the cache:
//! fetch them first. Through ONNX, the cache holds English alone unless
//! fetched, so `--onnx` speaks English alone.

#[cfg(target_os = "macos")]
mod mac {
    use anyhow::{Context, Result};
    use objc2_core_ml::MLComputeUnits;
    use say::language::Language;
    use say::tts::pocket::coreml::CoreMl;
    use say::tts::pocket::onnx::Onnx;
    use say::tts::pocket::packs::Format;
    use say::tts::pocket::{Backend, Pocket, SAMPLE_RATE, Session, Snapshot};
    use say::tts::sentences::pieces;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// The bake-off's sentences (`target/tts-bakeoff/sentences.json`).
    const SENTENCES: [(&str, Language, &str); 6] = [
        ("1", Language::English, "Done. The tests pass."),
        (
            "2",
            Language::English,
            "The suite now runs in 42 seconds, down from 3 minutes, and the last release went out on March 3, 2026.",
        ),
        (
            "3",
            Language::English,
            "I've pushed the fix to the README and bumped Kubernetes to 1.31.",
        ),
        (
            "4",
            Language::English,
            "The failure was a race between the two listeners, not the parser. I've put a lock around the socket, and the test that caught it now passes fifty runs in a row.",
        ),
        (
            "5",
            Language::English,
            "Well, that's one way to find out the config file was empty.",
        ),
        (
            "1",
            Language::German,
            "Ich habe den Fehler gefunden, und die Tests laufen wieder durch.",
        ),
    ];

    /// Time spent in each stage since the last `take`, and when the first
    /// frame was decoded.
    #[derive(Default)]
    struct Clock {
        prefill: Duration,
        step: Duration,
        flow: Duration,
        decode: Duration,
        frames: usize,
        first: Option<Instant>,
    }

    /// A backend that times the one it wraps.
    struct Timed {
        inner: Box<dyn Backend>,
        clock: Arc<Mutex<Clock>>,
    }

    struct TimedSession<'a> {
        inner: Box<dyn Session + 'a>,
        clock: Arc<Mutex<Clock>>,
    }

    impl Backend for Timed {
        fn embed(&self, ids: &[u32]) -> Result<Vec<f32>> {
            let started = Instant::now();
            let embeddings = self.inner.embed(ids)?;
            self.clock.lock().unwrap().prefill += started.elapsed();
            Ok(embeddings)
        }

        fn bos(&self) -> &[f32] {
            self.inner.bos()
        }

        fn session(&self, voice: &Snapshot, text: &[f32]) -> Result<Box<dyn Session + '_>> {
            let started = Instant::now();
            let inner = self.inner.session(voice, text)?;
            self.clock.lock().unwrap().prefill += started.elapsed();
            Ok(Box::new(TimedSession {
                inner,
                clock: self.clock.clone(),
            }))
        }

        fn layers(&self) -> usize {
            self.inner.layers()
        }
    }

    impl Session for TimedSession<'_> {
        fn step(&mut self, latent: &[f32]) -> Result<(Vec<f32>, f32)> {
            let started = Instant::now();
            let out = self.inner.step(latent)?;
            self.clock.lock().unwrap().step += started.elapsed();
            Ok(out)
        }

        fn flow(&mut self, transformer_out: &[f32], noise: &[f32]) -> Result<Vec<f32>> {
            let started = Instant::now();
            let out = self.inner.flow(transformer_out, noise)?;
            self.clock.lock().unwrap().flow += started.elapsed();
            Ok(out)
        }

        fn decode(&mut self, latent: &[f32]) -> Result<Vec<f32>> {
            let started = Instant::now();
            let out = self.inner.decode(latent)?;
            let mut clock = self.clock.lock().unwrap();
            clock.decode += started.elapsed();
            clock.frames += 1;
            clock.first.get_or_insert_with(Instant::now);
            Ok(out)
        }
    }

    /// The process's CPU time so far, user and system.
    fn cpu() -> Duration {
        // SAFETY: getrusage fills the struct it is given.
        let usage = unsafe {
            let mut usage: libc::rusage = std::mem::zeroed();
            libc::getrusage(libc::RUSAGE_SELF, &mut usage);
            usage
        };
        let tv = |t: libc::timeval| Duration::new(t.tv_sec as u64, t.tv_usec as u32 * 1000);
        tv(usage.ru_utime) + tv(usage.ru_stime)
    }

    /// Resident set now, in MB, as ps reports it for this process.
    fn rss_mb() -> f64 {
        let out = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<f64>()
            .unwrap_or(0.0)
            / 1024.0
    }

    fn median(mut v: Vec<f64>) -> f64 {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    }

    fn write(path: &std::path::Path, samples: &[f32]) -> Result<()> {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut wav = hound::WavWriter::create(path, spec)?;
        for &s in samples {
            wav.write_sample(s)?;
        }
        wav.finalize()?;
        Ok(())
    }

    /// The pause between pieces, as the ear hears them: 0.3 s.
    const PAUSE: usize = SAMPLE_RATE as usize * 3 / 10;

    /// One run of a sentence, a piece at a time.
    struct Run {
        audio: Vec<f32>,
        /// The speech's length, without the pauses.
        seconds: f64,
        raw_rms: f64,
        wall: Duration,
        cpu: Duration,
        first_frame: Duration,
        first_piece: Duration,
    }

    fn speak(
        pocket: &Pocket,
        clock: &Mutex<Clock>,
        text: &str,
        language: Language,
        voice: &str,
    ) -> Result<Run> {
        clock.lock().unwrap().first = None;
        let (cpu0, wall0) = (cpu(), Instant::now());
        let mut audio = Vec::new();
        let mut raw = Vec::new();
        let mut first_piece = None;
        for (i, piece) in pieces(text, language).iter().enumerate() {
            let pcm = pocket.synthesize_raw(piece.text, language, voice)?;
            first_piece.get_or_insert_with(|| wall0.elapsed());
            raw.extend_from_slice(&pcm.samples);
            // As say plays it: each piece brought to its peak, after a pause.
            if i > 0 {
                audio.extend(std::iter::repeat_n(0.0, PAUSE));
            }
            let peak = pcm.samples.iter().fold(0.0f32, |p, s| p.max(s.abs()));
            let gain = if peak > 1e-4 { 0.95 / peak } else { 1.0 };
            audio.extend(pcm.samples.iter().map(|s| s * gain));
        }
        let wall = wall0.elapsed();
        let first = clock.lock().unwrap().first.context("no frame")?;
        Ok(Run {
            audio,
            seconds: raw.len() as f64 / SAMPLE_RATE as f64,
            raw_rms: say::engine::rms(&raw) as f64,
            wall,
            cpu: cpu() - cpu0,
            first_frame: first - wall0,
            first_piece: first_piece.unwrap_or(wall),
        })
    }

    pub fn main() -> Result<()> {
        tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .with_ansi(false)
            .with_writer(std::io::stderr)
            .init();
        let args: Vec<String> = std::env::args().skip(1).collect();
        let value = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let temperature: f32 = value("--temperature").map_or(Ok(0.3), |t| t.parse())?;
        let runs: usize = value("--runs").map_or(Ok(5), |n| n.parse())?;
        let all = args.iter().any(|a| a == "--all-languages");
        let onnx = args.iter().any(|a| a == "--onnx");
        let flowlm = match value("--flowlm").as_deref() {
            None | Some("cpu") => MLComputeUnits::CPUOnly,
            Some("gpu") => MLComputeUnits::CPUAndGPU,
            Some("ane") => MLComputeUnits::CPUAndNeuralEngine,
            Some(other) => anyhow::bail!("--flowlm {other}: cpu, gpu or ane"),
        };
        let out = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/pocket-parakeet/bench")
            .join(value("--label").unwrap_or(format!("t{temperature}")));
        std::fs::create_dir_all(&out)?;

        let clock = Arc::new(Mutex::new(Clock::default()));
        let timed = clock.clone();
        let (cpu0, wall0) = (cpu(), Instant::now());
        let pocket = Pocket::with_loader(
            &say::models::cache_dir()?,
            |files| {
                // Nothing is fetched: each file is checked against its pin.
                for file in files {
                    let path = say::models::cache_dir()?.join(file.file.as_ref());
                    common::verify::verify(&path, file.sha256, file.min_bytes)
                        .context("the bench fetches nothing: fetch the packs first")?;
                }
                Ok(())
            },
            if onnx { Format::Onnx } else { Format::CoreMl },
            move |dir| {
                let inner: Box<dyn Backend> = if onnx {
                    Box::new(Onnx::load(dir, &say::tts::environment()?)?)
                } else {
                    Box::new(CoreMl::load_on(dir, flowlm)?)
                };
                Ok(Box::new(Timed {
                    inner,
                    clock: timed.clone(),
                }) as Box<dyn Backend>)
            },
        )?
        .at_temperature(temperature);
        println!(
            "{}, temperature {temperature}: English loaded in {:.0} ms, {:.0} ms CPU",
            pocket.engine(),
            wall0.elapsed().as_secs_f64() * 1e3,
            (cpu() - cpu0).as_secs_f64() * 1e3
        );

        println!(
            "| clip | audio s | wall ms | first frame ms | first piece ms | CPU ms / audio s | wall / audio s | raw RMS dB | prefill ms | step ms/frame | flow ms/frame | decode ms/frame |"
        );
        println!("|---|---|---|---|---|---|---|---|---|---|---|---|");
        let mut warmed = Vec::new();
        let voices: &[&str] = if onnx {
            &["charles"]
        } else {
            &["charles", "alba", "juergen"]
        };
        for &voice in voices {
            if voice == "juergen" {
                println!(
                    "RSS with English loaded, after speaking: {:.0} MB",
                    rss_mb()
                );
            }
            for &(n, language, text) in &SENTENCES {
                let english = language == Language::English;
                if english != (voice != "juergen") {
                    continue;
                }
                if !warmed.contains(&(language, voice)) {
                    speak(&pocket, &clock, "Hello there, one moment.", language, voice)?;
                    warmed.push((language, voice));
                }
                *clock.lock().unwrap() = Clock::default();
                let runs: Vec<Run> = (0..runs)
                    .map(|_| speak(&pocket, &clock, text, language, voice))
                    .collect::<Result<_>>()?;
                let c = std::mem::take(&mut *clock.lock().unwrap());
                let name = format!("{}-{voice}-{n}", language.code());
                for (k, run) in runs.iter().enumerate() {
                    write(&out.join(format!("{name}-r{}.wav", k + 1)), &run.audio)?;
                }
                let audio = median(runs.iter().map(|r| r.seconds).collect());
                let ms = |d: Duration| d.as_secs_f64() * 1e3;
                let frames = c.frames.max(1) as f64;
                let n = runs.len() as f64;
                println!(
                    "| {name} | {audio:.2} | {:.0} | {:.0} | {:.0} | {:.0} | {:.2} | {:.1} | {:.1} | {:.2} | {:.2} | {:.2} |",
                    median(runs.iter().map(|r| ms(r.wall)).collect()),
                    median(runs.iter().map(|r| ms(r.first_frame)).collect()),
                    median(runs.iter().map(|r| ms(r.first_piece)).collect()),
                    median(runs.iter().map(|r| ms(r.cpu) / r.seconds).collect()),
                    median(
                        runs.iter()
                            .map(|r| r.wall.as_secs_f64() / r.seconds)
                            .collect()
                    ),
                    median(runs.iter().map(|r| 20.0 * r.raw_rms.log10()).collect()),
                    ms(c.prefill) / n,
                    ms(c.step) / frames,
                    ms(c.flow) / frames,
                    ms(c.decode) / frames,
                );
            }
        }
        println!(
            "RSS with {:?} loaded, after speaking: {:.0} MB",
            pocket.loaded(),
            rss_mb()
        );
        if all {
            for language in [
                Language::French,
                Language::Spanish,
                Language::Portuguese,
                Language::Italian,
            ] {
                let started = Instant::now();
                speak(&pocket, &clock, "Ok.", language, "charles")?;
                println!(
                    "{} loaded and spoken in {:.0} ms",
                    language.name(),
                    started.elapsed().as_secs_f64() * 1e3
                );
            }
            println!("loaded: {:?}", pocket.loaded());
            println!("RSS with all six packs loaded: {:.0} MB", rss_mb());
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    mac::main()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("this measures Pocket on a Mac, through Core ML or, with --onnx, ONNX Runtime");
}
