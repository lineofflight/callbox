//! Links Clang's runtime on the Mac, as ort did before 2.0.0-rc.15. ONNX
//! Runtime's Core ML code and whisper's Metal code call
//! `__isPlatformVersionAtLeast`; rc.15 leaves it to std, whose copy thin
//! LTO drops, so a release build would not link. Without clang, which
//! say's C dependencies need anyway, the build stops here and says why.

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let out = Command::new("clang")
        .arg("--print-runtime-dir")
        .output()
        .unwrap_or_else(|e| panic!("run clang to find its runtime: {e}"));
    assert!(
        out.status.success(),
        "clang --print-runtime-dir failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    let dir = String::from_utf8_lossy(&out.stdout);
    let dir = dir.trim();
    // The directory is versioned, so a Command Line Tools update moves it.
    println!("cargo:rerun-if-changed={dir}");
    println!("cargo:rustc-link-search={dir}");
    println!("cargo:rustc-link-lib=clang_rt.osx");
}
