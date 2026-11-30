//! callbox's colours: the Aurora gradient, drifting back and forth through a
//! screen's title while it is open, and still in the "callbox" that heads
//! `callbox --help`. `colours` is a pure function of time, so the drift
//! is exactly reproducible; `State` reads the environment once.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use std::time::Instant;

/// Teal, blue, violet, pink, interpolated linearly.
const AURORA: [(u8, u8, u8); 4] = [
    (0x5E, 0xEA, 0xD4),
    (0x60, 0xA5, 0xFA),
    (0xA7, 0x8B, 0xFA),
    (0xF4, 0x72, 0xB6),
];

/// How fast the colours drift, in gradient lengths per second.
const SPEED: f64 = 1.0;

/// One drift there and back, then this long still, over and over.
const DRIFT: f64 = 2.0 / SPEED;
const REST: f64 = 2.0;

/// The drift's time `elapsed` seconds after a screen opened: it runs for
/// one there-and-back, which ends where it began, then holds still for
/// `REST`, so the colours never jump.
fn phase(elapsed: f64) -> f64 {
    let e = elapsed.rem_euclid(DRIFT + REST);
    if e < DRIFT { e } else { 0.0 }
}

/// callbox's tagline, in `callbox --help` and the README.
const TAGLINE: &str = "Voice in, voice out, for your agents.";

/// The colours of `n` cells at time `t`, drifting back and forth (a
/// ping-pong, so it never jumps) through the Aurora gradient. At `t` 0
/// they are the still gradient across the cells.
pub fn colours(n: usize, t: f64) -> Vec<Color> {
    (0..n)
        .map(|i| {
            let u = i as f64 / n.saturating_sub(1).max(1) as f64 + t * SPEED;
            at(1.0 - (u.rem_euclid(2.0) - 1.0).abs())
        })
        .collect()
}

/// The Aurora gradient at `t`, clamped to 0..=1.
fn at(t: f64) -> Color {
    let t = t.clamp(0.0, 1.0);
    let span = t * (AURORA.len() - 1) as f64;
    let i = (span as usize).min(AURORA.len() - 2);
    let f = span - i as f64;
    let (a, b) = (AURORA[i], AURORA[i + 1]);
    let mix = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * f).round() as u8;
    Color::Rgb(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

/// Whether `defaults` says macOS Reduce Motion is on; any failure to ask
/// counts as off.
#[cfg(target_os = "macos")]
fn reduce_motion_setting() -> bool {
    std::process::Command::new("defaults")
        .args(["read", "com.apple.universalaccess", "reduceMotion"])
        .output()
        .is_ok_and(|o| {
            o.status.success() && std::str::from_utf8(&o.stdout).unwrap_or("").trim() == "1"
        })
}

#[cfg(not(target_os = "macos"))]
fn reduce_motion_setting() -> bool {
    false
}

/// Whether the drift should be off: macOS Reduce Motion is on, or
/// `NO_COLOR` is set, which stills what only colour would show; the pty
/// tests set it for stable screens.
fn reduce_motion() -> bool {
    no_color() || reduce_motion_setting()
}

/// Whether `NO_COLOR` is set.
pub fn no_color() -> bool {
    std::env::var_os("NO_COLOR").is_some()
}

/// When a screen opened, and whether it drifts and is coloured; read
/// once, since asking macOS isn't free and a redraw shouldn't ask again.
pub struct State {
    started: Instant,
    still: bool,
    coloured: bool,
}

impl State {
    /// Reads macOS Reduce Motion and `NO_COLOR`.
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            still: reduce_motion(),
            coloured: !no_color(),
        }
    }

    /// A still state for tests, without touching the environment.
    #[cfg(test)]
    pub fn stub(coloured: bool) -> Self {
        Self {
            started: Instant::now(),
            still: true,
            coloured,
        }
    }

    fn t(&self) -> f64 {
        if self.still {
            0.0
        } else {
            phase(self.started.elapsed().as_secs_f64())
        }
    }
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

/// A screen's title in bold, each letter drifting through the gradient;
/// bold alone when colour is off.
pub fn title(text: &str, state: &State) -> Vec<Span<'static>> {
    let letters: Vec<char> = text.chars().collect();
    let cols = colours(letters.len(), state.t());
    letters
        .into_iter()
        .zip(cols)
        .map(|(ch, colour)| {
            let style = Style::new().add_modifier(Modifier::BOLD);
            let style = if state.coloured {
                style.fg(colour)
            } else {
                style
            };
            Span::styled(ch.to_string(), style)
        })
        .collect()
}

/// `callbox --help`'s heading: "callbox" in bold, still in the gradient, and
/// the tagline under it; real ANSI truecolor when `coloured`, plain
/// otherwise.
pub fn banner(coloured: bool) -> String {
    if !coloured {
        return format!("callbox\n{TAGLINE}");
    }
    let mut s = String::from("\x1b[1m");
    for (ch, colour) in "callbox".chars().zip(colours(7, 0.0)) {
        let Color::Rgb(r, g, b) = colour else {
            unreachable!("colours() only ever returns Color::Rgb")
        };
        s.push_str(&format!("\x1b[38;2;{r};{g};{b}m{ch}"));
    }
    s.push_str(&format!("\x1b[0m\n{TAGLINE}"));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(c: Color) -> (i32, i32, i32) {
        match c {
            Color::Rgb(r, g, b) => (r as i32, g as i32, b as i32),
            other => panic!("not rgb: {other:?}"),
        }
    }

    /// The gradient's own stops, evenly spaced: teal, blue, violet, pink.
    #[test]
    fn the_gradient_passes_through_its_named_stops() {
        assert_eq!(at(0.0), Color::Rgb(0x5E, 0xEA, 0xD4));
        assert_eq!(at(1.0 / 3.0), Color::Rgb(0x60, 0xA5, 0xFA));
        assert_eq!(at(2.0 / 3.0), Color::Rgb(0xA7, 0x8B, 0xFA));
        assert_eq!(at(1.0), Color::Rgb(0xF4, 0x72, 0xB6));
    }

    /// The still colours run the whole gradient, teal to pink.
    #[test]
    fn the_still_colours_run_teal_to_pink() {
        let cols = colours(6, 0.0);
        assert_eq!(cols[0], Color::Rgb(0x5E, 0xEA, 0xD4), "teal first");
        assert_eq!(cols[5], Color::Rgb(0xF4, 0x72, 0xB6), "pink last");
        assert_eq!(colours(1, 0.0), [Color::Rgb(0x5E, 0xEA, 0xD4)], "one cell");
    }

    #[test]
    fn a_title_is_bold_and_coloured_only_when_asked() {
        let coloured = title("Config", &State::stub(true));
        assert_eq!(coloured.len(), 6);
        assert!(
            coloured
                .iter()
                .all(|s| s.style.add_modifier.contains(Modifier::BOLD))
        );
        assert!(
            coloured
                .iter()
                .all(|s| matches!(s.style.fg, Some(Color::Rgb(..))))
        );
        let plain = title("Config", &State::stub(false));
        assert!(plain.iter().all(|s| s.style.fg.is_none()));
        assert_eq!(
            plain.iter().map(|s| s.content.as_ref()).collect::<String>(),
            "Config"
        );
    }

    /// No jump between two frames a 30fps tick apart, anywhere across
    /// several back-and-forth cycles, so this also crosses the
    /// ping-pong's turn many times.
    #[test]
    fn the_drift_is_continuous_across_a_frame_and_at_the_turn() {
        let step = 1.0 / 30.0;
        let mut t: f64 = 0.0;
        while t < 10.0 {
            let (a, b) = (colours(9, t), colours(9, t + step));
            for i in 0..9 {
                let (ar, ag, ab) = rgb(a[i]);
                let (br, bg, bb) = rgb(b[i]);
                let dist = (ar - br).abs() + (ag - bg).abs() + (ab - bb).abs();
                assert!(dist <= 24, "cell {i} jumped at t={t}: {a:?} -> {b:?}");
            }
            t += step;
        }
    }

    /// The drift repeats: a full ping-pong cycle is `2 / SPEED` seconds.
    /// Compared with a tolerance of 1 per channel, since `period` itself
    /// carries a little floating-point slop that `colours` then rounds.
    #[test]
    fn the_drift_is_periodic() {
        let period = 2.0 / SPEED;
        for t in [0.0, 0.3, 1.0, 2.5, 3.1] {
            let (a, b) = (colours(9, t), colours(9, t + period));
            for i in 0..9 {
                let (ar, ag, ab) = rgb(a[i]);
                let (br, bg, bb) = rgb(b[i]);
                assert!(
                    (ar - br).abs() <= 1 && (ag - bg).abs() <= 1 && (ab - bb).abs() <= 1,
                    "t={t} cell {i}: {a:?} vs {b:?}"
                );
            }
        }
    }

    #[test]
    fn the_drift_rests_between_sweeps_without_a_jump() {
        assert_eq!(phase(0.5), 0.5, "drifting");
        assert_eq!(phase(DRIFT + 0.5), 0.0, "resting");
        assert_eq!(phase(DRIFT + REST + 0.5), 0.5, "drifting again");
        // Where a sweep ends and the rest begins, the colours agree, to
        // within rounding.
        let (end, rest) = (colours(9, DRIFT - 1e-9), colours(9, phase(DRIFT)));
        for (&a, &b) in end.iter().zip(&rest) {
            let ((ar, ag, ab), (br, bg, bb)) = (rgb(a), rgb(b));
            assert!(
                (ar - br).abs() <= 1 && (ag - bg).abs() <= 1 && (ab - bb).abs() <= 1,
                "{a:?} vs {b:?}"
            );
        }
    }

    #[test]
    fn the_plain_banner_is_callbox_and_the_tagline() {
        assert_eq!(
            banner(false),
            "callbox\nVoice in, voice out, for your agents."
        );
    }

    #[test]
    fn the_coloured_banner_carries_real_ansi_and_resets() {
        let banner = banner(true);
        assert!(
            banner.starts_with("\x1b[1m\x1b[38;2;94;234;212mc"),
            "{banner:?}"
        );
        assert!(
            banner.ends_with("x\x1b[0m\nVoice in, voice out, for your agents."),
            "{banner:?}"
        );
    }
}
