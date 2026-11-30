#!/bin/sh
# On a Mac: renders the app icon, macos/icon.svg, to macos/icon.png and
# macos/AppIcon.icns. Needs rsvg-convert, from Homebrew's librsvg. Run it
# from the repository's root, or anywhere.
set -eu
cd "$(dirname "$0")/../macos"
work="$(mktemp -d)"
trap 'rm -r "$work"' EXIT
rsvg-convert -w 1024 -h 1024 icon.svg -o icon.png
mkdir "$work/AppIcon.iconset"
for size in 16 32 128 256 512; do
	sips -z "$size" "$size" icon.png --out "$work/AppIcon.iconset/icon_${size}x${size}.png" >/dev/null
	sips -z "$((size * 2))" "$((size * 2))" icon.png --out "$work/AppIcon.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns -o AppIcon.icns "$work/AppIcon.iconset"
