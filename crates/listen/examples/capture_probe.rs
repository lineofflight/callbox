//! Times the microphone's start, as a dictation opens it, and prints levels
//! only, never audio: `cargo run -p listen --example capture_probe -- [trials] [gap s] [length s]`.
//! Each trial opens the default input as listen does, polls it every 10 ms
//! for `length` s, stops, and waits `gap` s before the next: past the
//! audio server's suspend timeout, 5 s on PipeWire, the next opens it cold.

use listen::audio::capture;
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let arg = |i: usize, default: f64| {
        std::env::args()
            .nth(i)
            .and_then(|a| a.parse().ok())
            .unwrap_or(default)
    };
    let trials = arg(1, 3.0) as usize;
    let gap = Duration::from_secs_f64(arg(2, 7.0));
    let length = Duration::from_secs_f64(arg(3, 3.0));
    for trial in 1..=trials {
        let t0 = Instant::now();
        let mut recording = capture::start(common::level::Level::default())?;
        let opened = t0.elapsed();
        let mut first_data = None;
        let mut first_nonzero = None;
        let mut audio: Vec<f32> = Vec::new();
        while t0.elapsed() < length {
            std::thread::sleep(Duration::from_millis(10));
            let samples = recording.take_new()?;
            if samples.is_empty() {
                continue;
            }
            let now = t0.elapsed();
            first_data.get_or_insert(now);
            if first_nonzero.is_none()
                && let Some(i) = samples.iter().position(|s| *s != 0.0)
            {
                first_nonzero = Some((now, (audio.len() + i) as f64 / 16_000.0));
            }
            audio.extend_from_slice(&samples);
        }
        let taken = t0.elapsed();
        audio.extend_from_slice(&recording.stop()?);
        let db = |c: &[f32]| {
            let e = c.iter().map(|s| s * s).sum::<f32>() / c.len().max(1) as f32;
            (e > 0.0).then(|| 10.0 * e.log10())
        };
        let first_loud = audio
            .chunks(320)
            .position(|c| db(c).is_some_and(|d| d > -40.0))
            .map(|i| i as f64 * 0.02);
        let profile: Vec<String> = audio
            .chunks(1600)
            .take(25)
            .map(|c| db(c).map_or("z".into(), |d| format!("{d:.0}")))
            .collect();
        let ms =
            |d: Option<Duration>| d.map_or("never".into(), |d| format!("{} ms", d.as_millis()));
        println!(
            "trial {trial}: open {} ms; first data {}; first non-zero {} at {} of audio; first over -40 dBFS at {}; {:.2} s of audio in {:.2} s; dBFS per 100 ms: {}",
            opened.as_millis(),
            ms(first_data),
            ms(first_nonzero.map(|(t, _)| t)),
            first_nonzero.map_or("never".into(), |(_, s)| format!("{s:.2} s")),
            first_loud.map_or("never".into(), |s| format!("{s:.2} s")),
            audio.len() as f64 / 16_000.0,
            taken.as_secs_f64(),
            profile.join(" ")
        );
        if trial < trials {
            std::thread::sleep(gap);
        }
    }
    Ok(())
}
