#!/bin/sh
# On a Mac: wrap target/release/woofer and the menu bar, built here with
# swift, in one Woofer.app inside the directory given. The menu bar is
# its executable, what opening the app starts; woofer sits beside it,
# where launchd runs it, and Sparkle, which updates the app, among its
# frameworks. Both are signed under the hardened runtime as
# ht.lineofflig.woofer, the identifier macOS keeps the grants by, with
# the microphone entitlement: Sparkle and woofer first, then the app
# around them. Used by install.sh and release.sh.
#   scripts/bundle.sh <directory> [--require-timestamp]
#
# The identity is WOOFER_SIGN_IDENTITY (from the environment or .env),
# else the first Developer ID Application in the keychain, else ad hoc.
# Resources holds the icon, the licences and, when release.sh has written
# it into the directory, THIRD_PARTY_NOTICES.md, all under the signature.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
out=$1
strict=${2:-}
if [ -z "${WOOFER_SIGN_IDENTITY:-}" ] && [ -f "$root/.env" ]; then
	# shellcheck disable=SC1091
	. "$root/.env"
fi
identity=${WOOFER_SIGN_IDENTITY:-$(security find-identity -v -p codesigning |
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
# rather than by each caller as woofer is.
(cd "$root/macos/menubar" && swift build -c release --quiet)
built=$(cd "$root/macos/menubar" && swift build -c release --show-bin-path)

app="$out/Woofer.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"
cp "$built/WooferMenuBar" "$app/Contents/MacOS/WooferMenuBar"
cp "$root/target/release/woofer" "$app/Contents/MacOS/woofer"
# Sparkle, where an app's frameworks go; swift build has the menu bar look
# for it only beside itself.
sparkle="$app/Contents/Frameworks/Sparkle.framework"
cp -R "$built/Sparkle.framework" "$sparkle"
rpath=@executable_path/../Frameworks
if ! otool -l "$app/Contents/MacOS/WooferMenuBar" | grep -qF "path $rpath "; then
	install_name_tool -add_rpath "$rpath" "$app/Contents/MacOS/WooferMenuBar"
fi
cp "$root/macos/Info.plist" "$app/Contents/Info.plist"
cp "$root/macos/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
# woofer's licence and the others the notices point to. Not README.md, as
# PSST's tarball had: nobody reads one inside an app bundle.
cp "$root/LICENSE" "$app/Contents/Resources/LICENSE"
cp -R "$root/licenses" "$app/Contents/Resources/licenses"
# Moved, not copied, so release.sh's zip holds the app alone.
if [ -f "$out/THIRD_PARTY_NOTICES.md" ]; then
	mv "$out/THIRD_PARTY_NOTICES.md" "$app/Contents/Resources/THIRD_PARTY_NOTICES.md"
fi
# Sparkle's own programs, then the framework around them, as its docs on
# code signing have it: never with --deep, which would lose the
# downloader's entitlements.
sign "$sparkle/Versions/B/XPCServices/Installer.xpc"
sign "$sparkle/Versions/B/XPCServices/Downloader.xpc" --preserve-metadata=entitlements
sign "$sparkle/Versions/B/Autoupdate"
sign "$sparkle/Versions/B/Updater.app"
sign "$sparkle"
# Under the hardened runtime an app loads only frameworks of its own
# team. Signed ad hoc, or with a certificate of your own making, there is
# no team, and the menu bar would not open: there, it alone may load any.
entitlements="$root/macos/woofer.entitlements"
if codesign --display --verbose=2 "$sparkle" 2>&1 | grep -qx "TeamIdentifier=not set"; then
	entitlements=$(mktemp)
	trap 'rm -f "$entitlements"' EXIT
	cp "$root/macos/woofer.entitlements" "$entitlements"
	plutil -insert 'com\.apple\.security\.cs\.disable-library-validation' -bool true "$entitlements"
fi
# woofer is signed with the app's identifier, which codesign would take
# from Info.plist anyway, said outright: macOS keeps the Microphone and
# Accessibility by that identifier and the team, so the grants hold with
# the menu bar as the app's executable. Both carry the microphone
# entitlement, which the hardened runtime reads off each process: the
# menu bar asks for the grant, as macOS shows its dialog only for an app
# in front, and woofer, run by launchd, records under it.
sign "$app/Contents/MacOS/woofer" --identifier ht.lineofflig.woofer \
	--entitlements "$root/macos/woofer.entitlements"
sign "$app" --entitlements "$entitlements"
codesign --verify --deep --strict "$app"

echo "$identity" >"$out/.signed-by"
