use std::env;
use std::path::PathBuf;

/// Embed macos/Info.plist into the callbox binary so launchd's
/// Info.plist-less process still carries CFBundleIdentifier, LSUIElement
/// and the microphone prompt, and macOS gives the Accessibility and
/// Microphone grants to it rather than to a terminal: macOS knows the
/// binary by this section.
fn main() {
    // A build script that names nothing to watch is run again whenever
    // any file of the package changes, and callbox is then built again: off
    // the Mac, where this returns early, name itself.
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }

    // Read at run time, not baked in when the build script compiles, so a
    // build script shared across worktrees points at the right checkout.
    // The plist is the workspace's, two directories up from this crate.
    let dir = env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let plist = PathBuf::from(dir).join("../../macos/Info.plist");
    println!("cargo:rerun-if-changed={}", plist.display());
    println!(
        "cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}",
        plist.display()
    );
}
