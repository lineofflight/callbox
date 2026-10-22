#!/bin/sh
# Build Voice.app signed with the Developer ID, have Apple notarise it,
# staple the ticket and zip it for a GitHub release, and render the
# Homebrew cask for the tap. Apple Silicon macOS only.
#
# Usage: scripts/release.sh <version> [--dry-run | --publish]
#
#   --dry-run   signs with whichever identity scripts/bundle.sh finds and
#               skips notarising and stapling. Produces
#               dist/Voice-<version>-macos-arm64.zip and dist/voice.rb,
#               touching nothing outside dist/ and target/, and never
#               GitHub. Safe to run any time.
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
	echo "usage: $0 <version> [--dry-run | --publish]" >&2
	exit 1
}

step() {
	printf '\n==> %s\n' "$1"
}

version=""
dry_run=0
publish=0
for arg in "$@"; do
	case "$arg" in
	--dry-run)
		dry_run=1
		;;
	--publish)
		publish=1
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
if [ "$dry_run" -eq 1 ] && [ "$publish" -eq 1 ]; then
	echo "release: --dry-run and --publish are mutually exclusive" >&2
	exit 1
fi

cd "$(dirname "$0")/.."

if [ "$(uname -s)" != "Darwin" ] || [ "$(uname -m)" != "arm64" ]; then
	echo "release: run this on Apple Silicon macOS" >&2
	exit 1
fi

dist="dist"
app="$dist/Voice.app"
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

# The bundle's version, which Finder and macOS show.
plist_version=$(plutil -extract CFBundleShortVersionString raw macos/Info.plist)
if [ "$plist_version" != "$version" ]; then
	echo "release: macos/Info.plist is at $plist_version, not $version" >&2
	exit 1
fi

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
mkdir -p "$dist"
# Into the app's Resources, by scripts/bundle.sh, before it signs.
sh scripts/notices.sh "$dist/THIRD_PARTY_NOTICES.md"
if [ "$dry_run" -eq 1 ]; then
	scripts/bundle.sh "$dist"
else
	scripts/bundle.sh "$dist" --require-timestamp
	if [ "$(cat "$dist/.signed-by")" = "-" ]; then
		echo "release: no Developer ID Application identity to sign with" >&2
		exit 1
	fi
fi
codesign --display --verbose=2 "$app"

if [ "$dry_run" -eq 1 ]; then
	step "Skipping notarisation (--dry-run)"
	ditto -c -k --keepParent "$app" "$zip"
else
	step "Notarising"
	if [ -n "${NOTARY_KEY:-}" ]; then
		set -- --key "$NOTARY_KEY" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER"
	else
		set -- --keychain-profile "${VOICE_NOTARY_PROFILE:-lineofflight}"
	fi
	ditto -c -k --keepParent "$app" "$zip"
	xcrun notarytool submit "$zip" "$@" --wait
	xcrun stapler staple "$app"
	rm "$zip"
	ditto -c -k --keepParent "$app" "$zip"
	spctl -a -vv -t exec "$app"
fi

sha256=$(shasum -a 256 "$zip" | awk '{print $1}')
echo "Wrote $zip"
echo "SHA-256 $sha256"

step "Rendering the Homebrew cask"

cask="$dist/voice.rb"
sed -e "s/@@VERSION@@/$version/" -e "s/@@SHA256@@/$sha256/" \
	packaging/homebrew/voice.rb >"$cask"
echo "Wrote $cask"

if [ "$publish" -eq 1 ]; then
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
	gh release create "v$version" "$zip" \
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
	if [ "$dry_run" -eq 0 ]; then
		echo "Run again with --publish to tag, push and create the GitHub release."
	fi
fi
