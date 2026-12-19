//! The key, as VoiceInk's hybrid mode has it: a tap starts dictation and
//! the next press stops it; a press held for half a second or more
//! dictates until it is let go.
//!
//! Recording starts on the press, so no word is lost while the hold is
//! being timed. A modifier pressed with another key was a shortcut, not a
//! dictation, and is dropped.
//!
//! A double tap, the second press within `DOUBLE` of the first's release,
//! turns live mode on: the microphone stays open and each turn said is
//! sent (`live`). There a tap sends the turn being said, a press held for
//! `HOLD` pauses it until the key is let go, and a double tap or Esc
//! leaves; a third tap on the heels of that double tap is dropped, not a
//! dictation started.

use std::time::{Duration, Instant};

/// A press shorter than this is a tap.
pub const HOLD: Duration = Duration::from_millis(500);
/// A press this soon after a tap's release makes a double tap.
pub const DOUBLE: Duration = Duration::from_millis(400);

/// A press at `now` makes a double tap with the release at `up`: after
/// it, and within `DOUBLE`.
fn soon(up: Instant, now: Instant) -> bool {
    now.checked_duration_since(up)
        .is_some_and(|since| since < DOUBLE)
}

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
    /// Live mode on, or off.
    Live(bool),
    /// In live mode: end the turn being said, and send it.
    Send,
    /// In live mode: the press is a hold, and nothing said from its start
    /// to its end is heard; a turn being said before it is sent.
    Pause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    /// The key is down and recording; a tap or a hold, not yet known.
    Pressed(Instant),
    /// Tapped: recording with the key up, since the release.
    Latched(Instant),
    /// Done, waiting for the key to come up.
    Closing,
    /// Live mode left by a double tap whose second press is still down.
    Leaving,
    /// Live mode left by a double tap that came up then: a press within
    /// `DOUBLE` is a third tap, and dropped.
    Left(Instant),
    /// Live mode, just turned on by the press still down.
    Entering,
    /// Live mode: when the key went down, while it is, and when the last
    /// tap came up.
    Live {
        pressed: Option<Instant>,
        tapped: Option<Instant>,
    },
    /// Live mode, paused by the key held down.
    Paused,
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
        if let P::Left(up) = self.phase {
            if matches!(input, I::Down(now) if soon(up, now)) {
                self.phase = P::Closing;
                return A::None;
            }
            self.phase = P::Idle;
        }
        let (phase, action) = match (self.phase, input) {
            (P::Idle, I::Down(at)) => (P::Pressed(at), A::Start),
            (P::Idle, _) => (P::Idle, A::None),

            (P::Pressed(at), I::Up(now)) if now.duration_since(at) < HOLD => {
                (P::Latched(now), A::Latch)
            }
            (P::Pressed(_), I::Up(_)) => (P::Idle, A::Stop),
            (P::Pressed(_), I::Other | I::Escape) => (P::Closing, A::Cancel),
            (P::Pressed(_), I::Timeout) => (P::Closing, A::Stop),
            (P::Pressed(at), I::Down(_)) => (P::Pressed(at), A::None),

            (P::Latched(up), I::Down(now)) if soon(up, now) => (P::Entering, A::Live(true)),
            (P::Latched(_), I::Down(_)) => (P::Closing, A::Stop),
            (P::Latched(_), I::Timeout) => (P::Idle, A::Stop),
            (P::Latched(_), I::Other | I::Escape) => (P::Idle, A::Cancel),
            (P::Latched(up), I::Up(_)) => (P::Latched(up), A::None),

            (P::Closing, I::Up(_)) => (P::Idle, A::None),
            // Esc before the key that stopped it comes up drops what waits
            // for it.
            (P::Closing, I::Escape) => (P::Closing, A::Cancel),
            (P::Closing, _) => (P::Closing, A::None),

            (P::Leaving, I::Up(now)) => (P::Left(now), A::None),
            (P::Leaving, _) => (P::Leaving, A::None),
            // Handled before the match.
            (P::Left(_), _) => (P::Idle, A::None),

            (P::Entering, I::Up(_)) => (
                P::Live {
                    pressed: None,
                    tapped: None,
                },
                A::None,
            ),
            (P::Entering, I::Escape) => (P::Closing, A::Live(false)),
            (P::Entering, _) => (P::Entering, A::None),

            (
                P::Live {
                    pressed: None,
                    tapped,
                },
                I::Down(now),
            ) => match tapped {
                Some(up) if soon(up, now) => (P::Leaving, A::Live(false)),
                _ => (
                    P::Live {
                        pressed: Some(now),
                        tapped,
                    },
                    A::None,
                ),
            },
            (
                P::Live {
                    pressed: Some(at), ..
                },
                I::Up(now),
            ) => {
                // A hold let go before `held` was asked is one all the same.
                let tap = now.duration_since(at) < HOLD;
                (
                    P::Live {
                        pressed: None,
                        tapped: tap.then_some(now),
                    },
                    if tap { A::Send } else { A::Pause },
                )
            }
            (P::Paused, I::Up(_)) => (
                P::Live {
                    pressed: None,
                    tapped: None,
                },
                A::None,
            ),
            (P::Paused, I::Escape) => (P::Closing, A::Live(false)),
            (P::Paused, _) => (P::Paused, A::None),
            (P::Live { pressed, .. }, I::Escape) => {
                let phase = if pressed.is_some() {
                    P::Closing
                } else {
                    P::Idle
                };
                (phase, A::Live(false))
            }
            (live @ P::Live { .. }, _) => (live, A::None),
        };
        self.phase = phase;
        action
    }

    /// Asked as time passes: a press in live mode that has lasted `HOLD`
    /// by `now` pauses it, once.
    pub fn held(&mut self, now: Instant) -> Action {
        match self.pressing() {
            Some(at) if now.duration_since(at) >= HOLD => {
                self.phase = Phase::Paused;
                Action::Pause
            }
            _ => Action::None,
        }
    }

    /// When the key went down in live mode, while the press may yet be a
    /// tap or a hold.
    pub fn pressing(&self) -> Option<Instant> {
        match self.phase {
            Phase::Live { pressed, .. } => pressed,
            _ => None,
        }
    }

    /// Live mode is paused: the key is held down.
    pub fn paused(&self) -> bool {
        self.phase == Phase::Paused
    }

    pub fn recording(&self) -> bool {
        matches!(self.phase, Phase::Pressed(_) | Phase::Latched(_))
    }

    /// The key is down: a held dictation doesn't stop for quiet, and where
    /// a held modifier would reach typed keys, nothing is typed.
    pub fn key_down(&self) -> bool {
        matches!(
            self.phase,
            Phase::Pressed(_)
                | Phase::Closing
                | Phase::Leaving
                | Phase::Entering
                | Phase::Paused
                | Phase::Live {
                    pressed: Some(_),
                    ..
                }
        )
    }

    /// Live mode is on.
    pub fn live(&self) -> bool {
        matches!(
            self.phase,
            Phase::Entering | Phase::Live { .. } | Phase::Paused
        )
    }

    /// Live mode on or off from elsewhere, as the menu bar turns it: a
    /// dictation the key runs is the caller's to end first.
    pub fn set_live(&mut self, on: bool) {
        let down = self.key_down();
        self.phase = match (on, down) {
            (true, true) => Phase::Entering,
            (true, false) => Phase::Live {
                pressed: None,
                tapped: None,
            },
            (false, true) => Phase::Closing,
            (false, false) => Phase::Idle,
        };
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

    /// Two taps, the second pressed within `DOUBLE` of the first's
    /// release, turn live mode on; the press's release is not a tap.
    #[test]
    fn a_double_tap_enters_live_mode() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        assert_eq!(t.on(Input::Down(t0)), Action::Start);
        assert_eq!(t.on(Input::Up(at(100, t0))), Action::Latch);
        assert_eq!(t.on(Input::Down(at(300, t0))), Action::Live(true));
        assert!(t.live() && t.key_down() && !t.recording());
        assert_eq!(t.on(Input::Up(at(380, t0))), Action::None);
        assert!(t.live() && !t.key_down());
    }

    /// A second press later than `DOUBLE` stops the tapped dictation, as
    /// before there was live mode.
    #[test]
    fn a_slower_second_tap_stops() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        t.on(Input::Down(t0));
        t.on(Input::Up(at(100, t0)));
        let late = 100 + DOUBLE.as_millis() as u64;
        assert_eq!(t.on(Input::Down(at(late, t0))), Action::Stop);
        assert!(!t.live());
    }

    /// In live mode a tap sends the turn being said, and a double tap
    /// leaves; typing goes on as it would.
    #[test]
    fn in_live_mode_a_tap_sends_and_a_double_tap_leaves() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        t.set_live(true);
        assert!(t.live());
        assert_eq!(t.on(Input::Other), Action::None);
        assert_eq!(t.on(Input::Timeout), Action::None);
        assert_eq!(t.on(Input::Down(t0)), Action::None);
        assert_eq!(t.on(Input::Up(at(100, t0))), Action::Send);
        assert_eq!(t.on(Input::Down(at(300, t0))), Action::Live(false));
        assert!(!t.live() && t.key_down());
        assert_eq!(t.on(Input::Up(at(380, t0))), Action::None);
        assert!(!t.key_down());
        assert_eq!(t.on(Input::Down(at(5000, t0))), Action::Start);
    }

    /// In live mode a press held for `HOLD` pauses until it is let go,
    /// which is no tap: a press right after makes no double tap with it.
    #[test]
    fn in_live_mode_a_hold_pauses_until_the_release() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        t.set_live(true);
        assert_eq!(t.held(t0), Action::None);
        t.on(Input::Down(t0));
        assert_eq!(t.pressing(), Some(t0));
        assert_eq!(t.held(at(499, t0)), Action::None);
        assert!(!t.paused());
        assert_eq!(t.held(at(500, t0)), Action::Pause);
        assert!(t.paused() && t.live() && t.key_down());
        assert_eq!(t.pressing(), None);
        assert_eq!(t.held(at(600, t0)), Action::None, "paused already");
        assert_eq!(t.on(Input::Down(at(700, t0))), Action::None);
        assert_eq!(t.on(Input::Other), Action::None);
        assert_eq!(t.on(Input::Up(at(3000, t0))), Action::None);
        assert!(!t.paused() && t.live() && !t.key_down());
        assert_eq!(t.on(Input::Down(at(3100, t0))), Action::None);
        assert_eq!(t.on(Input::Up(at(3180, t0))), Action::Send);
    }

    /// A hold let go before anyone asked whether it was one is no tap.
    #[test]
    fn a_hold_seen_only_at_its_release_still_pauses() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        t.set_live(true);
        t.on(Input::Down(t0));
        assert_eq!(t.on(Input::Up(at(500, t0))), Action::Pause);
        assert!(!t.paused() && t.live() && !t.key_down());
        assert_eq!(t.on(Input::Down(at(600, t0))), Action::None);
    }

    /// Only a press in live mode pauses it: not a dictation's, nor the
    /// one that turned live mode on, however long it is held.
    #[test]
    fn no_other_hold_pauses() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        t.on(Input::Down(t0));
        assert_eq!(t.held(at(800, t0)), Action::None);
        let mut t = Trigger::new();
        t.on(Input::Down(t0));
        t.on(Input::Up(at(100, t0)));
        assert_eq!(t.on(Input::Down(at(300, t0))), Action::Live(true));
        assert_eq!(t.held(at(2000, t0)), Action::None);
        assert!(!t.paused());
    }

    #[test]
    fn live_mode_is_left_from_a_pause() {
        let t0 = Instant::now();
        let paused = || {
            let mut t = Trigger::new();
            t.set_live(true);
            t.on(Input::Down(t0));
            t.held(at(500, t0));
            t
        };
        let mut t = paused();
        assert_eq!(t.on(Input::Escape), Action::Live(false));
        assert!(!t.live() && t.key_down());
        assert_eq!(t.on(Input::Up(at(900, t0))), Action::None);
        assert!(!t.key_down());
        let mut t = paused();
        t.set_live(false);
        assert!(!t.live() && t.key_down());
    }

    /// A third tap on the heels of the double tap that left live mode,
    /// within `DOUBLE` of its release, starts no dictation; a press after
    /// that does.
    #[test]
    fn a_third_tap_after_leaving_live_mode_starts_nothing() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        t.set_live(true);
        t.on(Input::Down(t0));
        t.on(Input::Up(at(80, t0)));
        assert_eq!(t.on(Input::Down(at(250, t0))), Action::Live(false));
        assert_eq!(t.on(Input::Up(at(330, t0))), Action::None);
        assert_eq!(t.on(Input::Down(at(480, t0))), Action::None);
        assert!(!t.recording() && t.key_down());
        assert_eq!(t.on(Input::Up(at(560, t0))), Action::None);
        assert!(!t.key_down() && !t.live());
        assert_eq!(t.on(Input::Down(at(1200, t0))), Action::Start);
        // Left at once by a press later than `DOUBLE` after.
        let mut t = Trigger::new();
        t.set_live(true);
        t.on(Input::Down(t0));
        t.on(Input::Up(at(80, t0)));
        t.on(Input::Down(at(250, t0)));
        t.on(Input::Up(at(330, t0)));
        let late = 330 + DOUBLE.as_millis() as u64;
        assert_eq!(t.on(Input::Down(at(late, t0))), Action::Start);
    }

    #[test]
    fn escape_leaves_live_mode() {
        let mut t = Trigger::new();
        t.set_live(true);
        assert_eq!(t.on(Input::Escape), Action::Live(false));
        assert!(!t.live());
        assert_eq!(t.on(Input::Escape), Action::None);
    }

    /// Turned off from elsewhere with the key down, it waits for the key.
    #[test]
    fn live_mode_turned_off_with_the_key_down_waits_for_it() {
        let t0 = Instant::now();
        let mut t = Trigger::new();
        t.set_live(true);
        t.on(Input::Down(t0));
        t.set_live(false);
        assert!(!t.live() && t.key_down());
        assert_eq!(t.on(Input::Up(at(100, t0))), Action::None);
        assert_eq!(t.on(Input::Down(at(1000, t0))), Action::Start);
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
