//! macOS: unicode strings on Core Graphics keyboard events, so the layout
//! does not matter and no modifier held down changes the words. And what
//! Accessibility says is in front: the window, so nothing is typed into
//! another, and the app and its window's document, for the folder a
//! dictation is in (`crate::focus`). Accessibility also brings a window
//! back to the front, for a dictation that began in it.

use crate::focus::{self, Front};
use anyhow::{Result, anyhow};
use core_foundation::array::CFArray;
use core_foundation::base::{Boolean, CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation, EventField};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::window;
use std::ffi::{OsString, c_int, c_void};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> Boolean;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFHash(cf: CFTypeRef) -> usize;
}

type AXUIElementRef = *const c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementGetPid(element: AXUIElementRef, pid: *mut i32) -> i32;
    fn AXUIElementSetAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> i32;
    fn AXUIElementPerformAction(element: AXUIElementRef, action: CFStringRef) -> i32;
}

// In libSystem.
unsafe extern "C" {
    fn proc_pidpath(pid: c_int, buffer: *mut c_void, size: u32) -> c_int;
}

/// The most `proc_pidpath` writes (`PROC_PIDPATHINFO_MAXSIZE`).
const PATH_MAX: usize = 4096;

/// UTF-16 units to a keystroke. A few dozen is safe; 20 is what the
/// system takes reliably.
const CHUNK: usize = 20;

/// The Delete key, which takes back the character before the cursor
/// (`kVK_Delete`).
const DELETE: u16 = 51;
const RETURN: u16 = 36;

pub struct Keyboard;

impl Keyboard {
    /// Herdr's commands, where they are installed, are checked to be its
    /// own now, on a thread of its own, and the app in front asked for
    /// once, which first connects to the window server, in about 70 ms:
    /// the first dictation would else spend its whole wait for the folder
    /// on those.
    pub fn new() -> Result<Keyboard> {
        std::thread::Builder::new()
            .name("listen-focus-trust".into())
            .spawn(|| {
                focused_app();
                let home = common::paths::home();
                let app = PathBuf::from("/Applications/Herdr.app/Contents/MacOS/Herdr");
                for program in std::iter::once(app).chain(focus::herdr::core(&home)) {
                    focus::signed::herdr(&program);
                }
            })?;
        Ok(Keyboard)
    }
}

/// An attribute of an Accessibility element, owned by the caller.
///
/// # Safety
/// `element` must be a valid AXUIElement.
unsafe fn attribute(element: CFTypeRef, name: &'static str) -> Option<CFType> {
    let name = CFString::from_static_string(name);
    let mut value: CFTypeRef = std::ptr::null();
    // SAFETY: per the caller; `value` is ours and wrapped under the create rule.
    unsafe {
        let err = AXUIElementCopyAttributeValue(element, name.as_concrete_TypeRef(), &mut value);
        (err == 0 && !value.is_null()).then(|| CFType::wrap_under_create_rule(value))
    }
}

/// The window Accessibility says has focus, as an id: the app's pid and
/// the window element's hash. It follows a change with no main run loop to
/// deliver it, and tells two windows of one app apart. Two windows can in
/// principle share a hash, which only lets typing continue where it would
/// have halted; `None` when Accessibility cannot say.
fn focused_window() -> Option<i64> {
    let (app, pid) = focused_app()?;
    Some(window_of(&app, pid))
}

/// The id of `app`'s focused window, as `focused_window` gives it.
fn window_of(app: &CFType, pid: i32) -> i64 {
    // An app with no window it will name still has an id, its own: so a
    // switch to it differs from the window the dictation began in.
    // SAFETY: `app` is a valid element, and the window one while held.
    let hash = unsafe {
        attribute(app.as_CFTypeRef(), "AXFocusedWindow")
            .map_or(0, |window| CFHash(window.as_CFTypeRef()) as u32)
    };
    (i64::from(pid) << 32) | i64::from(hash)
}

/// Brings `id`, a window as `window_of` names it, to the front: raised and
/// made main in its app, and the app made frontmost. Whether the window
/// is still there; the id of an app that names no window is the app's.
fn raise(id: i64) -> bool {
    let (pid, hash) = ((id >> 32) as i32, id as u32);
    let yes = CFBoolean::true_value();
    // SAFETY: the app element is ours, released by wrapping it under the
    // create rule; the windows are the array's, which outlives their use.
    unsafe {
        let app = AXUIElementCreateApplication(pid);
        if app.is_null() {
            return false;
        }
        let app = CFType::wrap_under_create_rule(app as CFTypeRef);
        if hash != 0 {
            let Some(windows) = attribute(app.as_CFTypeRef(), "AXWindows")
                .and_then(|windows| windows.downcast::<CFArray>())
            else {
                return false;
            };
            let Some(window) = windows
                .iter()
                .find(|window| CFHash(**window) as u32 == hash)
            else {
                return false;
            };
            let main = CFString::from_static_string("AXMain");
            AXUIElementSetAttributeValue(*window, main.as_concrete_TypeRef(), yes.as_CFTypeRef());
            let action = CFString::from_static_string("AXRaise");
            AXUIElementPerformAction(*window, action.as_concrete_TypeRef());
        }
        let frontmost = CFString::from_static_string("AXFrontmost");
        AXUIElementSetAttributeValue(
            app.as_CFTypeRef(),
            frontmost.as_concrete_TypeRef(),
            yes.as_CFTypeRef(),
        ) == 0
    }
}

/// Whether `program` is callbox's own: beside this one, as the menu bar
/// is in Callbox.app.
fn ours(program: &Path, own: &Path) -> bool {
    program
        .parent()
        .is_some_and(|folder| own.parent() == Some(folder))
}

/// The app in front as a turn of live mode starts (`pick`), as an element
/// and its pid.
fn front_other() -> Option<(CFType, i32)> {
    let own = std::env::current_exe().ok()?;
    let focused = focused_app();
    let windows = on_screen()?;
    let ours = |pid: i32| executable(pid).is_none_or(|program| ours(&program, &own));
    let pid = pick(focused.as_ref().map(|&(_, pid)| pid), &windows, ours)?;
    if let Some((app, focused)) = focused
        && focused == pid
    {
        return Some((app, pid));
    }
    // SAFETY: the element is ours, released by wrapping it under the
    // create rule.
    unsafe {
        let app = AXUIElementCreateApplication(pid);
        (!app.is_null()).then(|| (CFType::wrap_under_create_rule(app as CFTypeRef), pid))
    }
}

/// Of `focused`, the app Accessibility says has focus, and `windows`, on
/// screen front to back as (layer, pid), the app a turn of live mode is for:
/// the focused one, if it has an ordinary window (layer 0) and is not
/// callbox's own (`ours`); else the one with the frontmost such window.
/// While the menu bar's menu is open, focus is said to be on callbox's
/// menu bar, or on the system's, which has none.
fn pick(focused: Option<i32>, windows: &[(i32, i32)], ours: impl Fn(i32) -> bool) -> Option<i32> {
    let mut ordinary = windows
        .iter()
        .filter(|&&(layer, _)| layer == 0)
        .map(|&(_, pid)| pid);
    if let Some(pid) = focused
        && ordinary.clone().any(|owner| owner == pid)
        && !ours(pid)
    {
        return Some(pid);
    }
    ordinary.find(|&pid| !ours(pid))
}

/// The app Accessibility says has focus, as an element and its pid.
fn focused_app() -> Option<(CFType, i32)> {
    system_focus().or_else(frontmost)
}

/// The app the system-wide element says has focus. However trusted the
/// process, it cannot say (`kAXErrorCannotComplete`) until the process has
/// asked an app itself, as `frontmost` does.
fn system_focus() -> Option<(CFType, i32)> {
    // SAFETY: the elements are ours and released by wrapping them under the
    // create rule; each outlives the calls on it.
    unsafe {
        let system = AXUIElementCreateSystemWide();
        if system.is_null() {
            return None;
        }
        let system = CFType::wrap_under_create_rule(system as CFTypeRef);
        let app = attribute(system.as_CFTypeRef(), "AXFocusedApplication")?;
        let mut pid = 0;
        if AXUIElementGetPid(app.as_CFTypeRef(), &mut pid) != 0 || pid <= 0 {
            return None;
        }
        Some((app, pid))
    }
}

/// The app that says it is frontmost, of those with a window on screen,
/// asked in the order `owners` gives. The window server's list is live
/// with no main run loop, where `NSWorkspace` would go stale.
fn frontmost() -> Option<(CFType, i32)> {
    owners(&on_screen()?).into_iter().find_map(|pid| {
        // SAFETY: the element is ours, released by wrapping it under the
        // create rule, and outlives the call on it.
        let app = unsafe {
            let app = AXUIElementCreateApplication(pid);
            if app.is_null() {
                return None;
            }
            CFType::wrap_under_create_rule(app as CFTypeRef)
        };
        // SAFETY: `app` is a valid element.
        let front = unsafe { attribute(app.as_CFTypeRef(), "AXFrontmost") }?
            .downcast::<CFBoolean>()
            .is_some_and(bool::from);
        front.then_some((app, pid))
    })
}

/// The windows on screen, front to back, as each one's layer and pid.
fn on_screen() -> Option<Vec<(i32, i32)>> {
    let list = window::copy_window_info(
        window::kCGWindowListOptionOnScreenOnly | window::kCGWindowListExcludeDesktopElements,
        window::kCGNullWindowID,
    )?;
    // SAFETY: the keys are the system's constants, retained under the get
    // rule; each item of the list is a dictionary it holds, likewise.
    let windows: Vec<(i32, i32)> = unsafe {
        let layer = CFString::wrap_under_get_rule(window::kCGWindowLayer).as_CFType();
        let owner = CFString::wrap_under_get_rule(window::kCGWindowOwnerPID).as_CFType();
        list.iter()
            .filter_map(|item| {
                let info = CFDictionary::<CFType, CFType>::wrap_under_get_rule(*item as _);
                let number = |key: &CFType| info.find(key)?.downcast::<CFNumber>()?.to_i32();
                Some((number(&layer)?, number(&owner)?))
            })
            .collect()
    };
    Some(windows)
}

/// The apps that own `windows`, given front to back as each one's layer
/// and pid, each once: the owners of ordinary windows (layer 0) first, as
/// the app in front has one unless it has none on screen, then the rest.
fn owners(windows: &[(i32, i32)]) -> Vec<i32> {
    let ordinary = windows.iter().filter(|(layer, _)| *layer == 0);
    let rest = windows.iter().filter(|(layer, _)| *layer != 0);
    let mut pids = Vec::new();
    for &(_, pid) in ordinary.chain(rest) {
        if pid > 0 && !pids.contains(&pid) {
            pids.push(pid);
        }
    }
    pids
}

/// The executable process `pid` runs.
fn executable(pid: i32) -> Option<PathBuf> {
    let mut buffer = vec![0u8; PATH_MAX];
    // SAFETY: the buffer is ours and as long as said.
    let n = unsafe { proc_pidpath(pid, buffer.as_mut_ptr().cast(), PATH_MAX as u32) };
    let n = usize::try_from(n).ok().filter(|&n| n > 0)?;
    buffer.truncate(n);
    Some(PathBuf::from(OsString::from_vec(buffer)))
}

/// The app in front and the document its focused window names, a `file:`
/// URL, if it names one; `None` when Accessibility cannot say.
fn front_app() -> Option<Front> {
    let (app, pid) = focused_app()?;
    // SAFETY: `app` is a valid element, and the window one while held.
    let document = unsafe {
        attribute(app.as_CFTypeRef(), "AXFocusedWindow")
            .and_then(|window| attribute(window.as_CFTypeRef(), "AXDocument"))
            .and_then(|document| document.downcast::<CFString>())
            .map(|url| url.to_string())
    };
    Some(Front {
        app: executable(pid)?,
        document,
    })
}

/// `text` as UTF-16 chunks of at most `CHUNK` units, none splitting a
/// surrogate pair and none starting with a space: the Herdr app, built on
/// GPUI, takes a keystroke that starts with one for the space bar and
/// drops the rest, so such a space is a keystroke of its own.
/// Line breaks become spaces: Return is never pressed.
fn chunks(text: &str) -> Vec<Vec<u16>> {
    let mut out = Vec::new();
    let mut current: Vec<u16> = Vec::new();
    let mut buf = [0u16; 2];
    for c in text.chars() {
        let c = if matches!(c, '\n' | '\r') { ' ' } else { c };
        let units = c.encode_utf16(&mut buf);
        if current.len() + units.len() > CHUNK {
            out.push(std::mem::take(&mut current));
        }
        if current.is_empty() && c == ' ' {
            out.push(vec![b' '.into()]);
            continue;
        }
        current.extend_from_slice(units);
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

impl super::Output for Keyboard {
    fn front(&self) -> Option<i64> {
        focused_window()
    }

    fn front_other(&self) -> Option<i64> {
        front_other()
            .map(|(app, pid)| window_of(&app, pid))
            .or_else(focused_window)
    }

    fn raise(&self, window: i64) -> bool {
        raise(window)
    }

    /// Off this thread, as an app that does not answer keeps Accessibility
    /// waiting for seconds.
    fn folder(&self) -> Option<PathBuf> {
        let deadline = Instant::now() + focus::BUDGET;
        focus::within(focus::BUDGET, move || {
            let home = common::paths::home();
            focus::folder(&front_app()?, &home, &focus::signed::herdr, deadline)
        })
    }

    fn secure(&self) -> bool {
        // SAFETY: takes nothing and only reads the input state.
        unsafe { IsSecureEventInputEnabled() != 0 }
    }

    fn type_text(&mut self, text: &str) -> Result<()> {
        let source = source()?;
        for chunk in chunks(text) {
            press(&source, 0, |event| {
                event.set_string_from_utf16_unchecked(&chunk)
            })?;
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }

    fn ignores_held_keys(&self) -> bool {
        true
    }

    fn erases(&self) -> bool {
        true
    }

    /// At the pace text is typed: a pause each `CHUNK` presses.
    fn erase(&mut self, chars: usize) -> Result<()> {
        let source = source()?;
        for done in 1..=chars {
            press(&source, DELETE, |_| {})?;
            if done % CHUNK == 0 {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        Ok(())
    }

    /// Return, after a pause so the app has the text typed before it.
    fn enter(&mut self) -> Result<()> {
        std::thread::sleep(Duration::from_millis(30));
        press(&source()?, RETURN, |_| {})
    }
}

fn source() -> Result<CGEventSource> {
    CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .map_err(|()| anyhow!("cannot make a keyboard event source"))
}

/// Key `code` down and up, each event made by `make` first, with no
/// modifiers and marked as ours.
fn press(source: &CGEventSource, code: u16, make: impl Fn(&CGEvent)) -> Result<()> {
    for down in [true, false] {
        let event = CGEvent::new_keyboard_event(source.clone(), code, down)
            .map_err(|()| anyhow!("cannot make a keyboard event"))?;
        make(&event);
        // A modifier still held must not turn the words into shortcuts.
        event.set_flags(CGEventFlags::CGEventFlagNull);
        // So the key tap knows these keystrokes are ours.
        event.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, super::TYPED_MARK);
        event.post(CGEventTapLocation::HID);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{chunks, ours, owners, pick};
    use std::path::Path;

    /// A turn of live mode is for an app with an ordinary window, not
    /// callbox's own menu bar or the system's that hosts its menu, which
    /// Accessibility may say has focus while the menu is open.
    #[test]
    fn live_mode_picks_an_app_with_an_ordinary_window() {
        // Front to back, as (layer, pid): the menu bar (720), the window
        // server (439), callbox's dictation window (25), Herdr (60), then
        // Safari (21).
        let windows = [(25, 720), (24, 439), (0, 25), (0, 60), (0, 60), (0, 21)];
        let ours = |pid| pid == 25;
        assert_eq!(pick(Some(60), &windows, ours), Some(60));
        assert_eq!(pick(Some(21), &windows, ours), Some(21), "behind Herdr");
        assert_eq!(pick(Some(720), &windows, ours), Some(60), "the menu bar");
        assert_eq!(pick(Some(25), &windows, ours), Some(60), "callbox's");
        assert_eq!(pick(None, &windows, ours), Some(60));
        assert_eq!(pick(Some(720), &[(25, 720), (0, 25)], ours), None);
    }

    /// The menu bar, beside callbox in its app, is callbox's own; an app
    /// elsewhere is not.
    #[test]
    fn a_program_beside_callbox_is_its_own() {
        let own = Path::new("/Applications/Callbox.app/Contents/MacOS/callbox");
        let menu = Path::new("/Applications/Callbox.app/Contents/MacOS/CallboxMenuBar");
        let herdr = Path::new("/Applications/Herdr.app/Contents/MacOS/Herdr");
        assert!(ours(menu, own));
        assert!(ours(own, own));
        assert!(!ours(herdr, own));
        assert!(!ours(Path::new("Herdr"), own));
    }

    #[test]
    fn the_apps_asked_whether_in_front_are_each_asked_once_ordinary_windows_first() {
        // Front to back, as (layer, pid): a floating panel over Herdr's
        // two windows, then Safari's, a menu bar item and a stray pid.
        let windows = [
            (3, 70),
            (0, 60),
            (0, 60),
            (25, 1),
            (0, 21),
            (0, 60),
            (3, 70),
            (0, 0),
        ];
        assert_eq!(owners(&windows), [60, 21, 70, 1]);
        assert!(owners(&[]).is_empty());
    }

    #[test]
    fn short_text_is_one_chunk() {
        assert_eq!(chunks("hi").len(), 1);
        assert!(chunks("").is_empty());
    }

    #[test]
    fn long_text_is_split_within_the_limit() {
        let parts = chunks(&"a".repeat(45));
        assert_eq!(parts.iter().map(Vec::len).collect::<Vec<_>>(), [20, 20, 5]);
    }

    #[test]
    fn surrogate_pairs_stay_whole() {
        let text = format!("{}😀", "a".repeat(19));
        let parts = chunks(&text);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].len(), 19);
        assert_eq!(String::from_utf16(&parts[1]).unwrap(), "😀");
    }

    #[test]
    fn a_space_starting_a_chunk_is_a_keystroke_of_its_own() {
        let words = |text: &str| -> Vec<String> {
            chunks(text)
                .iter()
                .map(|c| String::from_utf16(c).unwrap())
                .collect()
        };
        assert_eq!(words(" three four"), [" ", "three four"]);
        assert_eq!(
            words(&format!("{} bb", "a".repeat(20))),
            ["a".repeat(20), " ".into(), "bb".into()]
        );
        assert_eq!(words("  x"), [" ", " ", "x"]);
    }

    #[test]
    fn line_breaks_never_reach_the_keyboard() {
        let parts = chunks("a\nb\r\nc");
        assert_eq!(String::from_utf16(&parts[0]).unwrap(), "a b  c");
    }
}
