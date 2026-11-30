//! Prints the key events for a key: `cargo run -p listen --example key_probe -- right-command`.
//! Press Esc to see it swallowed while "recording" (it is always on here).

use listen::config::Key;
use listen::keys;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::channel;

fn main() -> anyhow::Result<()> {
    let name = std::env::args().nth(1).unwrap_or("right-command".into());
    let key: Key = toml::Value::String(name.clone()).try_into()?;
    let (tx, rx) = channel();
    let touched = Arc::new(AtomicU64::new(0));
    let _listener = keys::listen(key, Arc::new(AtomicBool::new(true)), touched, tx)?;
    eprintln!("watching {name}; Ctrl-C to stop");
    for (event, _) in rx {
        println!("{event:?}");
    }
    Ok(())
}
