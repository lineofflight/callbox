//! The key, as VoiceInk's hybrid mode has it: a tap starts dictation and
//! the next press stops it; a press held for half a second or more
//! dictates until it is let go.
//!
//! Recording starts on the press, so no word is lost while the hold is
//! being timed. A modifier pressed with another key was a shortcut, not a
//! dictation, and is dropped.

use std::time::{Duration, Instant};

/// A press shorter than this is a tap.
pub const HOLD: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Down(Instant),
    Up(Instant),
    /// Another key went down while dictation was armed or running.
    Other,
    Escape,
    /// Too long without speech, or too long altogether.
    Timeout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    /// Start recording.
    Start,
    /// The press was a tap: recording goes on with the key up, until the
    /// next press.
    Latch,
    /// Stop recording and type what was said.
    Stop,
    /// Drop it: nothing is typed.
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    /// The key is down and recording; a tap or a hold, not yet known.
    Pressed(Instant),
    /// Tapped: recording with the key up.
    Latched,
    /// Done, waiting for the key to come up.
    Closing,
}

#[derive(Debug)]
pub struct Trigger {
    phase: Phase,
}

impl Default for Trigger {
    fn default() -> Self {
        Trigger { phase: Phase::Idle }
    }
}

impl Trigger {
    pub fn new() -> Trigger {
        Trigger::default()
    }

    pub fn on(&mut self, input: Input) -> Action {
        use Action as A;
        use Input as I;
        use Phase as P;
        let (phase, action) = match (self.phase, input) {
            (P::Idle, I::Down(at)) => (P::Pressed(at), A::Start),
            (P::Idle, _) => (P::Idle, A::None),

            (P::Pressed(at), I::Up(now)) if now.duration_since(at) < HOLD => (P::Latched, A::Latch),
            (P::Pressed(_), I::Up(_)) => (P::Idle, A::Stop),
            (P::Pressed(_), I::Other | I::Escape) => (P::Closing, A::Cancel),
            (P::Pressed(_), I::Timeout) => (P::Closing, A::Stop),
            (P::Pressed(at), I::Down(_)) => (P::Pressed(at), A::None),

            (P::Latched, I::Down(_)) => (P::Closing, A::Stop),
            (P::Latched, I::Timeout) => (P::Idle, A::Stop),
            (P::Latched, I::Other | I::Escape) => (P::Idle, A::Cancel),
            (P::Latched, I::Up(_)) => (P::Latched, A::None),

            (P::Closing, I::Up(_)) => (P::Idle, A::None),
            // Esc before the key that stopped it comes up drops what waits
            // for it.
            (P::Closing, I::Escape) => (P::Closing, A::Cancel),
            (P::Closing, _) => (P::Closing, A::None),
        };
        self.phase = phase;
        action
    }

    pub fn recording(&self) -> bool {
        matches!(self.phase, Phase::Pressed(_) | Phase::Latched)
    }

    /// The key is down: a held dictation doesn't stop for quiet, and where
    /// a held modifier would reach typed keys, nothing is typed.
    pub fn key_down(&self) -> bool {
        matches!(self.phase, Phase::Pressed(_) | Phase::Closing)
    }

    /// When the key went down, while the press is still being timed.
    pub fn pressed(&self) -> Option<Instant> {
        match self.phase {
            Phase::Pressed(at) => Some(at),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64, t0: Instant) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn a_tap_latches_and_the_next_press_stops() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        assert_eq!(t.on(Input::Down(t0)), Action::Start);
        assert!(t.key_down());
        assert_eq!(t.pressed(), Some(t0));
        assert_eq!(t.on(Input::Up(at(120, t0))), Action::Latch);
        assert!(t.recording() && !t.key_down());
        assert_eq!(t.pressed(), None);
        assert_eq!(t.on(Input::Down(at(4000, t0))), Action::Stop);
        assert!(!t.recording() && t.key_down());
        assert_eq!(t.on(Input::Up(at(4100, t0))), Action::None);
        assert!(!t.key_down());
        assert_eq!(t.on(Input::Down(at(5000, t0))), Action::Start);
    }

    #[test]
    fn a_hold_stops_on_release() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        t.on(Input::Down(t0));
        assert_eq!(t.on(Input::Up(at(500, t0))), Action::Stop);
        assert!(!t.recording() && !t.key_down());
    }

    #[test]
    fn a_shortcut_is_not_a_dictation() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        t.on(Input::Down(t0));
        assert_eq!(t.on(Input::Other), Action::Cancel);
        assert_eq!(t.on(Input::Up(at(200, t0))), Action::None);
        assert!(!t.recording());
    }

    #[test]
    fn escape_cancels_either_way() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        t.on(Input::Down(t0));
        assert_eq!(t.on(Input::Escape), Action::Cancel);
        t.on(Input::Up(at(800, t0)));
        t.on(Input::Down(at(900, t0)));
        t.on(Input::Up(at(950, t0)));
        assert_eq!(t.on(Input::Escape), Action::Cancel);
        assert!(!t.recording());
    }

    #[test]
    fn escape_before_the_stopping_press_comes_up_cancels() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        t.on(Input::Down(t0));
        t.on(Input::Up(at(100, t0)));
        assert_eq!(t.on(Input::Down(at(3000, t0))), Action::Stop);
        assert_eq!(t.on(Input::Escape), Action::Cancel);
        assert_eq!(t.on(Input::Up(at(3100, t0))), Action::None);
        assert!(!t.recording() && !t.key_down());
    }

    #[test]
    fn a_timeout_stops() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        t.on(Input::Down(t0));
        t.on(Input::Up(at(100, t0)));
        assert_eq!(t.on(Input::Timeout), Action::Stop);
        assert_eq!(t.on(Input::Timeout), Action::None);
    }

    #[test]
    fn a_release_with_nothing_held_changes_nothing() {
        // On Linux the key's release is bound on its letter alone, so it
        // fires for every one let go of, callbox's own typed ones included.
        let t0 = Instant::now();
        let mut t = Trigger::new();
        assert_eq!(t.on(Input::Up(t0)), Action::None);
        t.on(Input::Down(at(100, t0)));
        assert_eq!(t.on(Input::Up(at(200, t0))), Action::Latch);
        assert_eq!(t.on(Input::Up(at(2000, t0))), Action::None);
        assert!(t.recording() && !t.key_down());
    }

    #[test]
    fn idle_ignores_everything_but_a_press() {
        let mut t = Trigger::new();
        for input in [
            Input::Up(Instant::now()),
            Input::Other,
            Input::Escape,
            Input::Timeout,
        ] {
            assert_eq!(t.on(input), Action::None);
        }
    }
}
