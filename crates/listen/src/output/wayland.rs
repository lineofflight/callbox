//! Wayland: callbox types through a virtual keyboard of its own, which sway
//! and Hyprland offer, made anew for each burst with a keymap of just that
//! burst's characters. Anew, since Hyprland tells an input method such as
//! fcitx5 a keyboard's keymap only as the keyboard changes: with one
//! keyboard mapping as it went, a character new to the burst never
//! reached the app. Wayland does not say which app is in front, so the
//! focus guard has nothing to compare here.

use super::hyprland::Hyprland;
use super::keymap::Keymap;
use anyhow::{Context, Result, anyhow, bail};
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, FromRawFd};
use std::time::Instant;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_keyboard::KeymapFormat;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;

pub struct Keyboard {
    queue: EventQueue<State>,
    state: State,
    seat: WlSeat,
    manager: ZwpVirtualKeyboardManagerV1,
    hyprland: Option<Hyprland>,
    /// Key events carry a time in ms; whence is the keyboard's to choose.
    born: Instant,
}

/// Nothing the compositor sends matters here.
struct State;

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

wayland_client::delegate_noop!(State: ignore WlSeat);
wayland_client::delegate_noop!(State: ZwpVirtualKeyboardManagerV1);
wayland_client::delegate_noop!(State: ZwpVirtualKeyboardV1);

impl Keyboard {
    pub fn new() -> Result<Keyboard> {
        let connection = Connection::connect_to_env().context("cannot type: no Wayland display")?;
        let (globals, queue) =
            registry_queue_init::<State>(&connection).context("cannot type: Wayland's registry")?;
        let qh = queue.handle();
        let seat = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| anyhow!("cannot type: no seat: {e}"))?;
        let manager = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| anyhow!("cannot type: the compositor offers no virtual keyboard: {e}"))?;
        Ok(Keyboard {
            queue,
            state: State,
            seat,
            manager,
            hyprland: Hyprland::here(),
            born: Instant::now(),
        })
    }
}

impl super::Output for Keyboard {
    fn front(&self) -> Option<i64> {
        None
    }

    fn secure(&self) -> bool {
        false
    }

    fn type_text(&mut self, text: &str) -> Result<()> {
        let keymap = Keymap::of(text);
        if keymap.is_empty() {
            return Ok(());
        }
        if let Some(hyprland) = &self.hyprland {
            hyprland.exempt();
        }
        let qh = self.queue.handle();
        let keyboard = self.manager.create_virtual_keyboard(&self.seat, &qh, ());
        let (file, size) = memfd(&keymap.xkb())?;
        keyboard.keymap(KeymapFormat::XkbV1 as u32, file.as_fd(), size);
        for code in keymap.keys(text) {
            let at = self.born.elapsed().as_millis() as u32;
            keyboard.key(at, code, 1);
            keyboard.key(at, code, 0);
        }
        keyboard.destroy();
        self.queue
            .roundtrip(&mut self.state)
            .map_err(|e| anyhow!("typing failed: {e}"))?;
        Ok(())
    }
}

/// The keymap in a file in memory, ended by a NUL as xkb reads it, and
/// its size with the NUL.
fn memfd(keymap: &str) -> Result<(File, u32)> {
    // SAFETY: a C string literal, and a flag; the fd returned is ours.
    let fd = unsafe { libc::memfd_create(c"callbox-keymap".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        bail!(
            "typing failed: no memory file for the keymap: {}",
            std::io::Error::last_os_error()
        );
    }
    // SAFETY: just made, and owned by nothing else.
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(keymap.as_bytes())?;
    file.write_all(&[0])?;
    Ok((file, keymap.len() as u32 + 1))
}
