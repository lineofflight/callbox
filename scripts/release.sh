#!/bin/sh
# Check the code, build Woofer.app signed with the Developer ID, have
# Apple notarise it, staple the ticket and zip it for a GitHub release,
# and render the Homebrew cask for the tap and the appcast Sparkle reads.
# Apple Silicon macOS only.
#
# Usage: scripts/release.sh <version> [--dry-run | --no-wait | --publish]
#
#   --dry-run   signs with whichever identity scripts/bundle.sh finds and
#               skips notarising and stapling. Produces
#               dist/Woofer-<version>-macos-arm64.zip, its .sha256,
#               dist/appcast.xml, with a placeholder for its signature
#               when there is no key to sign with, and dist/woofer.rb,
#               touching nothing outside dist/ and target/, and never
#               GitHub. Safe to run any time.
#   --no-wait   submits to Apple and stops there, printing how to finish
#               once Apple accepts it.
#   --publish   also tags, pushes the tag, and creates the GitHub release.
#               Not run by an agent; a human runs this by hand once the
#               zip and the cask have been reviewed.
#
# Requires, for a real (non---dry-run) release:
#   - a Developer ID Application identity in Keychain: WOOFER_SIGN_IDENTITY,
#     else the first there is (see scripts/bundle.sh).
#   - Apple reached with the notarytool profile WOOFER_NOTARY_PROFILE, by
#     default `lineofflight` (see `xcrun notarytool store-credentials`),
#     or, for CI or a locked screen, which hides that profile, with an
#     App Store Connect key: NOTARY_KEY (the .p8 file), NOTARY_KEY_ID and
#     NOTARY_ISSUER.
#   - Sparkle's EdDSA key, SUPublicEDKey in macos/Info.plist and its
#     private half in Keychain or SPARKLE_EDDSA_KEY (see Releasing in
#     AGENTS.md and scripts/sign-update.sh).
#   - `gh auth login`, for --publish.
#
# WOOFER_RELEASE_SKIP_CHANGELOG_CHECK=1 skips the CHANGELOG.md check.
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
# The app, and nothing else, so the zip holds it at its root.
apps="$dist/apps"
app="$apps/Woofer.app"
zip="$dist/Woofer-$version-macos-arm64.zip"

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

# The bundle's versions, which Finder and macOS show.
for key in CFBundleShortVersionString CFBundleVersion; do
	plist_version=$(plutil -extract "$key" raw macos/Info.plist)
	if [ "$plist_version" != "$version" ]; then
		echo "release: macos/Info.plist's $key is $plist_version, not $version" >&2
		exit 1
	fi
done

if ! command -v cargo-about >/dev/null 2>&1; then
	echo "release: cargo-about is needed for the notices; install it with:" >&2
	echo "    cargo install cargo-about --locked --features cli" >&2
	exit 1
fi

if [ "${WOOFER_RELEASE_SKIP_CHANGELOG_CHECK:-0}" != "1" ]; then
	if [ ! -f CHANGELOG.md ] || ! grep -qF "## $version" CHANGELOG.md; then
		echo "release: CHANGELOG.md has no '## $version' entry" >&2
		exit 1
	fi
fi

# Any file will do to see, before the long part, that the key is there.
if [ "$mode" != --dry-run ]; then
	scripts/sign-update.sh LICENSE >/dev/null
fi

step "cargo fmt --all --check"
cargo fmt --all --check

step "cargo clippy --workspace --all-targets -- -D warnings"
cargo clippy --workspace --all-targets -- -D warnings

step "cargo test --workspace"
cargo test --workspace

step "cargo build --release"
cargo build --release

version_output=$(target/release/woofer --version)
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
# What changed, for the GitHub release and the update alert.
notes_file="$dist/release-notes.md"
awk -v heading="## $version" '
	$0 == heading { found = 1; next }
	found && /^## / { exit }
	found && (NF || started) { started = 1; print }
' CHANGELOG.md >"$notes_file"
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
codesign --display --verbose=2 "$app/Contents/MacOS/woofer"
ditto -c -k "$apps" "$zip"

if [ "$mode" = --dry-run ]; then
	step "Skipping notarisation (--dry-run)"
else
	step "Notarising"
	if [ -n "${NOTARY_KEY:-}" ]; then
		set -- --key "$NOTARY_KEY" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER"
	else
		set -- --keychain-profile "${WOOFER_NOTARY_PROFILE:-lineofflight}"
	fi

	if [ "$mode" = --no-wait ]; then
		xcrun notarytool submit "$zip" "$@"
		echo "when Apple accepts it: xcrun stapler staple $app, zip it again with ditto -c -k $apps $zip,"
		echo "fill in packaging/homebrew/woofer.rb with its shasum -a 256, and make its appcast with"
		echo "scripts/appcast.sh $version $zip \"\$(scripts/sign-update.sh $zip)\" $notes_file >$dist/appcast.xml"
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
	rm "$zip"
	ditto -c -k "$apps" "$zip"
	spctl -a -vv -t exec "$app"
fi

checksum_file="$zip.sha256"
(cd "$dist" && shasum -a 256 "${zip##*/}" >"${checksum_file##*/}")
sha256=$(awk '{print $1}' "$checksum_file")
echo "Wrote $zip"
echo "Wrote $checksum_file"

step "Rendering the appcast"

# The zip as it ships, stapled, or Sparkle would refuse it.
appcast="$dist/appcast.xml"
if ! signature=$(scripts/sign-update.sh "$zip"); then
	[ "$mode" = --dry-run ] || exit 1
	signature="unsigned-dry-run"
	echo "No key to sign with, so $appcast has a placeholder: no app takes this update"
fi
scripts/appcast.sh "$version" "$zip" "$signature" "$notes_file" >"$appcast"
echo "Wrote $appcast"

step "Rendering the Homebrew cask"

# The template's opening comment is for this repo, not the tap.
cask="$dist/woofer.rb"
sed -e '/^#/d' -e "s/@@VERSION@@/$version/" -e "s/@@SHA256@@/$sha256/" \
	packaging/homebrew/woofer.rb >"$cask"
echo "Wrote $cask"

if [ "$mode" = --publish ]; then
	step "Publishing v$version"

	git tag "v$version"
	git push origin "v$version"
	gh release create "v$version" "$zip" "$checksum_file" "$appcast" \
		--title "v$version" --notes-file "$notes_file"

	cat <<EOT

Release published. Now copy the cask into the tap and push it:
  cp $cask ../homebrew-tap/Casks/woofer.rb
  cd ../homebrew-tap
  git add Casks/woofer.rb
  git commit -m "woofer $version"
  git push
EOT
else
	step "Done"
	echo "Review $zip, $appcast and $cask."
	if [ -z "$mode" ]; then
		echo "Run again with --publish to tag, push and create the GitHub release."
	fi
fi
