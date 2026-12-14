//! Prints the key events for a key: `cargo run -p listen --example key_probe -- right-command`.
//! Press Esc to see it swallowed while "recording" (it is always on here).
//!
//! It also says when secure input lasts, and who holds it, as the key
//! would start no dictation then. With `--secure` it holds secure input
//! itself, as a password field does, until it quits: press the key, then
//! Esc or a letter, to see what the tap still gets. So does turning on
//! Secure Keyboard Entry in Terminal or iTerm2.

use listen::config::Key;
use listen::keys;
use listen::secure::{EVERY, Watch};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::channel;

#[cfg(target_os = "macos")]
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn EnableSecureEventInput() -> i32;
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let secure = args.iter().any(|arg| arg == "--secure");
    let name = args
        .iter()
        .find(|arg| !arg.starts_with("--"))
        .cloned()
        .unwrap_or("right-command".into());
    let key: Key = toml::Value::String(name.clone()).try_into()?;
    let (tx, rx) = channel();
    let touched = Arc::new(AtomicU64::new(0));
    let _listener = keys::listen(key, Arc::new(AtomicBool::new(true)), touched, tx)?;
    if secure {
        #[cfg(target_os = "macos")]
        // SAFETY: takes nothing; macOS lets it go as the process ends.
        unsafe {
            EnableSecureEventInput();
        }
        eprintln!("holding secure input; it lasts in 3 s");
    }
    let watch = Watch::start()?;
    let lasting = watch.secure();
    std::thread::spawn(move || {
        let mut told = None;
        loop {
            let held = lasting.lasting();
            if held != told {
                match &held {
                    Some(held) => eprintln!("secure input lasts: {}", held.words()),
                    None => eprintln!("secure input let go"),
                }
                told = held;
            }
            std::thread::sleep(EVERY);
        }
    });
    eprintln!("watching {name}; Ctrl-C to stop");
    for (event, _) in rx {
        println!("{event:?}");
    }
    drop(watch);
    Ok(())
}
