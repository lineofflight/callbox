#!/bin/sh
# On a Mac: wrap target/release/callbox and the menu bar, built here with
# swift, in one Callbox.app inside the directory given. The menu bar is
# its executable, what opening the app starts; callbox sits beside it,
# where launchd runs it. Both are signed under the hardened runtime as
# ht.lineofflig.callbox, the identifier macOS keeps the grants by:
# callbox first, with the microphone entitlement, then the app around
# it, whose menu bar needs none. Used by install.sh and release.sh.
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
# sign <code> [codesign options]: under the hardened runtime, with a
# timestamp, which needs Apple's server: an offline install goes
# without, a release cannot.
sign() {
	code=$1
	shift
	if [ "$strict" = --require-timestamp ]; then
		codesign --force --options runtime --timestamp "$@" --sign "$identity" "$code"
	else
		codesign --force --options runtime --timestamp "$@" --sign "$identity" "$code" ||
			codesign --force --options runtime "$@" --sign "$identity" "$code"
	fi
	codesign --verify --strict "$code"
}

# The menu bar: a Swift package, quick to build, so it is built here
# rather than by each caller as callbox is.
(cd "$root/macos/menubar" && swift build -c release --quiet)
built=$(cd "$root/macos/menubar" && swift build -c release --show-bin-path)

app="$out/Callbox.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$built/CallboxMenuBar" "$app/Contents/MacOS/CallboxMenuBar"
cp "$root/target/release/callbox" "$app/Contents/MacOS/callbox"
cp "$root/macos/Info.plist" "$app/Contents/Info.plist"
cp "$root/macos/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
# callbox's licence and the others the notices point to. Not README.md, as
# PSST's tarball had: nobody reads one inside an app bundle.
cp "$root/LICENSE" "$app/Contents/Resources/LICENSE"
cp -R "$root/licenses" "$app/Contents/Resources/licenses"
# Moved, not copied, so release.sh's zip holds the app alone.
if [ -f "$out/THIRD_PARTY_NOTICES.md" ]; then
	mv "$out/THIRD_PARTY_NOTICES.md" "$app/Contents/Resources/THIRD_PARTY_NOTICES.md"
fi
# callbox is signed with the app's identifier, which codesign would take
# from Info.plist anyway, said outright: macOS keeps the Microphone and
# Accessibility by that identifier and the team, so the grants hold with
# the menu bar as the app's executable. The entitlement is callbox's
# alone: the hardened runtime reads it off the process that records,
# which is callbox, run by launchd, never the menu bar.
sign "$app/Contents/MacOS/callbox" --identifier ht.lineofflig.callbox \
	--entitlements "$root/macos/callbox.entitlements"
sign "$app"
codesign --verify --deep --strict "$app"

echo "$identity" >"$out/.signed-by"
