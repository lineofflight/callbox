//! The chunk sweep: listen's recognisers on directories of recordings,
//! each `<name>.wav` beside the `<name>.txt` said in it, heard as the
//! microphone delivers them, 80 ms at a time. It prints a Markdown table
//! per directory, a row per engine and window: the mean of the
//! recordings' word error rates and the rate over all their words, the
//! worst recording, the mean wall time of a step (encoding a window
//! and decoding it), the longest a word waits for its text, and the CPU
//! the process spent. It needs the models in the cache, and a Mac.
//!
//! `cargo run --release -p listen --example sweep -- <dir>... [--only
//! <text>,...] [--heard]`: `--only` keeps the rows whose label holds one of
//! the texts, `--heard` prints what each recording was heard as to stderr.

#[cfg(target_os = "macos")]
#[path = "../tests/wer/mod.rs"]
mod wer;

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("the sweep compares the Core ML engines, so it runs on a Mac");
}

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    sweep::run()
}

#[cfg(target_os = "macos")]
mod sweep {
    use super::wer::{wer, words};
    use anyhow::{Context, Result};
    use listen::engine::window::{Layout, Windower};
    use listen::engine::{self, Recognizer, coreml, v3};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    /// 80 ms, as the microphone delivers it.
    const PIECE: usize = 1280;
    const FRAME_MS: usize = 80;

    struct Recording {
        name: String,
        samples: Vec<f32>,
        said: String,
    }

    #[derive(Clone, Copy)]
    enum Engine {
        /// Parakeet Unified at a latency, and the window its export has.
        Unified(u32, Layout),
        V3(Layout),
    }

    impl Engine {
        fn label(self) -> String {
            match self {
                Engine::Unified(latency, _) => format!("Unified {latency} ms"),
                Engine::V3(layout) => format!("v3 {}+{}", layout.chunk, layout.right),
            }
        }

        fn layout(self) -> Layout {
            match self {
                Engine::Unified(_, layout) | Engine::V3(layout) => layout,
            }
        }

        fn load(self, models: &Path) -> Result<Box<dyn Recognizer>> {
            Ok(match self {
                Engine::Unified(latency, _) => Box::new(coreml::CoreMl::load(models, latency)?),
                Engine::V3(layout) => Box::new(v3::load(models, layout)?),
            })
        }
    }

    fn engines() -> Vec<Engine> {
        let unified = |chunk, right| Layout {
            left: 70,
            chunk,
            right,
        };
        let mut engines = vec![
            Engine::Unified(640, unified(7, 1)),
            Engine::Unified(320, unified(2, 2)),
        ];
        for chunk in [25, 12, 6] {
            for holdback in [0, 6, 12] {
                engines.push(Engine::V3(Layout::v3(chunk, holdback)));
            }
        }
        // For reference, a recording of up to 12 s heard whole, in one step
        // at the end, as v3 was made to hear.
        engines.push(Engine::V3(Layout::v3(150, 0)));
        engines
    }

    struct Row {
        label: String,
        layout: Layout,
        mean: f64,
        /// Words misheard over words said, across the corpus.
        pooled: f64,
        worst: (String, f64),
        step: Duration,
        cpu: f64,
    }

    pub fn run() -> Result<()> {
        let mut dirs = Vec::new();
        let (mut only, mut heard) = (None, false);
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--only" => only = Some(args.next().context("--only takes a text")?),
                "--heard" => heard = true,
                _ => dirs.push(PathBuf::from(arg)),
            }
        }
        anyhow::ensure!(!dirs.is_empty(), "give a directory of recordings");
        let corpora = dirs
            .iter()
            .map(|dir| recordings(dir).map(|r| (dir.clone(), r)))
            .collect::<Result<Vec<_>>>()?;
        let models = common::paths::cache_dir();
        let mut rows: Vec<Vec<Row>> = corpora.iter().map(|_| Vec::new()).collect();
        for engine in engines() {
            let label = engine.label();
            if only
                .as_ref()
                .is_some_and(|only: &String| !only.split(',').any(|text| label.contains(text)))
            {
                continue;
            }
            eprintln!("{label}");
            let mut recognizer = engine.load(&models)?;
            engine::transcribe(recognizer.as_mut(), &vec![0.0; 16_000], 1600)?;
            for ((_, recordings), rows) in corpora.iter().zip(&mut rows) {
                let cpu = cpu_seconds()?;
                let (mut rates, mut steps, mut stepping) = (Vec::new(), 0, Duration::ZERO);
                let (mut wrong, mut said) = (0.0, 0);
                for recording in recordings {
                    let (text, n, time) = hear(recognizer.as_mut(), engine.layout(), recording)?;
                    if heard {
                        eprintln!("  {}: {text:?}", recording.name);
                    }
                    let rate = wer(&recording.said, &text);
                    let count = words(&recording.said).len();
                    (wrong, said) = (wrong + rate * count as f64, said + count);
                    rates.push((recording.name.clone(), rate));
                    (steps, stepping) = (steps + n, stepping + time);
                }
                let worst = rates
                    .iter()
                    .cloned()
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap_or_default();
                rows.push(Row {
                    label: label.clone(),
                    layout: engine.layout(),
                    mean: rates.iter().map(|r| r.1).sum::<f64>() / rates.len().max(1) as f64,
                    pooled: wrong / said.max(1) as f64,
                    worst,
                    step: stepping / steps.max(1) as u32,
                    cpu: cpu_seconds()? - cpu,
                });
            }
        }
        for ((dir, recordings), rows) in corpora.iter().zip(&rows) {
            let seconds: f64 = recordings
                .iter()
                .map(|r| r.samples.len() as f64 / 16_000.0)
                .sum();
            println!(
                "\n### {} ({} recording{}, {:.0} s)\n",
                dir.display(),
                recordings.len(),
                if recordings.len() == 1 { "" } else { "s" },
                seconds
            );
            println!(
                "| engine | chunk | holdback | mean WER | all words | worst | step | delay | CPU |"
            );
            println!("| --- | --: | --: | --: | --: | --- | --: | --: | --: |");
            for row in rows {
                let step = row.step.as_secs_f64() * 1000.0;
                let wait = (row.layout.chunk + row.layout.right) * FRAME_MS;
                println!(
                    "| {} | {} | {} | {:.2}% | {:.2}% | {} {:.1}% | {:.0} ms | {:.0} ms | {:.1} s |",
                    row.label,
                    row.layout.chunk,
                    row.layout.right,
                    100.0 * row.mean,
                    100.0 * row.pooled,
                    row.worst.0,
                    100.0 * row.worst.1,
                    step,
                    wait as f64 + step,
                    row.cpu,
                );
            }
        }
        Ok(())
    }

    /// Hear `recording` 80 ms at a time and return the text, the steps the
    /// recogniser ran, and the time they took: a windower beside it counts
    /// the steps each piece sets off.
    fn hear(
        recognizer: &mut dyn Recognizer,
        layout: Layout,
        recording: &Recording,
    ) -> Result<(String, usize, Duration)> {
        let mut windower = Windower::new(layout);
        let (mut text, mut steps, mut time, mut heard) = (String::new(), 0, Duration::ZERO, 0);
        recognizer.reset();
        for piece in recording.samples.chunks(PIECE) {
            heard += piece.len();
            let started = Instant::now();
            text.push_str(&recognizer.push(piece)?);
            let took = started.elapsed();
            let n = std::iter::from_fn(|| windower.next(heard, false)).count();
            if n > 0 {
                (steps, time) = (steps + n, time + took);
            }
        }
        let started = Instant::now();
        text.push_str(&recognizer.finish()?);
        let n = std::iter::from_fn(|| windower.next(heard, true)).count();
        Ok((text, steps + n, time + started.elapsed()))
    }

    /// Every `<name>.wav` in `dir` with a `<name>.txt` beside it, by name.
    fn recordings(dir: &Path) -> Result<Vec<Recording>> {
        let mut recordings = Vec::new();
        for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
            let path = entry?.path();
            if path.extension().is_none_or(|e| e != "wav") {
                continue;
            }
            let Ok(said) = std::fs::read_to_string(path.with_extension("txt")) else {
                continue;
            };
            recordings.push(Recording {
                name: path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
                samples: engine::read_wav(&path)?,
                said,
            });
        }
        recordings.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(recordings)
    }

    /// The CPU this process has spent, user and system, from `ps`, which
    /// prints it as `[hours:]minutes:seconds`.
    fn cpu_seconds() -> Result<f64> {
        let out = std::process::Command::new("ps")
            .args(["-o", "time=", "-p", &std::process::id().to_string()])
            .output()
            .context("running ps")?;
        let text = String::from_utf8_lossy(&out.stdout);
        text.trim()
            .split(':')
            .try_fold(0.0, |total, part| {
                Ok::<_, std::num::ParseFloatError>(total * 60.0 + part.parse::<f64>()?)
            })
            .with_context(|| format!("reading ps's {text:?}"))
    }
}
