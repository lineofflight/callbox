#!/bin/sh
# On a Mac: type-checks voice for Windows, the code under `cfg(windows)`
# included. Run it from the repository's root. With no arguments it is
# what CI asks of Windows short of running anything: clippy on every
# target, warnings denied.
#   scripts/check-windows.sh                clippy --all-targets -- -D warnings
#   scripts/check-windows.sh check --lib    any other cargo subcommand, with its arguments
#
# What it proves: the Rust compiles for a Windows target and clippy is
# clean. What it does not: nothing is linked or run, and the target is
# x86_64-pc-windows-gnu, not the msvc targets voice is built for, so code
# under `target_env = "msvc"` or `target_arch = "aarch64"` goes unchecked.
#
# Needs, once:
#   rustup target add x86_64-pc-windows-gnu
#   brew install mingw-w64
# mingw-w64's gcc compiles ring, SQLite and, for the tests, aws-lc; its
# headers are what bindgen reads to write Whisper's bindings for Windows.
# libclang is whichever bindgen finds, Xcode's or Homebrew's.
#
# The first run takes a minute or two; after that, seconds. It builds
# into target/win-check, 1.6 GB, apart from the Mac's own build, so
# neither disturbs the other. Checkouts can share one such directory by
# setting VOICE_WIN_CHECK_DIR to it: cargo then makes them take turns.
set -eu
target=x86_64-pc-windows-gnu
sysroot=$(brew --prefix mingw-w64)/toolchain-x86_64
[ -d "$sysroot" ] || {
  echo "no mingw-w64 at $sysroot: brew install mingw-w64" >&2
  exit 1
}
[ $# -gt 0 ] || set -- clippy --all-targets -- -D warnings
subcommand=$1
shift
# DOCS_RS makes whisper-rs-sys skip building whisper.cpp, and ort-sys
# skip fetching ONNX Runtime, as they do on docs.rs: a type-check needs
# neither, and there is no ONNX Runtime for this target to fetch.
# Without the sysroot bindgen cannot read the headers, whisper-rs-sys
# falls back on bindings written for Linux, and the check stops at
# "attempt to compute `12_usize - 16_usize`". It does not look again
# once it has: `cargo clean -p whisper-rs-sys --target $target
# --target-dir <that directory>`, then run this again.
export DOCS_RS=1
export BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_gnu="--sysroot=$sysroot"
exec cargo "$subcommand" --target "$target" \
  --target-dir "${VOICE_WIN_CHECK_DIR:-target/win-check}" "$@"
