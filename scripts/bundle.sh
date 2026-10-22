#!/bin/sh
# On a Mac: wrap target/release/voice in Voice.app inside the directory
# given, and sign it under the hardened runtime with the microphone
# entitlement. Used by install.sh and release.sh.
#   scripts/bundle.sh <directory> [--require-timestamp]
#
# The identity is VOICE_SIGN_IDENTITY (from the environment or .env),
# else the first Developer ID Application in the keychain, else ad hoc.
# Resources holds the icon, the licences and, when release.sh has written
# it into the directory, THIRD_PARTY_NOTICES.md, all under the signature.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
out=$1
strict=${2:-}
if [ -z "${VOICE_SIGN_IDENTITY:-}" ] && [ -f "$root/.env" ]; then
	# shellcheck disable=SC1091
	. "$root/.env"
fi
identity=${VOICE_SIGN_IDENTITY:-$(security find-identity -v -p codesigning |
	sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -1)}
if [ -z "$identity" ]; then
	echo "bundle: no Developer ID in the keychain; signing ad hoc, so macOS will ask for permissions again" >&2
	identity=-
fi
app="$out/Voice.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$root/target/release/voice" "$app/Contents/MacOS/voice"
cp "$root/macos/Info.plist" "$app/Contents/Info.plist"
mkdir -p "$app/Contents/Resources"
cp "$root/macos/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
# voice's licence and the others the notices point to. Not README.md, as
# PSST's tarball had: nobody reads one inside an app bundle.
cp "$root/LICENSE" "$app/Contents/Resources/LICENSE"
cp -R "$root/licenses" "$app/Contents/Resources/licenses"
if [ -f "$out/THIRD_PARTY_NOTICES.md" ]; then
	mv "$out/THIRD_PARTY_NOTICES.md" "$app/Contents/Resources/THIRD_PARTY_NOTICES.md"
fi
sign() {
	codesign --force --options runtime --entitlements "$root/macos/voice.entitlements" "$@" --sign "$identity" "$app"
}
# A timestamp needs Apple's server; an offline install goes without, a
# release cannot.
if [ "$strict" = --require-timestamp ]; then
	sign --timestamp
else
	sign --timestamp || sign
fi
codesign --verify --strict "$app"
echo "$identity" >"$out/.signed-by"
