#!/bin/sh
# Write the full third-party notices a release ships: THIRD_PARTY_NOTICES.md
# as written by hand, with its closing Rust crates paragraph replaced by
# every crate linked into the binary and its licence text, generated from
# Cargo.lock by cargo-about with about.hbs and about.toml, over the
# workspace.
#
# Usage: scripts/notices.sh [out]    (default: target/THIRD_PARTY_NOTICES.md)
#
# cargo-about's binary is gated behind its own "cli" feature; a plain
# `cargo install cargo-about --locked` builds the crate but installs no
# binary.
set -eu
cd "$(dirname "$0")/.."
out=${1:-target/THIRD_PARTY_NOTICES.md}

if ! command -v cargo-about >/dev/null 2>&1; then
	echo "cargo-about not found; install it with:" >&2
	echo "    cargo install cargo-about --locked --features cli" >&2
	exit 1
fi

crates=$(mktemp "${TMPDIR:-/tmp}/callbox-crates.XXXXXX")
trap 'rm -f "$crates"' EXIT
cargo about generate about.hbs -o "$crates"

mkdir -p "$(dirname "$out")"
{
	awk '/^## Rust crates$/ { exit } { print }' THIRD_PARTY_NOTICES.md
	tr -d '\r' <"$crates"
} >"$out"
echo "Wrote $out"
