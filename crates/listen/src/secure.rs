//! Secure input, which macOS gives an app that asks: a password field
//! while it has the keyboard, and Terminal's or iTerm2's Secure Keyboard
//! Entry for as long as it is on. While any app holds it, the key tap sees
//! the modifiers but no other key, so the dictation key still goes down
//! and up while Esc and a shortcut's key go unseen, and nothing can be
//! typed: a dictation started then could be neither cancelled nor typed.
//!
//! So it is watched, about once a second (`EVERY`), and once held for
//! `LASTS`, longer than a password field holds it, the key starts no
//! dictation, and the window says which app holds it, as `callbox
//! status` does. The app is found as the window server tells the I/O
//! Registry, through IOKit, best effort: it may be missing, a parent, or
//! loginwindow, and where the holder is not in front, the window server
//! names the app that is.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long secure input is held before it counts as lasting.
pub const LASTS: Duration = Duration::from_secs(3);
/// How often it is looked at.
pub const EVERY: Duration = Duration::from_secs(1);

/// The terminals whose menu turns secure input on as Secure Keyboard
/// Entry, by the names their bundles give.
const ENTRY: [&str; 3] = ["Terminal", "iTerm2", "Ghostty"];

/// Secure input held for good, and by which app, where that can be found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub app: Option<String>,
}

impl Held {
    /// Who holds it, as what to turn off: "iTerm2 has Secure Keyboard Entry
    /// on", "1Password has secure input on", "another app has secure input
    /// on", lower case where no app is named, for after a colon.
    pub fn words(&self) -> String {
        match self.app.as_deref() {
            Some(app) if ENTRY.contains(&app) => format!("{app} has Secure Keyboard Entry on"),
            Some(app) => format!("{app} has secure input on"),
            None => "another app has secure input on".to_string(),
        }
    }
}

/// The 3 s rule: since when secure input has been held.
#[derive(Debug, Default)]
pub struct Hold {
    since: Option<Instant>,
}

impl Hold {
    /// Secure input is `held` at `now`, or not: whether it has lasted.
    pub fn seen(&mut self, held: bool, now: Instant) -> bool {
        if !held {
            self.since = None;
            return false;
        }
        let since = *self.since.get_or_insert(now);
        now.duration_since(since) >= LASTS
    }
}

/// What the watch last saw, shared with the session and the status.
/// Cheap to clone; every clone shares it. It never lasts where nothing
/// watches.
#[derive(Debug, Clone, Default)]
pub struct Secure(Arc<Mutex<Option<Held>>>);

impl Secure {
    /// Secure input, while it lasts.
    pub fn lasting(&self) -> Option<Held> {
        self.lock().clone()
    }

    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    pub(crate) fn set(&self, held: Option<Held>) {
        *self.lock() = held;
    }

    fn lock(&self) -> MutexGuard<'_, Option<Held>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Watches secure input on a thread of its own until dropped, where the
/// system has it, a Mac; elsewhere it never lasts.
pub struct Watch {
    secure: Secure,
    stop: Arc<AtomicBool>,
}

impl Watch {
    pub fn start() -> anyhow::Result<Watch> {
        let watch = Watch {
            secure: Secure::default(),
            stop: Arc::default(),
        };
        #[cfg(target_os = "macos")]
        {
            let (secure, stop) = (watch.secure.clone(), watch.stop.clone());
            std::thread::Builder::new()
                .name("listen-secure-input".into())
                .spawn(move || mac::watch(&secure, &stop))?;
        }
        Ok(watch)
    }

    /// What it sees.
    pub fn secure(&self) -> Secure {
        self.secure.clone()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// The app bundle `program` belongs to: the outermost around it, as a
/// helper inside an app is that app's.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn app_of(program: &Path) -> Option<&Path> {
    program
        .ancestors()
        .filter(|path| path.extension().is_some_and(|ext| ext == "app"))
        .last()
}

/// Of the console's sessions, as (user, holder) where each says, the
/// holder in `uid`'s, else in any.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn pick(sessions: &[(Option<u32>, Option<i32>)], uid: u32) -> Option<i32> {
    let mine = sessions
        .iter()
        .find(|(user, pid)| *user == Some(uid) && pid.is_some());
    mine.or_else(|| sessions.iter().find(|(_, pid)| pid.is_some()))
        .and_then(|&(_, pid)| pid)
}

#[cfg(target_os = "macos")]
pub(crate) mod mac {
    use super::{EVERY, Held, Hold, Secure, app_of, pick};
    use core_foundation::array::CFArray;
    use core_foundation::base::{Boolean, CFAllocatorRef, CFType, CFTypeRef, TCFType};
    use core_foundation::bundle::CFBundle;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::string::{CFString, CFStringRef};
    use core_foundation::url::CFURL;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn IsSecureEventInputEnabled() -> Boolean;
    }

    /// An I/O Registry entry (`io_object_t`).
    type IoObject = u32;

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IORegistryGetRootEntry(main_port: u32) -> IoObject;
        fn IORegistryEntryCreateCFProperty(
            entry: IoObject,
            key: CFStringRef,
            allocator: CFAllocatorRef,
            options: u32,
        ) -> CFTypeRef;
        fn IOObjectRelease(object: IoObject) -> i32;
    }

    // In libSystem.
    unsafe extern "C" {
        fn getuid() -> u32;
    }

    /// Whether any app holds secure input now.
    pub(crate) fn enabled() -> bool {
        // SAFETY: takes nothing and only reads the input state.
        unsafe { IsSecureEventInputEnabled() != 0 }
    }

    /// Looks every `EVERY` until `stop`, and keeps in `secure` whether it
    /// lasts, and who holds it. The app may be logged: it is no word of
    /// yours.
    pub(super) fn watch(secure: &Secure, stop: &AtomicBool) {
        let mut hold = Hold::default();
        let mut told = None;
        while !stop.load(Ordering::Acquire) {
            let lasting = hold.seen(enabled(), Instant::now());
            let held = lasting.then(|| Held {
                app: holder().and_then(app_name),
            });
            if held != told {
                match &held {
                    Some(held) => tracing::info!(
                        "secure input lasts, so the key starts no dictation: {}",
                        held.words()
                    ),
                    None => tracing::info!("secure input let go"),
                }
                secure.set(held.clone());
                told = held;
            }
            std::thread::sleep(EVERY);
        }
    }

    /// The process holding secure input, as the window server tells the
    /// I/O Registry's console sessions.
    pub(super) fn holder() -> Option<i32> {
        // SAFETY: takes nothing.
        pick(&sessions()?, unsafe { getuid() })
    }

    /// The console's sessions, as (user, holder of secure input) where
    /// each says.
    pub(super) fn sessions() -> Option<Vec<(Option<u32>, Option<i32>)>> {
        // SAFETY: the root entry is released once asked; the property is
        // ours, wrapped under the create rule.
        let users = unsafe {
            let root = IORegistryGetRootEntry(0);
            if root == 0 {
                return None;
            }
            let key = CFString::from_static_string("IOConsoleUsers");
            let users = IORegistryEntryCreateCFProperty(
                root,
                key.as_concrete_TypeRef(),
                std::ptr::null(),
                0,
            );
            IOObjectRelease(root);
            if users.is_null() {
                return None;
            }
            CFType::wrap_under_create_rule(users)
        };
        let users = users.downcast::<CFArray>()?;
        let user = CFString::from_static_string("kCGSSessionUserIDKey").as_CFType();
        let pid = CFString::from_static_string("kCGSSessionSecureInputPID").as_CFType();
        let sessions: Vec<_> = users
            .iter()
            .map(|session| {
                // SAFETY: each item of the array is a dictionary it holds,
                // retained under the get rule.
                let session =
                    unsafe { CFDictionary::<CFType, CFType>::wrap_under_get_rule(*session as _) };
                let number = |key: &CFType| session.find(key)?.downcast::<CFNumber>()?.to_i64();
                let user = number(&user).and_then(|n| u32::try_from(n).ok());
                let pid = number(&pid)
                    .and_then(|n| i32::try_from(n).ok())
                    .filter(|&n| n > 0);
                (user, pid)
            })
            .collect();
        Some(sessions)
    }

    /// The name of the app process `pid` belongs to, as its bundle gives
    /// it, else its program's.
    fn app_name(pid: i32) -> Option<String> {
        let program = crate::output::macos::executable(pid)?;
        app_of(&program)
            .and_then(bundle_name)
            .or_else(|| Some(program.file_name()?.to_string_lossy().into_owned()))
    }

    /// The name the bundle at `app` gives itself.
    pub(super) fn bundle_name(app: &Path) -> Option<String> {
        let bundle = CFBundle::new(CFURL::from_path(app, true)?)?;
        let info = bundle.info_dictionary();
        ["CFBundleDisplayName", "CFBundleName"]
            .into_iter()
            .find_map(|key| {
                info.find(CFString::from_static_string(key))?
                    .downcast::<CFString>()
                    .map(|name| name.to_string())
            })
            .filter(|name| !name.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A password field holds secure input a moment; held for 3 s, it
    /// lasts, until it is let go.
    #[test]
    fn secure_input_lasts_once_held_for_3_s() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut hold = Hold::default();
        assert!(!hold.seen(false, at(0)));
        assert!(!hold.seen(true, at(1)));
        assert!(!hold.seen(true, at(3)), "2 s");
        assert!(hold.seen(true, at(4)), "3 s");
        assert!(hold.seen(true, at(60)));
        assert!(!hold.seen(false, at(61)));
        assert!(!hold.seen(true, at(62)), "held again, afresh");
        assert_eq!(LASTS, Duration::from_secs(3));
        assert_eq!(EVERY, Duration::from_secs(1));
    }

    /// The terminals with a Secure Keyboard Entry menu item are told to
    /// have it on, so you know what to turn off; any other app has secure
    /// input; one that can't be found is another app.
    #[test]
    fn who_holds_it_reads_as_what_to_turn_off() {
        let held = |app: Option<&str>| Held {
            app: app.map(str::to_string),
        };
        assert_eq!(
            held(Some("iTerm2")).words(),
            "iTerm2 has Secure Keyboard Entry on"
        );
        assert_eq!(
            held(Some("Terminal")).words(),
            "Terminal has Secure Keyboard Entry on"
        );
        assert_eq!(
            held(Some("Ghostty")).words(),
            "Ghostty has Secure Keyboard Entry on"
        );
        assert_eq!(
            held(Some("1Password")).words(),
            "1Password has secure input on"
        );
        assert_eq!(held(None).words(), "another app has secure input on");
    }

    /// The app a process belongs to is the outermost bundle around its
    /// program: a helper inside an app is that app's.
    #[test]
    fn a_program_belongs_to_its_outermost_app() {
        assert_eq!(
            app_of(Path::new("/Applications/iTerm.app/Contents/MacOS/iTerm2")),
            Some(Path::new("/Applications/iTerm.app"))
        );
        let helper = "/Applications/1Password.app/Contents/Library/LoginItems/1Password Helper.app/Contents/MacOS/1Password Helper";
        assert_eq!(
            app_of(Path::new(helper)),
            Some(Path::new("/Applications/1Password.app"))
        );
        assert_eq!(app_of(Path::new("/usr/bin/sudo")), None);
    }

    /// Of the console's sessions, as (user, holder) where they say, the
    /// holder in this user's, else in any.
    #[test]
    fn the_holder_is_read_from_this_user_s_session_first() {
        let sessions = [
            (Some(501), None),
            (Some(502), Some(88)),
            (Some(501), Some(77)),
        ];
        assert_eq!(pick(&sessions, 501), Some(77));
        assert_eq!(pick(&sessions[..2], 501), Some(88));
        assert_eq!(pick(&[(None, Some(66))], 501), Some(66));
        assert_eq!(pick(&[(Some(501), None)], 501), None);
        assert_eq!(pick(&[], 501), None);
    }

    /// This Mac's console sessions read, each with its user.
    #[test]
    #[cfg(target_os = "macos")]
    fn the_console_sessions_are_read() {
        let sessions = mac::sessions().expect("no console users");
        assert!(
            sessions.iter().all(|(user, _)| user.is_some()),
            "{sessions:?}"
        );
    }

    /// An app is named as its bundle names itself.
    #[test]
    #[cfg(target_os = "macos")]
    fn an_app_is_named_as_its_bundle_says() {
        let terminal = Path::new("/System/Applications/Utilities/Terminal.app");
        assert_eq!(mac::bundle_name(terminal).as_deref(), Some("Terminal"));
        assert_eq!(mac::bundle_name(Path::new("/nonexistent.app")), None);
    }

    /// Holding secure input, as a password field does, a holder is found,
    /// and once let go, none. Which: the window server names the app in
    /// front, not a test in the background (seen 2026-12-08). Ignored:
    /// while it runs, under a second, every other app's key taps go blind,
    /// the user's callbox's included.
    #[test]
    #[ignore]
    #[cfg(target_os = "macos")]
    fn secure_input_held_here_is_found_held() {
        #[link(name = "Carbon", kind = "framework")]
        unsafe extern "C" {
            fn EnableSecureEventInput() -> i32;
            fn DisableSecureEventInput() -> i32;
        }
        // SAFETY: both take nothing; the enable is matched by a disable.
        unsafe { EnableSecureEventInput() };
        std::thread::sleep(Duration::from_millis(100));
        let held = (mac::enabled(), mac::holder());
        unsafe { DisableSecureEventInput() };
        assert!(held.0 && held.1.is_some(), "{held:?}");
        assert!(!mac::enabled() && mac::holder().is_none());
    }
}
