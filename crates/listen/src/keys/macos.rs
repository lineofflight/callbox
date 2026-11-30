//! macOS: a Core Graphics event tap on its own thread. The tap needs
//! Accessibility, which the daemon sees to before listen turns on: a tap
//! sees keys only in a process started after the grant. Until the tap can
//! be made, the thread tries again every 2 s, never prompting.

use super::KeyEvent;
use crate::config::Key;
use anyhow::Result;
use core_foundation::base::TCFType;
use core_foundation::mach_port::CFMachPortRef;
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode};
use core_graphics::event::{
    CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType,
    CallbackResult, EventField,
};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

/// `kCGEventSourceStateHIDSystemState`: what the hardware says is held.
const HID_SYSTEM_STATE: i32 = 1;

const ESCAPE: u16 = 53;

/// Left and right Command, Shift, Option, Control and Fn, with the flag
/// bits that say each is held: the device-dependent ones, which tell the
/// two sides apart, and `CGEventFlagSecondaryFn`.
const MODIFIERS: [(u16, u64); 9] = [
    (55, 0x8),      // left Command
    (54, 0x10),     // right Command
    (56, 0x2),      // left Shift
    (60, 0x4),      // right Shift
    (58, 0x20),     // left Option
    (61, 0x40),     // right Option
    (59, 0x1),      // left Control
    (62, 0x2000),   // right Control
    (63, 0x800000), // Fn
];

/// The key, a modifier seen in flags-changed events, by its keycode,
/// down while `mask` is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Watched {
    code: u16,
    mask: u64,
}

impl Watched {
    fn of(key: Key) -> Watched {
        let code = match key {
            Key::RightCommand => 54,
            Key::RightOption => 61,
            Key::RightControl => 62,
            Key::RightShift => 60,
            Key::Fn => 63,
        };
        let mask = MODIFIERS.iter().find(|m| m.0 == code).unwrap().1;
        Watched { code, mask }
    }

    /// Whether the hardware says the key is held right now.
    fn physically_down(self) -> bool {
        // SAFETY: it only reads the system's input state.
        unsafe { CGEventSourceFlagsState(HID_SYSTEM_STATE) & self.mask != 0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A click, or the start of a drag: a shortcut if the key is held.
    Click,
    /// A scroll: a shortcut too if the key is held.
    Scroll,
    FlagsChanged,
    KeyDown,
    KeyUp,
}

/// Whether the user's event may have typed or moved the text cursor, so
/// a dictation no longer joins the last (`crate::fix`): any key going
/// down, and a click. A modifier, the dictation key among them, a scroll
/// or a key coming up moves nothing.
fn touches(kind: Kind) -> bool {
    match kind {
        Kind::Click | Kind::KeyDown => true,
        Kind::Scroll | Kind::FlagsChanged | Kind::KeyUp => false,
    }
}

/// What the tap remembers between events.
#[derive(Debug, Default)]
struct State {
    /// The key is down.
    down: bool,
    /// Esc went down and was swallowed, so its release is too.
    esc_swallowed: bool,
}

/// What to do with one event: what to tell the session, and whether to
/// swallow the event.
fn decide(
    watched: Watched,
    state: &mut State,
    recording: bool,
    kind: Kind,
    code: u16,
    flags: u64,
    repeat: bool,
) -> (Option<KeyEvent>, bool) {
    match kind {
        Kind::Click | Kind::Scroll => (state.down.then_some(KeyEvent::Other), false),
        Kind::FlagsChanged => {
            if code == watched.code {
                let held = flags & watched.mask != 0;
                return match (held, state.down) {
                    (true, false) => {
                        state.down = true;
                        (Some(KeyEvent::Down), false)
                    }
                    (false, true) => {
                        state.down = false;
                        (Some(KeyEvent::Up), false)
                    }
                    _ => (None, false),
                };
            }
            // Another modifier going down while the key is down: a shortcut.
            let went_down = MODIFIERS
                .iter()
                .any(|&(modifier, mask)| modifier == code && flags & mask != 0);
            ((state.down && went_down).then_some(KeyEvent::Other), false)
        }
        Kind::KeyDown => {
            if recording && code == ESCAPE {
                state.esc_swallowed = true;
                return ((!repeat).then_some(KeyEvent::Escape), true);
            }
            if repeat {
                return (None, false);
            }
            ((state.down || recording).then_some(KeyEvent::Other), false)
        }
        Kind::KeyUp => {
            if code == ESCAPE && std::mem::take(&mut state.esc_swallowed) {
                return (None, true);
            }
            (None, false)
        }
    }
}

/// Keeps the tap alive; dropping it stops its thread within a moment.
pub struct Tap {
    stop: Arc<AtomicBool>,
}

impl Drop for Tap {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Watch `key`, and count on `touched` every key and click of the user's
/// but the key (`touches`).
pub fn listen(
    key: Key,
    recording: Arc<AtomicBool>,
    touched: Arc<AtomicU64>,
    tx: Sender<(KeyEvent, Instant)>,
) -> Result<Tap> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::Builder::new()
        .name("listen-keys".into())
        .spawn(move || run(Watched::of(key), recording, touched, tx, flag))?;
    Ok(Tap { stop })
}

fn install(
    watched: Watched,
    recording: Arc<AtomicBool>,
    touched: Arc<AtomicU64>,
    tx: Sender<(KeyEvent, Instant)>,
) -> Option<CGEventTap<'static>> {
    // The callback re-enables the tap by its port, which exists only once
    // the tap does.
    let port = Arc::new(AtomicPtr::<c_void>::new(std::ptr::null_mut()));
    let callback_port = port.clone();
    let state = Mutex::new(State::default());
    let tap = CGEventTap::new(
        CGEventTapLocation::Session,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::Default,
        vec![
            CGEventType::KeyDown,
            CGEventType::KeyUp,
            CGEventType::FlagsChanged,
            CGEventType::LeftMouseDown,
            CGEventType::RightMouseDown,
            CGEventType::OtherMouseDown,
            CGEventType::ScrollWheel,
        ],
        move |_proxy, kind, event| {
            let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
            let kind = match kind {
                CGEventType::FlagsChanged => Kind::FlagsChanged,
                CGEventType::KeyDown => Kind::KeyDown,
                CGEventType::KeyUp => Kind::KeyUp,
                CGEventType::LeftMouseDown
                | CGEventType::RightMouseDown
                | CGEventType::OtherMouseDown => Kind::Click,
                CGEventType::ScrollWheel => Kind::Scroll,
                CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                    tracing::warn!("key tap disabled by macOS ({kind:?}); re-enabling");
                    let port = callback_port.load(Ordering::Acquire);
                    if !port.is_null() {
                        // SAFETY: the port belongs to the tap that owns this
                        // callback, which runs only while the tap lives.
                        unsafe { CGEventTapEnable(port as CFMachPortRef, true) };
                    }
                    // A release may have gone unseen; if the key is still
                    // held, it was not.
                    if state.down && !watched.physically_down() {
                        state.down = false;
                        let _ = tx.send((KeyEvent::Up, Instant::now()));
                    }
                    return CallbackResult::Keep;
                }
                _ => return CallbackResult::Keep,
            };
            // Our own typing comes through the tap too: it is not a key the
            // user pressed, and must not cancel the dictation it types.
            if event.get_integer_value_field(EventField::EVENT_SOURCE_USER_DATA)
                == crate::output::TYPED_MARK
            {
                return CallbackResult::Keep;
            }
            let Ok(code) =
                u16::try_from(event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE))
            else {
                return CallbackResult::Keep;
            };
            if touches(kind) {
                touched.fetch_add(1, Ordering::SeqCst);
            }
            let (send, swallow) = decide(
                watched,
                &mut state,
                recording.load(Ordering::Relaxed),
                kind,
                code,
                event.get_flags().bits(),
                event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0,
            );
            if let Some(send) = send {
                let _ = tx.send((send, Instant::now()));
            }
            if swallow {
                CallbackResult::Drop
            } else {
                CallbackResult::Keep
            }
        },
    )
    .ok()?;
    port.store(
        tap.mach_port().as_concrete_TypeRef() as *mut c_void,
        Ordering::Release,
    );
    let source = tap.mach_port().create_runloop_source(0).ok()?;
    // SAFETY: kCFRunLoopCommonModes is an immutable CoreFoundation constant.
    CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
    tap.enable();
    Some(tap)
}

/// The tap's thread: install the tap, trying again every 2 s until it can
/// be, then run the loop in short turns so a dropped `Tap` is noticed.
fn run(
    watched: Watched,
    recording: Arc<AtomicBool>,
    touched: Arc<AtomicU64>,
    tx: Sender<(KeyEvent, Instant)>,
    stop: Arc<AtomicBool>,
) {
    let mut tap = None;
    let mut warned = false;
    while !stop.load(Ordering::Acquire) {
        if tap.is_none() {
            tap = install(watched, recording.clone(), touched.clone(), tx.clone());
            if tap.is_some() {
                tracing::info!("watching the key");
            } else if !warned {
                warned = true;
                tracing::warn!("cannot create the key tap; trying again every 2 s");
            }
        }
        if tap.is_some() {
            // SAFETY: kCFRunLoopDefaultMode is an immutable constant.
            CFRunLoop::run_in_mode(
                unsafe { kCFRunLoopDefaultMode },
                Duration::from_millis(500),
                false,
            );
        } else {
            std::thread::sleep(Duration::from_secs(2));
        }
    }
    // Dropping the tap invalidates its port.
}

#[cfg(test)]
mod tests {
    use super::*;

    const RCMD: u64 = 0x10;
    const LCMD: u64 = 0x8;
    const LSHIFT: u64 = 0x2;

    struct Rig {
        watched: Watched,
        state: State,
        recording: bool,
    }

    impl Rig {
        fn new(key: Key) -> Rig {
            Rig {
                watched: Watched::of(key),
                state: State::default(),
                recording: false,
            }
        }

        fn go(&mut self, kind: Kind, code: u16, flags: u64) -> (Option<KeyEvent>, bool) {
            decide(
                self.watched,
                &mut self.state,
                self.recording,
                kind,
                code,
                flags,
                false,
            )
        }

        fn repeat(&mut self, kind: Kind, code: u16, flags: u64) -> (Option<KeyEvent>, bool) {
            decide(
                self.watched,
                &mut self.state,
                self.recording,
                kind,
                code,
                flags,
                true,
            )
        }
    }

    use Kind::*;

    #[test]
    fn a_click_or_scroll_with_the_key_held_is_a_shortcut() {
        let mut r = Rig::new(Key::RightCommand);
        for pointer in [Click, Scroll] {
            assert_eq!(r.go(pointer, 0, 0), (None, false));
            r.go(FlagsChanged, 54, RCMD);
            assert_eq!(r.go(pointer, 0, RCMD), (Some(KeyEvent::Other), false));
            r.go(FlagsChanged, 54, 0);
            assert_eq!(r.go(pointer, 0, 0), (None, false));
        }
    }

    /// What may move the text a dictation typed: a key and a click; not a
    /// modifier, the dictation key among them, a scroll or a release.
    #[test]
    fn keys_and_clicks_touch_the_text() {
        assert!(touches(KeyDown));
        assert!(touches(Click));
        assert!(!touches(Scroll));
        assert!(!touches(FlagsChanged));
        assert!(!touches(KeyUp));
    }

    #[test]
    fn right_command_down_and_up() {
        let mut r = Rig::new(Key::RightCommand);
        assert_eq!(r.go(FlagsChanged, 54, RCMD), (Some(KeyEvent::Down), false));
        assert_eq!(r.go(FlagsChanged, 54, 0), (Some(KeyEvent::Up), false));
    }

    #[test]
    fn a_second_flags_event_while_down_is_not_another_down() {
        let mut r = Rig::new(Key::RightCommand);
        r.go(FlagsChanged, 54, RCMD);
        assert_eq!(r.go(FlagsChanged, 54, RCMD), (None, false));
        assert_eq!(r.go(FlagsChanged, 54, 0), (Some(KeyEvent::Up), false));
        assert_eq!(r.go(FlagsChanged, 54, 0), (None, false));
    }

    #[test]
    fn left_command_is_not_right_command() {
        let mut r = Rig::new(Key::RightCommand);
        assert_eq!(r.go(FlagsChanged, 55, LCMD), (None, false));
        assert_eq!(r.go(FlagsChanged, 55, 0), (None, false));
    }

    #[test]
    fn right_command_up_while_left_still_held() {
        let mut r = Rig::new(Key::RightCommand);
        r.go(FlagsChanged, 54, RCMD | LCMD);
        assert_eq!(r.go(FlagsChanged, 54, LCMD), (Some(KeyEvent::Up), false));
    }

    #[test]
    fn each_modifier_is_its_own_key() {
        for (key, code, mask) in [
            (Key::RightOption, 61, 0x40),
            (Key::RightControl, 62, 0x2000),
            (Key::RightShift, 60, 0x4),
            (Key::Fn, 63, 0x800000),
        ] {
            let mut r = Rig::new(key);
            assert_eq!(
                r.go(FlagsChanged, code, mask),
                (Some(KeyEvent::Down), false)
            );
            assert_eq!(r.go(FlagsChanged, code, 0), (Some(KeyEvent::Up), false));
            // The right Command is not it.
            assert_eq!(r.go(FlagsChanged, 54, RCMD), (None, false));
        }
    }

    #[test]
    fn cmd_c_is_a_shortcut() {
        let mut r = Rig::new(Key::RightCommand);
        r.go(FlagsChanged, 54, RCMD);
        assert_eq!(r.go(KeyDown, 8, RCMD), (Some(KeyEvent::Other), false));
        assert_eq!(r.go(KeyUp, 8, RCMD), (None, false));
        assert_eq!(r.go(FlagsChanged, 54, 0), (Some(KeyEvent::Up), false));
    }

    #[test]
    fn another_modifier_going_down_is_other_going_up_is_not() {
        let mut r = Rig::new(Key::RightCommand);
        r.go(FlagsChanged, 54, RCMD);
        assert_eq!(
            r.go(FlagsChanged, 56, RCMD | LSHIFT),
            (Some(KeyEvent::Other), false)
        );
        assert_eq!(r.go(FlagsChanged, 56, RCMD), (None, false));
    }

    #[test]
    fn a_modifier_while_the_key_is_up_is_nothing() {
        let mut r = Rig::new(Key::RightCommand);
        assert_eq!(r.go(FlagsChanged, 56, LSHIFT), (None, false));
        assert_eq!(r.go(KeyDown, 8, LSHIFT), (None, false));
    }

    #[test]
    fn keys_pass_untouched_when_idle() {
        let mut r = Rig::new(Key::RightCommand);
        assert_eq!(r.go(KeyDown, 0, 0), (None, false));
        assert_eq!(r.go(KeyDown, ESCAPE, 0), (None, false));
        assert_eq!(r.go(KeyUp, ESCAPE, 0), (None, false));
    }

    #[test]
    fn esc_while_recording_is_swallowed_with_its_release() {
        let mut r = Rig::new(Key::RightCommand);
        r.recording = true;
        assert_eq!(r.go(KeyDown, ESCAPE, 0), (Some(KeyEvent::Escape), true));
        assert_eq!(r.repeat(KeyDown, ESCAPE, 0), (None, true));
        r.recording = false;
        assert_eq!(r.go(KeyUp, ESCAPE, 0), (None, true));
        // The next Esc is nobody's but the agent's.
        assert_eq!(r.go(KeyUp, ESCAPE, 0), (None, false));
    }

    #[test]
    fn esc_while_the_key_is_down_but_not_recording_passes_as_other() {
        let mut r = Rig::new(Key::RightCommand);
        r.go(FlagsChanged, 54, RCMD);
        assert_eq!(r.go(KeyDown, ESCAPE, RCMD), (Some(KeyEvent::Other), false));
    }

    #[test]
    fn other_keys_while_recording_pass_as_other() {
        let mut r = Rig::new(Key::RightCommand);
        r.recording = true;
        assert_eq!(r.go(KeyDown, 0, 0), (Some(KeyEvent::Other), false));
        assert_eq!(r.repeat(KeyDown, 0, 0), (None, false));
    }

    #[test]
    fn modifiers_never_swallowed() {
        let mut r = Rig::new(Key::RightCommand);
        assert!(!r.go(FlagsChanged, 54, RCMD).1);
        assert!(!r.go(FlagsChanged, 56, RCMD | LSHIFT).1);
        assert!(!r.go(FlagsChanged, 54, 0).1);
    }
}
