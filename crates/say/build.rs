//! Links Clang's runtime on the Mac, as ort did before 2.0.0-rc.15. ONNX
//! Runtime's Core ML code and whisper's Metal code call
//! `__isPlatformVersionAtLeast`; rc.15 leaves it to std, whose copy thin
//! LTO drops, so a release build would not link.

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let Ok(out) = Command::new("clang").arg("--print-runtime-dir").output() else {
        return;
    };
    if out.status.success() {
        let dir = String::from_utf8_lossy(&out.stdout);
        println!("cargo:rustc-link-search={}", dir.trim());
        println!("cargo:rustc-link-lib=clang_rt.osx");
    }
}
