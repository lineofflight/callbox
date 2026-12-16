//! Whether the microphone's voice detection (macOS 14 and later) hears you
//! and not the speakers, as live mode needs to let you talk over say. It
//! opens the default input as live mode does, turns detection on, plays
//! `clip` with afplay if one is given, and prints each flip with its time
//! and the level then, and the loudest level heard, never audio:
//! `cargo run --release -p listen --example vad_probe -- [seconds] [clip]`.
//! Play say's voice and keep quiet to see whether it trips detection;
//! talk over it to see how fast it flips. `CALLBOX_PROBE_PLAYER` names
//! another player, as `/usr/bin/say -a <device id>` given words for
//! `clip`, to play a voice through an output detection doesn't cancel;
//! `CALLBOX_PROBE_VAD=off` leaves detection off, to compare levels.

use listen::audio::{capture, vad};
use std::process::Command;
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let seconds = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(15.0);
    let clip = std::env::args().nth(2);
    let mut recording = capture::start(common::level::Level::default())?;
    // Off, to compare what the microphone hears without it.
    let off = std::env::var("CALLBOX_PROBE_VAD").is_ok_and(|v| v == "off");
    let voice: vad::Voice = if off {
        Box::new(|| false)
    } else if let Some(voice) = vad::detect() {
        voice
    } else {
        recording.cancel();
        anyhow::bail!("the default input has no voice detection");
    };
    let player = std::env::var("CALLBOX_PROBE_PLAYER").unwrap_or("/usr/bin/afplay".into());
    let mut player = match &clip {
        Some(clip) => {
            let mut words = player.split_whitespace();
            let program = words.next().unwrap_or("/usr/bin/afplay");
            Some(Command::new(program).args(words).arg(clip).spawn()?)
        }
        None => None,
    };
    let start = Instant::now();
    let (mut was, mut flips, mut heard) = (false, 0, Duration::ZERO);
    let (mut last, mut loudest, mut loud, mut sound) = (start, f32::MIN, None, None);
    while start.elapsed() < Duration::from_secs_f64(seconds) {
        std::thread::sleep(Duration::from_millis(20));
        let samples = recording.take_new()?;
        loudest = loudest.max(db(&samples));
        if !samples.is_empty() && db(&samples) > -100.0 && sound.is_none() {
            sound = Some(start.elapsed());
            println!("{:6.2} s  first sound", start.elapsed().as_secs_f64());
        }
        if db(&samples) > -40.0 && loud.is_none() {
            loud = Some(start.elapsed());
            println!(
                "{:6.2} s  first over -40 dBFS",
                start.elapsed().as_secs_f64()
            );
        }
        let now = voice();
        if was {
            heard += last.elapsed();
        }
        last = Instant::now();
        if now != was {
            flips += 1;
            println!(
                "{:6.2} s  voice {}  level {}",
                start.elapsed().as_secs_f64(),
                if now { "on " } else { "off" },
                level(&samples)
            );
            was = now;
        }
    }
    if let Some(player) = player.as_mut() {
        let _ = player.kill();
        let _ = player.wait();
    }
    recording.cancel();
    println!(
        "{flips} flips, a voice heard {:.1} s of {seconds} s, the loudest 20 ms at {loudest:.0} dBFS",
        heard.as_secs_f64()
    );
    Ok(())
}

/// The level of `samples`, in dBFS.
fn db(samples: &[f32]) -> f32 {
    let energy = samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32;
    10.0 * energy.max(1e-12).log10()
}

fn level(samples: &[f32]) -> String {
    format!("{:.0} dBFS", db(samples))
}
