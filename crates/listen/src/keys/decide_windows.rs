#![cfg_attr(not(windows), allow(dead_code))]
//! What the Windows hook does with each key, apart from Windows itself so
//! that it is tested anywhere.

use super::KeyEvent;
use crate::config::Key;
use std::collections::HashSet;

pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_RWIN: u32 = 0x5C;
pub const VK_RSHIFT: u32 = 0xA1;
pub const VK_RCONTROL: u32 = 0xA3;
pub const VK_RMENU: u32 = 0xA5;
const VK_F13: u32 = 0x7C;

/// The virtual key for `key`. The Fn key is invisible to Windows, so it
/// becomes Right Ctrl.
pub fn virtual_key(key: Key) -> u32 {
    match key {
        Key::RightCommand => VK_RWIN,
        Key::RightOption => VK_RMENU,
        Key::RightControl | Key::Fn => VK_RCONTROL,
        Key::RightShift => VK_RSHIFT,
        Key::F13 => VK_F13,
        Key::F14 => VK_F13 + 1,
        Key::F15 => VK_F13 + 2,
        Key::F16 => VK_F13 + 3,
        Key::F17 => VK_F13 + 4,
        Key::F18 => VK_F13 + 5,
        Key::F19 => VK_F13 + 6,
    }
}

/// Whether Windows acts on this key coming up alone: Win opens Start, Alt
/// goes to the window's menu.
fn opens_menu(vk: u32) -> bool {
    matches!(vk, VK_RWIN | VK_RMENU)
}

fn is_modifier(vk: u32) -> bool {
    matches!(vk, VK_RWIN | VK_RMENU | VK_RSHIFT | VK_RCONTROL)
}

#[derive(Debug, Default)]
pub struct State {
    down: bool,
    esc_swallowed: bool,
    /// Other keys held, so that Windows's autorepeat of them is not a press.
    held: HashSet<u32>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    pub send: Option<KeyEvent>,
    pub swallow: bool,
    /// Press and release a dummy key first, so that Windows does not take
    /// the Win or Alt coming up for a tap that opens Start or a menu.
    pub mask: bool,
}

/// What Windows says is physically held, read just before the event takes
/// effect, so it is the state the event changes. It sets right a state
/// that missed a release, as after Win+L or a UAC prompt.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    pub key: bool,
    pub esc: bool,
}

/// What to do with one key event.
pub fn decide(
    watched: u32,
    state: &mut State,
    recording: bool,
    vk: u32,
    up: bool,
    held: Held,
) -> Verdict {
    let own = vk == watched;
    if own {
        return decide_own(watched, state, up, held);
    }
    // The key came up unseen: tell the session now.
    let stale = state.down && !held.key;
    if stale {
        state.down = false;
    }
    if vk != VK_ESCAPE && state.esc_swallowed && !held.esc {
        state.esc_swallowed = false;
    }
    let mut verdict = decide_other(state, recording, vk, up);
    if stale && verdict.send.is_none() {
        verdict.send = Some(KeyEvent::Up);
    }
    verdict
}

fn decide_own(vk: u32, state: &mut State, up: bool, held: Held) -> Verdict {
    let swallow_own = !is_modifier(vk);
    if up {
        let was_down = std::mem::take(&mut state.down);
        Verdict {
            send: was_down.then_some(KeyEvent::Up),
            swallow: swallow_own,
            mask: was_down && opens_menu(vk),
        }
    } else if state.down && held.key {
        // Autorepeat.
        Verdict {
            swallow: swallow_own,
            ..Verdict::default()
        }
    } else {
        // A press, also after a release that went unseen.
        state.down = true;
        Verdict {
            send: Some(KeyEvent::Down),
            swallow: swallow_own,
            ..Verdict::default()
        }
    }
}

fn decide_other(state: &mut State, recording: bool, vk: u32, up: bool) -> Verdict {
    if up {
        state.held.remove(&vk);
        let swallow = vk == VK_ESCAPE && std::mem::take(&mut state.esc_swallowed);
        return Verdict {
            swallow,
            ..Verdict::default()
        };
    }
    let repeat = !state.held.insert(vk);
    if vk == VK_ESCAPE && !repeat && !recording {
        // A fresh press that passes: its release does too.
        state.esc_swallowed = false;
    }
    if recording && vk == VK_ESCAPE {
        state.esc_swallowed = true;
        return Verdict {
            send: (!repeat).then_some(KeyEvent::Escape),
            swallow: true,
            ..Verdict::default()
        };
    }
    Verdict {
        send: (!repeat && (state.down || recording)).then_some(KeyEvent::Other),
        ..Verdict::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 0x41;

    fn run(watched: u32, recording: bool, events: &[(u32, bool)]) -> Vec<Verdict> {
        let mut state = State::default();
        let (mut key, mut esc) = (false, false);
        events
            .iter()
            .map(|&(vk, up)| {
                let held = Held { key, esc };
                if vk == watched {
                    key = !up;
                } else if vk == VK_ESCAPE {
                    esc = !up;
                }
                decide(watched, &mut state, recording, vk, up, held)
            })
            .collect()
    }

    #[test]
    fn mapping() {
        assert_eq!(virtual_key(Key::RightCommand), VK_RWIN);
        assert_eq!(virtual_key(Key::Fn), VK_RCONTROL);
        assert_eq!(virtual_key(Key::F19), 0x82);
    }

    #[test]
    fn a_tap_of_right_win_is_masked_and_not_swallowed() {
        let v = run(
            VK_RWIN,
            false,
            &[(VK_RWIN, false), (VK_RWIN, false), (VK_RWIN, true)],
        );
        assert_eq!(v[0].send, Some(KeyEvent::Down));
        assert!(!v[0].swallow);
        assert_eq!(v[1], Verdict::default());
        assert_eq!(v[2].send, Some(KeyEvent::Up));
        assert!(v[2].mask && !v[2].swallow);
    }

    #[test]
    fn right_control_is_not_masked() {
        let v = run(
            VK_RCONTROL,
            false,
            &[(VK_RCONTROL, false), (VK_RCONTROL, true)],
        );
        assert!(!v[1].mask);
    }

    #[test]
    fn another_key_while_down_is_other_once() {
        let v = run(
            VK_RWIN,
            false,
            &[(VK_RWIN, false), (A, false), (A, false), (A, true)],
        );
        assert_eq!(v[1].send, Some(KeyEvent::Other));
        assert_eq!(v[2].send, None);
        assert!(!v[1].swallow);
    }

    #[test]
    fn keys_pass_when_idle() {
        let v = run(VK_RWIN, false, &[(A, false), (A, true), (VK_ESCAPE, false)]);
        assert!(v.iter().all(|v| *v == Verdict::default()));
    }

    #[test]
    fn recording_escape_is_swallowed_with_its_release() {
        let v = run(
            VK_RWIN,
            true,
            &[
                (VK_ESCAPE, false),
                (VK_ESCAPE, false),
                (VK_ESCAPE, true),
                (VK_ESCAPE, true),
            ],
        );
        assert_eq!(v[0].send, Some(KeyEvent::Escape));
        assert!(v[0].swallow && v[1].swallow && v[2].swallow);
        assert_eq!(v[1].send, None);
        assert!(!v[3].swallow);
    }

    #[test]
    fn recording_other_key_is_other() {
        let v = run(VK_RWIN, true, &[(A, false)]);
        assert_eq!(v[0].send, Some(KeyEvent::Other));
    }

    #[test]
    fn function_key_is_swallowed() {
        let f = virtual_key(Key::F13);
        let v = run(f, false, &[(f, false), (f, true)]);
        assert!(v[0].swallow && v[1].swallow);
        assert_eq!(v[1].send, Some(KeyEvent::Up));
    }

    #[test]
    fn a_release_missed_while_locked_is_made_up_by_the_next_key() {
        let mut state = State::default();
        let held = Held::default();
        decide(VK_RWIN, &mut state, false, VK_RWIN, false, held);
        let v = decide(VK_RWIN, &mut state, false, A, false, held);
        assert_eq!(v.send, Some(KeyEvent::Up));
        // And the key works again.
        let v = decide(VK_RWIN, &mut state, false, VK_RWIN, false, held);
        assert_eq!(v.send, Some(KeyEvent::Down));
    }

    #[test]
    fn a_press_after_a_missed_release_is_a_press() {
        let mut state = State::default();
        let held = Held::default();
        decide(VK_RWIN, &mut state, false, VK_RWIN, false, held);
        let v = decide(VK_RWIN, &mut state, false, VK_RWIN, false, held);
        assert_eq!(v.send, Some(KeyEvent::Down));
    }

    #[test]
    fn a_key_still_held_is_not_made_up() {
        let mut state = State::default();
        let held = Held {
            key: true,
            esc: false,
        };
        decide(VK_RWIN, &mut state, false, VK_RWIN, false, held);
        let v = decide(VK_RWIN, &mut state, false, A, false, held);
        assert_eq!(v.send, Some(KeyEvent::Other));
    }

    #[test]
    fn a_stale_escape_does_not_swallow_a_later_release() {
        let mut state = State::default();
        let held = Held::default();
        decide(VK_RWIN, &mut state, true, VK_ESCAPE, false, held);
        assert!(state.esc_swallowed);
        // Esc came up unseen; the next key clears it.
        decide(VK_RWIN, &mut state, false, A, false, held);
        let v = decide(VK_RWIN, &mut state, false, VK_ESCAPE, true, held);
        assert!(!v.swallow);
    }
}
