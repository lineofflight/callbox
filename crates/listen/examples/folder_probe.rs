//! Prints the folder the app in front works in, as a dictation starting
//! there would find it, and how long finding it took, once a second:
//! `cargo run -p listen --example folder_probe -- 10`. Switch between
//! apps meanwhile. It needs Accessibility, as dictation does, for the
//! terminal it runs in.
//!
//! With an app's executable after the count, it asks as if that app were
//! in front, which needs no Accessibility: `... -- 10
//! /Applications/Herdr.app/Contents/MacOS/Herdr` asks Herdr for its
//! focused terminal's folder.

use listen::focus::{self, Front};
use listen::output;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Whether a program may be run: Herdr's own, by its signature, as
/// dictation checks it.
#[cfg(target_os = "macos")]
fn trusted(program: &std::path::Path) -> bool {
    focus::signed::herdr(program)
}

/// Off the Mac nothing says whose a program is, so none is run.
#[cfg(not(target_os = "macos"))]
fn trusted(_: &std::path::Path) -> bool {
    false
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let times: usize = match args.next() {
        Some(times) => times.parse()?,
        None => 5,
    };
    let app = args.next().map(PathBuf::from);
    let keyboard = output::system()?;
    for i in 0..times {
        if i > 0 {
            std::thread::sleep(Duration::from_secs(1));
        }
        let started = Instant::now();
        let folder = match app.clone() {
            Some(app) => focus::within(focus::BUDGET, move || {
                let front = Front {
                    app,
                    document: None,
                };
                let home = common::paths::home();
                let deadline = started + focus::BUDGET;
                focus::folder(&front, &home, &trusted, deadline)
            }),
            None => keyboard.folder(),
        };
        let took = started.elapsed().as_secs_f64() * 1000.0;
        match folder {
            Some(folder) => println!("{took:.1} ms: {}", folder.display()),
            None => println!("{took:.1} ms: no folder"),
        }
    }
    Ok(())
}
