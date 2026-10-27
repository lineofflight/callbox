#!/bin/sh
# Check the code, build Voice.app and Voice Menu Bar.app signed with the
# Developer ID, have Apple notarise them, staple the tickets and zip both
# for a GitHub release, and render the Homebrew cask for the tap. Apple
# Silicon macOS only.
#
# Usage: scripts/release.sh <version> [--dry-run | --no-wait | --publish]
#
#   --dry-run   signs with whichever identity scripts/bundle.sh finds and
#               skips notarising and stapling. Produces
#               dist/Voice-<version>-macos-arm64.zip, its .sha256 and
#               dist/voice.rb, touching nothing outside dist/ and target/,
#               and never GitHub. Safe to run any time.
#   --no-wait   submits to Apple and stops there, printing how to finish
#               once Apple accepts it.
#   --publish   also tags, pushes the tag, and creates the GitHub release.
#               Not run by an agent; a human runs this by hand once the
#               zip and the cask have been reviewed.
#
# Requires, for a real (non---dry-run) release:
#   - a Developer ID Application identity in Keychain: VOICE_SIGN_IDENTITY,
#     else the first there is (see scripts/bundle.sh).
#   - Apple reached with the notarytool profile VOICE_NOTARY_PROFILE, by
#     default `lineofflight` (see `xcrun notarytool store-credentials`),
#     or, for CI or a locked screen, which hides that profile, with an
#     App Store Connect key: NOTARY_KEY (the .p8 file), NOTARY_KEY_ID and
#     NOTARY_ISSUER.
#   - `gh auth login`, for --publish.
#
# VOICE_RELEASE_SKIP_CHANGELOG_CHECK=1 skips the CHANGELOG.md check.
set -eu

usage() {
	echo "usage: $0 <version> [--dry-run | --no-wait | --publish]" >&2
	exit 1
}

step() {
	printf '\n==> %s\n' "$1"
}

version=""
mode=""
for arg in "$@"; do
	case "$arg" in
	--dry-run | --no-wait | --publish)
		if [ -n "$mode" ]; then
			echo "release: --dry-run, --no-wait and --publish are mutually exclusive" >&2
			exit 1
		fi
		mode="$arg"
		;;
	-*)
		usage
		;;
	*)
		if [ -n "$version" ]; then
			usage
		fi
		version="$arg"
		;;
	esac
done
[ -n "$version" ] || usage

cd "$(dirname "$0")/.."

if [ "$(uname -s)" != "Darwin" ] || [ "$(uname -m)" != "arm64" ]; then
	echo "release: run this on Apple Silicon macOS" >&2
	exit 1
fi

dist="dist"
# The two apps, and nothing else, so the zip holds them at its root.
apps="$dist/apps"
app="$apps/Voice.app"
menubar="$apps/Voice Menu Bar.app"
zip="$dist/Voice-$version-macos-arm64.zip"

step "Checking release prerequisites for $version"

if [ -n "$(git status --porcelain)" ]; then
	echo "release: working tree is not clean" >&2
	exit 1
fi

cargo_version=$(awk -F'"' '
	/^\[workspace\.package\]/ { in_package = 1; next }
	/^\[/ { in_package = 0 }
	in_package && /^version[[:space:]]*=/ { print $2; exit }
' Cargo.toml)
if [ "$cargo_version" != "$version" ]; then
	echo "release: Cargo.toml is at $cargo_version, not $version" >&2
	exit 1
fi

# Each bundle's versions, which Finder and macOS show.
for plist in macos/Info.plist macos/menubar/Info.plist; do
	for key in CFBundleShortVersionString CFBundleVersion; do
		plist_version=$(plutil -extract "$key" raw "$plist")
		if [ "$plist_version" != "$version" ]; then
			echo "release: $plist's $key is $plist_version, not $version" >&2
			exit 1
		fi
	done
done

if ! command -v cargo-about >/dev/null 2>&1; then
	echo "release: cargo-about is needed for the notices; install it with:" >&2
	echo "    cargo install cargo-about --locked --features cli" >&2
	exit 1
fi

if [ "${VOICE_RELEASE_SKIP_CHANGELOG_CHECK:-0}" != "1" ]; then
	if [ ! -f CHANGELOG.md ] || ! grep -qF "## $version" CHANGELOG.md; then
		echo "release: CHANGELOG.md has no '## $version' entry" >&2
		exit 1
	fi
fi

step "cargo fmt --all --check"
cargo fmt --all --check

step "cargo clippy --workspace --all-targets -- -D warnings"
cargo clippy --workspace --all-targets -- -D warnings

step "cargo test --workspace"
cargo test --workspace

step "cargo build --release"
cargo build --release

version_output=$(target/release/voice --version)
case "$version_output" in
*"$version"*) ;;
*)
	echo "release: built binary reports '$version_output', expected $version" >&2
	exit 1
	;;
esac

step "Bundling and signing"

rm -rf "$dist"
mkdir -p "$apps"
# Into the app's Resources, by scripts/bundle.sh, before it signs.
sh scripts/notices.sh "$apps/THIRD_PARTY_NOTICES.md"
if [ "$mode" = --dry-run ]; then
	scripts/bundle.sh "$apps"
else
	scripts/bundle.sh "$apps" --require-timestamp
	if [ "$(cat "$apps/.signed-by")" = "-" ]; then
		echo "release: no Developer ID Application identity to sign with" >&2
		exit 1
	fi
fi
mv "$apps/.signed-by" "$dist/.signed-by"
codesign --display --verbose=2 "$app"
codesign --display --verbose=2 "$menubar"
ditto -c -k --sequesterRsrc "$apps" "$zip"

if [ "$mode" = --dry-run ]; then
	step "Skipping notarisation (--dry-run)"
else
	step "Notarising"
	if [ -n "${NOTARY_KEY:-}" ]; then
		set -- --key "$NOTARY_KEY" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER"
	else
		set -- --keychain-profile "${VOICE_NOTARY_PROFILE:-lineofflight}"
	fi

	if [ "$mode" = --no-wait ]; then
		xcrun notarytool submit "$zip" "$@"
		echo "when Apple accepts it: xcrun stapler staple $app and \"$menubar\", zip them again with ditto -c -k --sequesterRsrc $apps $zip,"
		echo "and fill in packaging/homebrew/voice.rb with its shasum -a 256"
		exit 0
	fi

	notarize_log="$dist/notarytool.json"
	if ! xcrun notarytool submit "$zip" "$@" --wait --output-format json >"$notarize_log"; then
		echo "release: notarytool submit failed" >&2
		cat "$notarize_log" >&2 2>/dev/null || true
		exit 1
	fi

	notarize_status=$(sed -n 's/.*"status" *: *"\([^"]*\)".*/\1/p' "$notarize_log" | head -n1)
	if [ "$notarize_status" != "Accepted" ]; then
		submission_id=$(sed -n 's/.*"id" *: *"\([^"]*\)".*/\1/p' "$notarize_log" | head -n1)
		echo "release: notarisation status was '$notarize_status'" >&2
		if [ -n "$submission_id" ]; then
			log_path="$dist/notarytool-log.json"
			xcrun notarytool log "$submission_id" "$@" "$log_path" 2>/dev/null || true
			echo "release: log saved to $log_path" >&2
			echo "release: or see https://appstoreconnect.apple.com/notary/submissions/$submission_id" >&2
		fi
		exit 1
	fi

	step "Stapling"
	xcrun stapler staple "$app"
	xcrun stapler staple "$menubar"
	rm "$zip"
	ditto -c -k --sequesterRsrc "$apps" "$zip"
	spctl -a -vv -t exec "$app"
	spctl -a -vv -t exec "$menubar"
fi

checksum_file="$zip.sha256"
(cd "$dist" && shasum -a 256 "${zip##*/}" >"${checksum_file##*/}")
sha256=$(awk '{print $1}' "$checksum_file")
echo "Wrote $zip"
echo "Wrote $checksum_file"

step "Rendering the Homebrew cask"

# The template's opening comment is for this repo, not the tap.
cask="$dist/voice.rb"
sed -e '/^#/d' -e "s/@@VERSION@@/$version/" -e "s/@@SHA256@@/$sha256/" \
	packaging/homebrew/voice.rb >"$cask"
echo "Wrote $cask"

if [ "$mode" = --publish ]; then
	step "Publishing v$version"

	changelog_notes=$(awk -v heading="## $version" '
		$0 == heading { found = 1; next }
		found && /^## / { exit }
		found { print }
	' CHANGELOG.md)
	notes_file="$dist/release-notes.md"
	printf '%s\n' "$changelog_notes" >"$notes_file"

	git tag "v$version"
	git push origin "v$version"
	gh release create "v$version" "$zip" "$checksum_file" \
		--title "v$version" --notes-file "$notes_file"

	cat <<EOT

Release published. Now copy the cask into the tap and push it:
  cp $cask ../homebrew-tap/Casks/voice.rb
  cd ../homebrew-tap
  git add Casks/voice.rb
  git commit -m "voice $version"
  git push
EOT
else
	step "Done"
	echo "Review $zip and $cask."
	if [ -z "$mode" ]; then
		echo "Run again with --publish to tag, push and create the GitHub release."
	fi
fi
