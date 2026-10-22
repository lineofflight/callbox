//! macOS: a Core Graphics event tap on its own thread. The tap needs
//! Accessibility; until it is granted the thread asks and polls, and
//! installs the tap once it is, with no restart.

use super::KeyEvent;
use crate::config::Key;
use anyhow::Result;
use core_foundation::base::{Boolean, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::mach_port::CFMachPortRef;
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode};
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::event::{
    CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType,
    CallbackResult, EventField,
};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    fn CGEventSourceFlagsState(state: i32) -> u64;
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
}

/// `kCGEventSourceStateHIDSystemState`: what the hardware says is held.
const HID_SYSTEM_STATE: i32 = 1;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> Boolean;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> Boolean;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
}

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

/// What the key is, by keycode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Watched {
    /// A modifier, seen in flags-changed events, down while `mask` is set.
    Modifier { code: u16, mask: u64 },
    /// A function key, seen as an ordinary key.
    Function { code: u16 },
}

impl Watched {
    fn of(key: Key) -> Watched {
        let modifier = |code| Watched::Modifier {
            code,
            mask: MODIFIERS.iter().find(|m| m.0 == code).unwrap().1,
        };
        match key {
            Key::RightCommand => modifier(54),
            Key::RightOption => modifier(61),
            Key::RightControl => modifier(62),
            Key::RightShift => modifier(60),
            Key::Fn => modifier(63),
            Key::F13 => Watched::Function { code: 105 },
            Key::F14 => Watched::Function { code: 107 },
            Key::F15 => Watched::Function { code: 113 },
            Key::F16 => Watched::Function { code: 106 },
            Key::F17 => Watched::Function { code: 64 },
            Key::F18 => Watched::Function { code: 79 },
            Key::F19 => Watched::Function { code: 80 },
        }
    }
}

impl Watched {
    /// Whether the hardware says the key is held right now.
    fn physically_down(self) -> bool {
        // SAFETY: both only read the system's input state.
        unsafe {
            match self {
                Watched::Modifier { mask, .. } => {
                    CGEventSourceFlagsState(HID_SYSTEM_STATE) & mask != 0
                }
                Watched::Function { code } => CGEventSourceKeyState(HID_SYSTEM_STATE, code),
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A click, drag or scroll: a shortcut if the key is held.
    Pointer,
    FlagsChanged,
    KeyDown,
    KeyUp,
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
        Kind::Pointer => (state.down.then_some(KeyEvent::Other), false),
        Kind::FlagsChanged => {
            if let Watched::Modifier { code: own, mask } = watched
                && code == own
            {
                let held = flags & mask != 0;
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
            if watched == (Watched::Function { code }) {
                if state.down || repeat {
                    return (None, true);
                }
                state.down = true;
                return (Some(KeyEvent::Down), true);
            }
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
            if watched == (Watched::Function { code }) {
                let was_down = std::mem::take(&mut state.down);
                return (was_down.then_some(KeyEvent::Up), true);
            }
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

pub fn listen(
    key: Key,
    recording: Arc<AtomicBool>,
    tx: Sender<(KeyEvent, Instant)>,
) -> Result<Tap> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::Builder::new()
        .name("listen-keys".into())
        .spawn(move || run(Watched::of(key), recording, tx, flag))?;
    Ok(Tap { stop })
}

/// Whether this process has Accessibility. With `prompt`, macOS shows its
/// dialog when it does not.
fn trusted(prompt: bool) -> bool {
    // SAFETY: the option key is an immutable constant and `options` outlives
    // the call.
    unsafe {
        if !prompt {
            return AXIsProcessTrusted() != 0;
        }
        let key = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
        let options = CFDictionary::from_CFType_pairs(&[(key, CFBoolean::true_value())]);
        AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) != 0
    }
}

/// Run this program again in this process, as it was started. If that
/// fails, exit, and launchd starts it again.
fn restart() -> ! {
    use std::os::unix::process::CommandExt;
    let err = match std::env::current_exe() {
        Ok(exe) => std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .exec(),
        Err(err) => err,
    };
    tracing::error!("cannot start again: {err}");
    std::process::exit(1);
}

fn install(
    watched: Watched,
    recording: Arc<AtomicBool>,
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
                | CGEventType::OtherMouseDown
                | CGEventType::ScrollWheel => Kind::Pointer,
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

/// The tap's thread: install the tap once Accessibility is there, then run
/// the loop in short turns so a dropped `Tap` is noticed.
fn run(
    watched: Watched,
    recording: Arc<AtomicBool>,
    tx: Sender<(KeyEvent, Instant)>,
    stop: Arc<AtomicBool>,
) {
    let mut tap = None;
    let mut asked = false;
    let mut waited = false;
    let mut warned = false;
    while !stop.load(Ordering::Acquire) {
        if tap.is_none() {
            let ok = trusted(!asked);
            asked = true;
            if ok && waited {
                // A process that started without Accessibility still sees
                // no keys once it is granted; a fresh one does.
                tracing::info!("Accessibility granted; starting again to watch the key");
                restart();
            } else if ok {
                tap = install(watched, recording.clone(), tx.clone());
                if tap.is_some() {
                    tracing::info!("watching the key");
                } else if !warned {
                    warned = true;
                    tracing::warn!("cannot create the key tap; trying again every 2 s");
                }
            } else if !waited {
                waited = true;
                tracing::warn!(
                    "the key is not watched until Accessibility is granted in System Settings > Privacy & Security"
                );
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
        assert_eq!(r.go(Pointer, 0, 0), (None, false));
        r.go(FlagsChanged, 54, RCMD);
        assert_eq!(r.go(Pointer, 0, RCMD), (Some(KeyEvent::Other), false));
        r.go(FlagsChanged, 54, 0);
        assert_eq!(r.go(Pointer, 0, 0), (None, false));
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
    fn function_key_hold_is_swallowed() {
        let mut r = Rig::new(Key::F13);
        assert_eq!(r.go(KeyDown, 105, 0), (Some(KeyEvent::Down), true));
        assert_eq!(r.repeat(KeyDown, 105, 0), (None, true));
        assert_eq!(r.repeat(KeyDown, 105, 0), (None, true));
        assert_eq!(r.go(KeyUp, 105, 0), (Some(KeyEvent::Up), true));
    }

    #[test]
    fn function_key_tap_twice() {
        let mut r = Rig::new(Key::F19);
        for _ in 0..2 {
            assert_eq!(r.go(KeyDown, 80, 0), (Some(KeyEvent::Down), true));
            assert_eq!(r.go(KeyUp, 80, 0), (Some(KeyEvent::Up), true));
        }
    }

    #[test]
    fn function_key_codes() {
        for (key, code) in [
            (Key::F13, 105),
            (Key::F14, 107),
            (Key::F15, 113),
            (Key::F16, 106),
            (Key::F17, 64),
            (Key::F18, 79),
            (Key::F19, 80),
        ] {
            let mut r = Rig::new(key);
            assert_eq!(r.go(KeyDown, code, 0), (Some(KeyEvent::Down), true));
            // Another function key is not it.
            let other = if code == 105 { 107 } else { 105 };
            assert_eq!(r.go(KeyDown, other, 0), (Some(KeyEvent::Other), false));
        }
    }

    #[test]
    fn function_key_release_without_a_press_passes_nothing_on_to_us() {
        let mut r = Rig::new(Key::F13);
        assert_eq!(r.go(KeyUp, 105, 0), (None, true));
    }

    #[test]
    fn modifiers_never_swallowed() {
        let mut r = Rig::new(Key::RightCommand);
        assert!(!r.go(FlagsChanged, 54, RCMD).1);
        assert!(!r.go(FlagsChanged, 56, RCMD | LSHIFT).1);
        assert!(!r.go(FlagsChanged, 54, 0).1);
    }
}
