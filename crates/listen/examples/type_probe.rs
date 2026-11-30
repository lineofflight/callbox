//! Types its argument after 3 s: `cargo run -p listen --example type_probe -- "héllo 😀"`.
//! Focus a text field meanwhile.

use listen::output;
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let text = std::env::args().nth(1).unwrap_or("hello, world".into());
    let mut keyboard = output::system()?;
    eprintln!("typing in 3 s");
    std::thread::sleep(Duration::from_secs(3));
    eprintln!(
        "secure input: {}, front: {:?}",
        keyboard.secure(),
        keyboard.front()
    );
    keyboard.type_text(&text)
}
