//! Windows: a low-level keyboard hook on its own thread, which runs the
//! message loop Windows calls the hook through. The hook only steps
//! `decide` and sends: Windows lets a key pass after 300 ms of waiting and
//! drops a hook that is often slow.

use super::KeyEvent;
use super::decide_windows::{Held, State, VK_ESCAPE, decide, virtual_key};
use crate::config::Key;
use anyhow::{Result, anyhow};
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::Instant;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLKHF_UP, MSG,
    PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_QUIT,
};

/// A key nothing uses, pressed to tell Windows that the Win or Alt it
/// sees come up was not alone.
const MASK: u16 = 0xE8;
/// Scancodes with this bit are keys Windows makes up, such as the Ctrl
/// ahead of an AltGr.
const FAKE: u32 = 0x200;

struct Context {
    watched: u32,
    state: State,
    recording: Arc<AtomicBool>,
    tx: Sender<(KeyEvent, Instant)>,
}

thread_local! {
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

/// Keeps the hook; dropping it ends its thread.
pub struct Hook {
    thread: u32,
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: posting to a thread id that may be gone just fails.
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
    }
}

pub fn listen(
    key: Key,
    recording: Arc<AtomicBool>,
    tx: Sender<(KeyEvent, Instant)>,
) -> Result<Hook> {
    if key == Key::Fn {
        tracing::warn!("Windows cannot see the Fn key; using Right Ctrl instead");
    }
    let watched = virtual_key(key);
    let (ready, started) = channel();
    std::thread::Builder::new()
        .name("listen-keys".into())
        .spawn(move || {
            CONTEXT.with(|c| {
                *c.borrow_mut() = Some(Context {
                    watched,
                    state: State::default(),
                    recording,
                    tx,
                });
            });
            // SAFETY: the hook procedure is a plain function and the loop
            // below is what Windows calls it through.
            unsafe {
                let hook = SetWindowsHookExW(
                    WH_KEYBOARD_LL,
                    Some(hook_proc),
                    GetModuleHandleW(std::ptr::null()),
                    0,
                );
                if hook.is_null() {
                    let _ = ready.send(Err(anyhow!("cannot install the keyboard hook")));
                    return;
                }
                let _ = ready.send(Ok(GetCurrentThreadId()));
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
                UnhookWindowsHookEx(hook);
            }
        })?;
    let thread = started
        .recv()
        .map_err(|_| anyhow!("the key thread stopped"))??;
    Ok(Hook { thread })
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points at a KBDLLHOOKSTRUCT.
        let event = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        // Our own typing is injected, and must not cancel the dictation;
        // nor do keys Windows makes up.
        let ours = event.flags & LLKHF_INJECTED != 0 || event.scanCode & FAKE != 0;
        if !ours {
            let up = event.flags & LLKHF_UP != 0;
            let verdict = CONTEXT.with(|c| {
                let mut c = c.borrow_mut();
                let c = c.as_mut()?;
                let recording = c.recording.load(Ordering::Acquire);
                let held = Held {
                    key: physically_down(c.watched),
                    esc: physically_down(VK_ESCAPE),
                };
                let verdict = decide(c.watched, &mut c.state, recording, event.vkCode, up, held);
                if let Some(send) = verdict.send {
                    let _ = c.tx.send((send, Instant::now()));
                }
                Some(verdict)
            });
            if let Some(verdict) = verdict {
                if verdict.mask {
                    mask();
                }
                if verdict.swallow {
                    return 1;
                }
            }
        }
    }
    // SAFETY: passing the hook's own arguments on.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// Whether Windows says `vk` is held, as of before the event in hand.
fn physically_down(vk: u32) -> bool {
    // SAFETY: only reads the keyboard state.
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

fn mask() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: MASK,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [key(0), key(KEYEVENTF_KEYUP)];
    // SAFETY: two initialised inputs of the size given.
    unsafe {
        SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}
