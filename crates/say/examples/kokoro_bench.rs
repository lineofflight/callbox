//! Scratch: measures Kokoro through ONNX Runtime as say runs it, with the
//! Core ML provider as shipped or on the CPU alone.
//!
//! cargo run --release -p say --example kokoro_bench -- <shipped|cpu|cached DIR>

use anyhow::{Context, Result};
use ort::session::Session;
use ort::value::Tensor;
use say::language::Language;
use say::tts::g2p::Phonemizers;
use say::tts::japanese::Japanese;
use say::tts::kokoro::{Vocab, chunk_tokens};
use say::tts::multilingual::Multilingual;
use say::tts::normalize::normalize;
use say::tts::sentences::pieces;
use say::voices::Voice;
use std::time::{Duration, Instant};

const STYLE_DIM: usize = 256;

const ENGLISH: [(&str, &str); 5] = [
    ("tiny", "Done."),
    ("short", "The tests pass now."),
    (
        "medium",
        "I found the bug: the retry loop never resets its counter, so the second attempt gives up at once.",
    ),
    (
        "long",
        "I've moved the configuration loading into its own module, added a test for the missing file case, and the build is green again, though the linter still complains about two unused imports in the old code.",
    ),
    (
        "paragraph",
        "I looked at the failing test. It expects the old date format, which we changed last week. I'll update the fixture and run the suite again.",
    ),
];

const SPANISH: [(&str, &str); 5] = [
    ("tiny", "Listo."),
    ("short", "Las pruebas pasan ahora."),
    (
        "medium",
        "Encontré el error: el bucle de reintentos nunca reinicia su contador, así que el segundo intento se rinde enseguida.",
    ),
    (
        "long",
        "He movido la carga de la configuración a su propio módulo, he añadido una prueba para el caso del archivo que falta, y la compilación vuelve a estar en verde, aunque el linter todavía se queja de dos importaciones sin usar.",
    ),
    (
        "paragraph",
        "Miré la prueba que falla. Espera el formato de fecha antiguo, que cambiamos la semana pasada. Voy a actualizar los datos de prueba y ejecutar la batería otra vez.",
    ),
];

const REPS: usize = 5;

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

/// Peak resident set, in MB (ru_maxrss is bytes on macOS).
fn peak_rss_mb() -> f64 {
    // SAFETY: as above.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        usage
    };
    usage.ru_maxrss as f64 / (1 << 20) as f64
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

struct Engine {
    session: std::sync::Mutex<Session>,
    vocab: Vocab,
    phonemizers: Phonemizers,
    multilingual: Multilingual,
    japanese: Japanese,
}

fn read_table(voice: &Voice) -> Result<Vec<f32>> {
    let bytes = std::fs::read(say::models::voice_path(voice)?)?;
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect())
}

impl Engine {
    fn phonemes(&self, text: &str, language: Language, voice: &Voice) -> Result<String> {
        Ok(match language {
            Language::English => self
                .phonemizers
                .get(voice.accent())
                .phonemize(&normalize(text))?,
            Language::Japanese => {
                let english = self.phonemizers.get(voice.accent());
                self.japanese.phonemize(text, &english)?
            }
            _ => {
                let american = self.phonemizers.american();
                self.multilingual
                    .phonemize_with(language, text, american.as_deref())
            }
        })
    }

    fn speak(&self, text: &str, language: Language, voice: &Voice, table: &[f32]) -> Result<Vec<f32>> {
        let phonemes = self.phonemes(text, language, voice)?;
        let ids = self.vocab.encode(&phonemes);
        let mut samples = Vec::new();
        for chunk in chunk_tokens(&ids, self.vocab.space(), table.len() / STYLE_DIM - 1) {
            let n = chunk.len();
            let style = table[n * STYLE_DIM..(n + 1) * STYLE_DIM].to_vec();
            let mut padded = vec![0];
            padded.extend_from_slice(&chunk);
            padded.push(0);
            let input_ids = Tensor::from_array(([1usize, n + 2], padded))?;
            let style = Tensor::from_array(([1usize, STYLE_DIM], style))?;
            let speed = Tensor::from_array(([1usize], vec![1.0f32]))?;
            let mut session = self.session.lock().unwrap();
            let outputs = session.run(
                ort::inputs!["input_ids" => input_ids, "style" => style, "speed" => speed],
            )?;
            let (_, audio) = outputs["waveform"].try_extract_tensor::<f32>()?;
            samples.extend_from_slice(audio);
        }
        Ok(samples)
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let backend = args.first().map(String::as_str).unwrap_or("shipped");
    let providers: Vec<ort::ep::ExecutionProviderDispatch> = match backend {
        "shipped" => vec![ort::ep::CoreML::default().build()],
        "cpu" => Vec::new(),
        "cached" => vec![
            ort::ep::CoreML::default()
                .with_model_cache_dir(args.get(1).context("cached needs a directory")?)
                .build(),
        ],
        other => anyhow::bail!("unknown backend {other}"),
    };

    let (cpu0, wall0) = (cpu(), Instant::now());
    let session = Session::builder(&say::tts::environment()?)?
        .with_log_level(ort::logging::LogLevel::Verbose)
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .with_execution_providers(providers)
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .commit_from_file(say::models::path("kokoro")?)?;
    let engine = Engine {
        session: std::sync::Mutex::new(session),
        vocab: Vocab::embedded()?,
        phonemizers: Phonemizers::default(),
        multilingual: Multilingual::default(),
        japanese: Japanese::default(),
    };
    let load_ms = wall0.elapsed().as_secs_f64() * 1e3;
    let load_cpu_ms = (cpu() - cpu0).as_secs_f64() * 1e3;
    println!(
        "backend {backend}: loaded in {load_ms:.0} ms, {load_cpu_ms:.0} ms CPU, RSS {:.0} MB",
        rss_mb()
    );

    for (language, voice_id, texts) in [
        (Language::English, "bf_emma", ENGLISH),
        (Language::Spanish, "ef_dora", SPANISH),
    ] {
        let voice = say::voices::find(voice_id).unwrap();
        let table = read_table(voice)?;
        // The first call warms the phonemiser and, on Core ML, compiles.
        let (cpu1, wall1) = (cpu(), Instant::now());
        engine.speak(texts[1].1, language, voice, &table)?;
        println!(
            "{:?} first call: {:.0} ms, {:.0} ms CPU",
            language,
            wall1.elapsed().as_secs_f64() * 1e3,
            (cpu() - cpu1).as_secs_f64() * 1e3
        );
        println!("| {:?} | text | audio s | wall ms | first audio ms | CPU ms | CPU/audio s |", language);
        for (name, text) in texts {
            let parts = pieces(text, language);
            let mut walls = Vec::new();
            let mut firsts = Vec::new();
            let mut cpus = Vec::new();
            let mut audio = 0.0;
            for rep in 0..=REPS {
                let (c, w) = (cpu(), Instant::now());
                let mut first = None;
                let mut samples = 0;
                for part in &parts {
                    samples += engine.speak(part.text, language, voice, &table)?.len();
                    first.get_or_insert(w.elapsed());
                }
                if rep == 0 {
                    continue; // warm-up
                }
                walls.push(w.elapsed().as_secs_f64() * 1e3);
                firsts.push(first.unwrap().as_secs_f64() * 1e3);
                cpus.push((cpu() - c).as_secs_f64() * 1e3);
                audio = samples as f64 / 24_000.0;
            }
            let c = median(cpus);
            println!(
                "| | {name} ({} pieces) | {audio:.2} | {:.0} | {:.0} | {c:.0} | {:.0} |",
                parts.len(),
                median(walls),
                median(firsts),
                c / audio
            );
        }
    }
    println!("RSS now {:.0} MB, peak {:.0} MB", rss_mb(), peak_rss_mb());
    Ok(())
}
