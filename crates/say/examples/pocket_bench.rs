//! Scratch: measures Pocket TTS as say runs it on a Mac, through Core ML.
//!
//! cargo run --release -p say --example pocket_bench -- [--temperature 0.3] [--runs 5]
//!     [--flowlm cpu|gpu|ane] [--label <dir>] [--all-languages]
//!     [--cache <dir>] [--only en,de,nl,fr,es,pt,it] [--more]
//!
//! Speaks the bake-off's 5 English sentences in charles and alba (with
//! `--more`, 10 more, with numbers, acronyms and numbers that end a
//! sentence), its Dutch and French ones and 4 more of each in daan and
//! estelle, and the German, Spanish, Portuguese and Italian round trips' 5
//! in juergen, lola, charles and giovanni, or the languages `--only` names, a
//! piece at a time as say does (`sentences::pieces`), a warm-up and then
//! `--runs` times each. For each: the audio made; the wall time for all of
//! it; until the first frame was decoded, which a player taking frames
//! could start on; until the first piece was done, which say starts on;
//! the process's CPU time per second of audio; the level of the audio
//! before say brings it to its peak; and the time spent in each model a
//! frame. Each run's audio, as say plays it, its pieces 0.3 s apart, goes
//! to `target/pocket-parakeet/bench/<label>/`, `t<temperature>` unless
//! given, for the ear: listen's v3 makes words up across pieces joined with
//! no pause. `--flowlm` puts Core ML's FlowLM elsewhere than say does. Then
//! the resident set once each language is loaded and, with
//! `--all-languages`, with every pack loaded. Every file is read from the
//! cache, say's or `--cache`'s (a cache of links like the tests'
//! `clips::linked`), and fetched from nowhere: fetch them first. Each
//! language is spoken from the pack the table in `tts::pocket::packs`
//! names; to measure another, change its line there.

#[cfg(target_os = "macos")]
mod mac {
    use anyhow::{Context, Result};
    use objc2_core_ml::MLComputeUnits;
    use say::language::Language;
    use say::tts::pocket::coreml::CoreMl;
    use say::tts::pocket::packs::Format;
    use say::tts::pocket::{Backend, Pocket, SAMPLE_RATE, Session, Snapshot};
    use say::tts::sentences::pieces;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// The bake-off's sentences (`target/tts-bakeoff/sentences.json`), each
    /// language's first, the others `scripts/pocket-reference.sh` has, and
    /// for German, Spanish, Portuguese and Italian their round trips' 5.
    const SENTENCES: [(&str, Language, &str); 45] = [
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
            "6",
            Language::English,
            "The build took 14 minutes, so I've split the integration tests across 4 runners.",
        ),
        (
            "7",
            Language::English,
            "I've updated the API client, and the JSON parser now handles empty arrays.",
        ),
        (
            "8",
            Language::English,
            "The SSH key on the CI server had expired, so every deploy failed.",
        ),
        (
            "9",
            Language::English,
            "I've bumped the timeout to 30 seconds, and the flaky test hasn't failed since.",
        ),
        (
            "10",
            Language::English,
            "There are 3 open pull requests, and the oldest one has been waiting for 12 days.",
        ),
        (
            "11",
            Language::English,
            "The error count dropped from 90 to 7.",
        ),
        (
            "12",
            Language::English,
            "Of the 40 tests in that file, the one that fails is number 17.",
        ),
        (
            "13",
            Language::English,
            "The queue was backed up all morning, but it's now down to 3.",
        ),
        (
            "14",
            Language::English,
            "I've raised the retry limit from 5 to 8.",
        ),
        (
            "15",
            Language::English,
            "The URL in the README still pointed at the old docs, so I've fixed it.",
        ),
        (
            "1",
            Language::German,
            "Ich habe den Fehler gefunden, und die Tests laufen wieder durch.",
        ),
        (
            "2",
            Language::German,
            "Die neue Version ist fertig, aber ich möchte zuerst die Dokumentation aktualisieren.",
        ),
        (
            "3",
            Language::German,
            "Das Skript läuft jetzt in 12 Sekunden statt in fast einer ganzen Minute.",
        ),
        (
            "4",
            Language::German,
            "Der Fehler war ein Wettlauf zwischen zwei Threads, nicht der Parser.",
        ),
        (
            "5",
            Language::German,
            "Soll ich die Änderungen in den Hauptzweig übernehmen, oder willst du sie zuerst selbst ansehen?",
        ),
        (
            "1",
            Language::Dutch,
            "Ik heb de bug gevonden en de tests slagen weer.",
        ),
        (
            "2",
            Language::Dutch,
            "De nieuwe versie staat klaar, maar ik wil eerst de documentatie nog even bijwerken.",
        ),
        (
            "3",
            Language::Dutch,
            "Het script draait nu in 12 seconden in plaats van bijna een volle minuut.",
        ),
        (
            "4",
            Language::Dutch,
            "Er zat een fout in de configuratie, waardoor de server bij het opstarten steeds vastliep.",
        ),
        (
            "5",
            Language::Dutch,
            "Zal ik de wijzigingen samenvoegen met de hoofdtak, of wil je ze eerst zelf bekijken?",
        ),
        (
            "1",
            Language::French,
            "J'ai trouvé le bug et les tests passent à nouveau.",
        ),
        (
            "2",
            Language::French,
            "La nouvelle version est prête, mais je voudrais d'abord mettre à jour la documentation.",
        ),
        (
            "3",
            Language::French,
            "Le script tourne maintenant en 12 secondes au lieu d'une minute entière.",
        ),
        (
            "4",
            Language::French,
            "Il y avait une erreur dans la configuration, et le serveur se bloquait à chaque démarrage.",
        ),
        (
            "5",
            Language::French,
            "Veux-tu que je fusionne les modifications dans la branche principale, ou préfères-tu les relire d'abord ?",
        ),
        (
            "1",
            Language::Spanish,
            "Listo, he corregido la prueba y subido el cambio a la rama de staging.",
        ),
        (
            "2",
            Language::Spanish,
            "He revisado el código y encontré un error en la función que calcula los impuestos.",
        ),
        (
            "3",
            Language::Spanish,
            "Las pruebas pasan ahora, pero el despliegue tarda más de lo habitual.",
        ),
        (
            "4",
            Language::Spanish,
            "¿Quieres que actualice las dependencias antes de abrir la solicitud de cambios?",
        ),
        (
            "5",
            Language::Spanish,
            "No he podido conectar con la base de datos, así que voy a reintentarlo en un minuto.",
        ),
        (
            "1",
            Language::Portuguese,
            "Pronto, corrigi o teste e enviei a alteração para o ramo principal.",
        ),
        (
            "2",
            Language::Portuguese,
            "Revisei o código e encontrei um erro na função que calcula os impostos.",
        ),
        (
            "3",
            Language::Portuguese,
            "Os testes passam agora, mas a implantação está demorando mais do que o normal.",
        ),
        (
            "4",
            Language::Portuguese,
            "Você quer que eu atualize as dependências antes de abrir o pedido de mudança?",
        ),
        (
            "5",
            Language::Portuguese,
            "Não consegui me conectar ao banco de dados, então vou tentar de novo em um minuto.",
        ),
        (
            "1",
            Language::Italian,
            "Fatto, ho corretto il test e caricato la modifica sul ramo principale.",
        ),
        (
            "2",
            Language::Italian,
            "Ho controllato il codice e ho trovato un errore nella funzione che calcola le tasse.",
        ),
        (
            "3",
            Language::Italian,
            "I test ora passano, ma il rilascio richiede più tempo del solito.",
        ),
        (
            "4",
            Language::Italian,
            "Vuoi che aggiorni le dipendenze prima di aprire la richiesta di modifica?",
        ),
        (
            "5",
            Language::Italian,
            "Non sono riuscito a connettermi al database, quindi riprovo tra un minuto.",
        ),
    ];

    /// Who speaks each language, in the order they are measured.
    const SPEAKERS: [(Language, &str); 8] = [
        (Language::English, "charles"),
        (Language::English, "alba"),
        (Language::German, "juergen"),
        (Language::Dutch, "daan"),
        (Language::French, "estelle"),
        (Language::Spanish, "lola"),
        (Language::Portuguese, "rafael"),
        (Language::Italian, "giovanni"),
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

        fn prefill(&self, conditioning: &[f32]) -> Result<Snapshot> {
            self.inner.prefill(conditioning)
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
        for (i, piece) in pieces(text).iter().enumerate() {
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
        let more = args.iter().any(|a| a == "--more");
        let only: Vec<Language> = match value("--only") {
            None => SPEAKERS.iter().map(|(l, _)| *l).collect(),
            Some(codes) => codes
                .split(',')
                .map(|c| Language::from_code(c).with_context(|| format!("--only {c}")))
                .collect::<Result<_>>()?,
        };
        let cache = match value("--cache") {
            Some(dir) => PathBuf::from(dir),
            None => say::models::cache_dir()?,
        };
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
        let pinned = cache.clone();
        let pocket = Pocket::with_loader(
            &cache,
            move |files| {
                // Nothing is fetched: each file is checked against its pin.
                for file in files {
                    let path = pinned.join(file.file.as_ref());
                    common::verify::verify(&path, file.sha256, file.min_bytes)
                        .context("the bench fetches nothing: fetch the packs first")?;
                }
                Ok(())
            },
            Format::CoreMl,
            move |dir| {
                let inner: Box<dyn Backend> = Box::new(CoreMl::load_on(dir, flowlm)?);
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
        let speakers: Vec<_> = SPEAKERS.iter().filter(|(l, _)| only.contains(l)).collect();
        for (k, &&(language, voice)) in speakers.iter().enumerate() {
            for &(n, _, text) in SENTENCES.iter().filter(|(n, l, _)| {
                *l == language && (more || n.parse::<usize>().is_ok_and(|n| n <= 5))
            }) {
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
            if speakers
                .get(k + 1)
                .is_none_or(|(next, _)| *next != language)
            {
                println!(
                    "RSS with {:?} loaded, after speaking: {:.0} MB",
                    pocket.loaded(),
                    rss_mb()
                );
            }
        }
        if all {
            for language in Language::offered() {
                let started = Instant::now();
                speak(&pocket, &clock, "Ok.", language, "charles")?;
                println!(
                    "{} loaded and spoken in {:.0} ms",
                    language.name(),
                    started.elapsed().as_secs_f64() * 1e3
                );
            }
            println!("loaded: {:?}", pocket.loaded());
            println!("RSS with every pack loaded: {:.0} MB", rss_mb());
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
    eprintln!("this measures Pocket on a Mac, through Core ML");
}
