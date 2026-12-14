//! The speakers turned down while dictating, so an agent speaking aloud,
//! or music, neither talks over you nor reaches the microphone.

/// What runs once the speakers are back up.
pub type Then = Box<dyn FnOnce() + Send>;

/// The speakers turned down for a dictation. `raise` turns them back up;
/// dropping it does so at once.
pub struct Lowered(Option<Box<dyn FnOnce(Option<Then>) + Send>>);

impl Lowered {
    /// Nothing was turned down.
    pub fn none() -> Lowered {
        Lowered(None)
    }

    /// `restore` turns the speakers back up: given what follows, in its own
    /// time and then that; given nothing, at once.
    pub fn new(restore: impl FnOnce(Option<Then>) + Send + 'static) -> Lowered {
        Lowered(Some(Box::new(restore)))
    }

    /// Turn the speakers back up, then run `then`.
    pub fn raise(mut self, then: impl FnOnce() + Send + 'static) {
        match self.0.take() {
            Some(restore) => restore(Some(Box::new(then))),
            None => then(),
        }
    }
}

impl Drop for Lowered {
    fn drop(&mut self) {
        if let Some(restore) = self.0.take() {
            restore(None);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) use mac::RAISING;
#[cfg(target_os = "macos")]
pub use mac::{headphones, lower, settle};

/// A four-character code, as Core Audio's constants are.
#[cfg(any(target_os = "macos", test))]
pub(super) const fn code(c: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*c)
}

/// Whether an output, by how it is connected and, built in, by its data
/// source, is in your ears: Bluetooth (AirPods), or the headphone jack.
/// A USB or HDMI output may be speakers, so it counts as them.
#[cfg(any(target_os = "macos", test))]
fn in_ears(transport: u32, source: Option<u32>) -> bool {
    const BLUETOOTH: u32 = code(b"blue");
    const BLUETOOTH_LE: u32 = code(b"blea");
    const BUILT_IN: u32 = code(b"bltn");
    const HEADPHONES: u32 = code(b"hdpn");
    match transport {
        BLUETOOTH | BLUETOOTH_LE => true,
        BUILT_IN => source == Some(HEADPHONES),
        _ => false,
    }
}

/// Elsewhere, speakers are assumed.
#[cfg(not(target_os = "macos"))]
pub fn headphones() -> bool {
    false
}

/// Elsewhere the speakers are left alone, for now.
#[cfg(not(target_os = "macos"))]
pub fn lower(_to: f32) -> Lowered {
    Lowered::none()
}

/// Nothing comes back up where nothing went down.
#[cfg(not(target_os = "macos"))]
pub fn settle() {}

/// Core Audio's properties, which the microphone's voice detection reads
/// too.
#[cfg(target_os = "macos")]
pub(super) mod mac {
    use super::{Lowered, code, in_ears};
    use std::ffi::c_void;
    use std::ptr::null;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::Duration;

    #[repr(C)]
    pub(in crate::audio) struct Address {
        pub(in crate::audio) selector: u32,
        pub(in crate::audio) scope: u32,
        pub(in crate::audio) element: u32,
    }

    /// kAudioObjectSystemObject.
    pub(in crate::audio) const SYSTEM: u32 = 1;
    const DEFAULT_OUTPUT: Address = Address {
        selector: code(b"dOut"),
        scope: code(b"glob"),
        element: 0,
    };
    /// How the device is connected.
    const TRANSPORT: Address = Address {
        selector: code(b"tran"),
        scope: code(b"glob"),
        element: 0,
    };
    /// Where a built-in output plays: speakers or the headphone jack.
    const SOURCE: Address = Address {
        selector: code(b"ssrc"),
        scope: code(b"outp"),
        element: 0,
    };
    /// The volume the menu bar sets, on a device with one volume or one a
    /// channel.
    const VOLUME: Address = Address {
        selector: code(b"vmvc"),
        scope: code(b"outp"),
        element: 0,
    };

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyData(
            id: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
            data: *mut c_void,
        ) -> i32;
        fn AudioObjectSetPropertyData(
            id: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: u32,
            data: *const c_void,
        ) -> i32;
    }

    /// The property at `address` of object `id`, a `T`.
    pub(in crate::audio) fn get<T: Default>(id: u32, address: &Address) -> Option<T> {
        let mut value = T::default();
        let mut size = size_of::<T>() as u32;
        // SAFETY: `value` is a `T` and `size` says how big it is.
        let status = unsafe {
            AudioObjectGetPropertyData(id, address, 0, null(), &mut size, (&raw mut value).cast())
        };
        (status == 0).then_some(value)
    }

    /// Set the property at `address` of object `id`, a `T`: whether it
    /// took.
    pub(in crate::audio) fn set<T>(id: u32, address: &Address, value: &T) -> bool {
        let size = size_of::<T>() as u32;
        // SAFETY: `value` is a `T` and `size` says how big it is.
        let status = unsafe {
            AudioObjectSetPropertyData(id, address, 0, null(), size, (&raw const *value).cast())
        };
        status == 0
    }

    fn set_volume(device: u32, volume: f32) -> bool {
        set(device, &VOLUME, &volume)
    }

    /// The default output is in your ears (`in_ears`).
    pub fn headphones() -> bool {
        let Some(device) = get::<u32>(SYSTEM, &DEFAULT_OUTPUT).filter(|&d| d != 0) else {
            return false;
        };
        get::<u32>(device, &TRANSPORT)
            .is_some_and(|transport| in_ears(transport, get::<u32>(device, &SOURCE)))
    }

    /// How long the volume takes to go down or up, in as many steps.
    pub(super) const FADE: Duration = Duration::from_millis(100);
    const STEPS: u32 = 10;

    /// The volume coming back up, waited for before it goes down again, so
    /// a dictation started meanwhile finds it where it was, and before
    /// listen turns off, so callbox ending does not leave it halfway.
    pub(crate) static RAISING: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

    /// Step the volume from `from` to `to` over `FADE`, unless `stop`.
    fn fade(device: u32, from: f32, to: f32, stop: &AtomicBool) {
        for step in 1..=STEPS {
            std::thread::sleep(FADE / STEPS);
            if stop.load(Ordering::SeqCst) {
                return;
            }
            set_volume(device, from + (to - from) * step as f32 / STEPS as f32);
        }
    }

    /// Wait for the volume to come back up, if it is, holding the lock
    /// meanwhile, so no other caller returns before it is up either.
    pub fn settle() {
        let mut raising = RAISING.lock().unwrap();
        if let Some(raising) = raising.take() {
            let _ = raising.join();
        }
    }

    /// Fade the default output down to `to` of its volume, 0 to 1. A
    /// device with no volume, as some HDMI and USB outputs, is left alone.
    pub fn lower(to: f32) -> Lowered {
        settle();
        let Some(device) = get::<u32>(SYSTEM, &DEFAULT_OUTPUT).filter(|&d| d != 0) else {
            return Lowered::none();
        };
        let Some(was) = get::<f32>(device, &VOLUME) else {
            return Lowered::none();
        };
        let low = was * to;
        if low >= was {
            return Lowered::none();
        }
        let stop = Arc::new(AtomicBool::new(false));
        let down = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                fade(device, was, low, &stop);
                // As the device has it: it may round to its own steps.
                get::<f32>(device, &VOLUME)
            })
        };
        Lowered::new(move |then| {
            // From wherever the fade down had got to.
            stop.store(true, Ordering::SeqCst);
            let left = down.join().ok().flatten();
            let now = get::<f32>(device, &VOLUME);
            // Changed meanwhile, the volume is yours to keep.
            let ours = match (left, now) {
                (Some(left), Some(now)) if (now - left).abs() < 0.01 => Some(now),
                _ => None,
            };
            let Some(then) = then else {
                if ours.is_some() {
                    set_volume(device, was);
                }
                return;
            };
            let raising = std::thread::spawn(move || {
                if let Some(now) = ours {
                    fade(device, now, was, &AtomicBool::new(false));
                }
                then();
            });
            *RAISING.lock().unwrap() = Some(raising);
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        #[ignore = "turns this Mac's volume down for a moment"]
        fn the_volume_fades_down_and_comes_back() {
            let device = get::<u32>(SYSTEM, &DEFAULT_OUTPUT).unwrap();
            let volume = || get::<f32>(device, &VOLUME).unwrap();
            let was = volume();
            assert!(was > 0.2, "turn the volume up to test this");
            let lowered = lower(0.1);
            std::thread::sleep(FADE / 2);
            let halfway = volume();
            std::thread::sleep(FADE);
            let low = volume();
            drop(lowered);
            let back = volume();
            assert!(
                halfway < was - 0.01 && halfway > was * 0.1 + 0.01,
                "{was} was {halfway} halfway"
            );
            assert!((low - was * 0.1).abs() < 0.05, "{was} went to {low}");
            assert!((back - was).abs() < 0.01, "{was} came back as {back}");
        }

        #[test]
        #[ignore = "turns this Mac's volume down for a moment"]
        fn raised_the_volume_fades_up_before_what_follows() {
            let device = get::<u32>(SYSTEM, &DEFAULT_OUTPUT).unwrap();
            let volume = move || get::<f32>(device, &VOLUME).unwrap();
            let was = volume();
            assert!(was > 0.2, "turn the volume up to test this");
            let lowered = lower(0.1);
            std::thread::sleep(FADE * 2);
            let (tx, rx) = std::sync::mpsc::channel();
            lowered.raise(move || tx.send(volume()).unwrap());
            std::thread::sleep(FADE / 2);
            let halfway = volume();
            let then = rx.recv_timeout(Duration::from_secs(1)).unwrap();
            assert!(
                halfway > was * 0.1 + 0.01 && halfway < was - 0.01,
                "{was} was {halfway} halfway up"
            );
            assert!((then - was).abs() < 0.01, "{was} was {then} after");
        }

        #[test]
        #[ignore = "turns this Mac's volume down for a moment"]
        fn lowered_again_while_coming_up_it_ends_where_it_was() {
            let device = get::<u32>(SYSTEM, &DEFAULT_OUTPUT).unwrap();
            let was = get::<f32>(device, &VOLUME).unwrap();
            let lowered = lower(0.1);
            std::thread::sleep(FADE * 2);
            lowered.raise(|| {});
            let again = lower(0.1);
            std::thread::sleep(FADE * 2);
            drop(again);
            let back = get::<f32>(device, &VOLUME).unwrap();
            assert!((back - was).abs() < 0.01, "{was} came back as {back}");
        }

        #[test]
        #[ignore = "turns this Mac's volume down for a moment"]
        fn stopped_mid_fade_the_volume_comes_back() {
            let device = get::<u32>(SYSTEM, &DEFAULT_OUTPUT).unwrap();
            let was = get::<f32>(device, &VOLUME).unwrap();
            let lowered = lower(0.1);
            std::thread::sleep(FADE / 3);
            drop(lowered);
            let back = get::<f32>(device, &VOLUME).unwrap();
            assert!((back - was).abs() < 0.01, "{was} came back as {back}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bluetooth_and_the_headphone_jack_are_in_your_ears() {
        assert!(in_ears(code(b"blue"), None));
        assert!(in_ears(code(b"blea"), None));
        assert!(in_ears(code(b"bltn"), Some(code(b"hdpn"))));
        assert!(
            !in_ears(code(b"bltn"), Some(code(b"ispk"))),
            "built-in speakers"
        );
        assert!(!in_ears(code(b"bltn"), None));
        assert!(
            !in_ears(code(b"usb "), None),
            "a USB output may be speakers"
        );
        assert!(!in_ears(code(b"hdmi"), None));
    }
}
