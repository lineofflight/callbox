#!/bin/sh
# On a Mac: wrap target/release/callbox in Callbox.app inside the directory
# given, and the menu bar, built here with swift, in "Callbox Menu Bar.app"
# beside it; sign both under the hardened runtime, Callbox.app with the
# microphone entitlement, the menu bar with none, since it needs no grant.
# Used by install.sh and release.sh.
#   scripts/bundle.sh <directory> [--require-timestamp]
#
# The identity is CALLBOX_SIGN_IDENTITY (from the environment or .env),
# else the first Developer ID Application in the keychain, else ad hoc.
# Resources holds the icon, the licences and, when release.sh has written
# it into the directory, THIRD_PARTY_NOTICES.md, all under the signature.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
out=$1
strict=${2:-}
if [ -z "${CALLBOX_SIGN_IDENTITY:-}" ] && [ -f "$root/.env" ]; then
	# shellcheck disable=SC1091
	. "$root/.env"
fi
identity=${CALLBOX_SIGN_IDENTITY:-$(security find-identity -v -p codesigning |
	sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -1)}
if [ -z "$identity" ]; then
	echo "bundle: no Developer ID in the keychain; signing ad hoc, so macOS will ask for permissions again" >&2
	identity=-
fi
# sign <bundle> [codesign options]: under the hardened runtime, with a
# timestamp, which needs Apple's server: an offline install goes
# without, a release cannot.
sign() {
	bundle=$1
	shift
	if [ "$strict" = --require-timestamp ]; then
		codesign --force --options runtime --timestamp "$@" --sign "$identity" "$bundle"
	else
		codesign --force --options runtime --timestamp "$@" --sign "$identity" "$bundle" ||
			codesign --force --options runtime "$@" --sign "$identity" "$bundle"
	fi
	codesign --verify --strict "$bundle"
}

app="$out/Callbox.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$root/target/release/callbox" "$app/Contents/MacOS/callbox"
cp "$root/macos/Info.plist" "$app/Contents/Info.plist"
mkdir -p "$app/Contents/Resources"
cp "$root/macos/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
# callbox's licence and the others the notices point to. Not README.md, as
# PSST's tarball had: nobody reads one inside an app bundle.
cp "$root/LICENSE" "$app/Contents/Resources/LICENSE"
cp -R "$root/licenses" "$app/Contents/Resources/licenses"
# Into both apps: the menu bar carries a function ported from OpenWhisperer.
if [ -f "$out/THIRD_PARTY_NOTICES.md" ]; then
	cp "$out/THIRD_PARTY_NOTICES.md" "$app/Contents/Resources/THIRD_PARTY_NOTICES.md"
fi
sign "$app" --entitlements "$root/macos/callbox.entitlements"

# The menu bar: a Swift package, quick to build, so it is built here
# rather than by each caller as callbox is.
menubar="$out/Callbox Menu Bar.app"
rm -rf "$menubar"
(cd "$root/macos/menubar" && swift build -c release --quiet)
built=$(cd "$root/macos/menubar" && swift build -c release --show-bin-path)
mkdir -p "$menubar/Contents/MacOS" "$menubar/Contents/Resources"
cp "$built/CallboxMenuBar" "$menubar/Contents/MacOS/CallboxMenuBar"
cp "$root/macos/menubar/Info.plist" "$menubar/Contents/Info.plist"
cp "$root/macos/AppIcon.icns" "$menubar/Contents/Resources/AppIcon.icns"
cp "$root/LICENSE" "$menubar/Contents/Resources/LICENSE"
if [ -f "$out/THIRD_PARTY_NOTICES.md" ]; then
	mv "$out/THIRD_PARTY_NOTICES.md" "$menubar/Contents/Resources/THIRD_PARTY_NOTICES.md"
fi
sign "$menubar"

echo "$identity" >"$out/.signed-by"
