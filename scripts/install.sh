#!/bin/sh
# On a Mac: build woofer and the menu bar, wrap both in one app bundle
# signed with your Developer ID, and install it as
# ~/Applications/Woofer.app, with the `woofer` command linked from
# ~/.local/bin. Then start woofer under launchd, so it also starts at
# login, and open the app, the menu bar, which registers itself to start
# at login. With --no-start neither happens: woofer stays stopped, and
# the menu bar, quit for the install, stays quit until `open -a Woofer`
# or the next login, either of which starts woofer too.
#
# macOS gives Accessibility and the Microphone to the bundle by its
# identifier and your team, so the grants survive each reinstall. Signed
# ad hoc, for want of a Developer ID, it asks again after every install.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
start=1
[ "${1:-}" = "--no-start" ] && start=0

cd "$root"
cargo build --release
stage=$(mktemp -d)
scripts/bundle.sh "$stage"

dest="$HOME/Applications/Woofer.app"
# Where the menu bar was its own app, before it moved into Woofer.app.
old_menubar="$HOME/Applications/Woofer Menu Bar.app"
bin="$HOME/.local/bin"
if [ -x "$dest/Contents/MacOS/woofer" ]; then
	"$dest/Contents/MacOS/woofer" stop >/dev/null 2>&1 || true
fi
# An older binary's `woofer stop` may only have turned its parts off, its
# daemon still running: its job is booted out, which ends it. `woofer
# start` registers it again below.
launchctl bootout "gui/$(id -u)/ht.lineofflig.woofer" 2>/dev/null || true
# The old menu bar takes itself out of the login items, so none points
# at the app removed below; Woofer.app registers itself in its place.
if [ -x "$old_menubar/Contents/MacOS/WooferMenuBar" ]; then
	"$old_menubar/Contents/MacOS/WooferMenuBar" --unregister 2>/dev/null || true
fi
# The menu bar that runs ends, so the new one takes its place: by its
# name, with no Apple event, which would ask for the Automation grant.
pkill -x WooferMenuBar 2>/dev/null || true
mkdir -p "$HOME/Applications" "$bin"
rm -rf "$dest" "$old_menubar"
mv "$stage/Woofer.app" "$dest"
echo "installed $dest, signed by $(cat "$stage/.signed-by")"
rm -rf "$stage"
ln -sf "$dest/Contents/MacOS/woofer" "$bin/woofer"
echo "linked $bin/woofer"

if [ "$start" = 1 ]; then
	"$dest/Contents/MacOS/woofer" start
	open "$dest"
fi

cat <<EOT

Connect your agents next: their MCP server is woofer, at
http://127.0.0.1:9663/mcp (see "Connect your agents" in the README).

For dictation, run \`woofer dictation on\`: it fetches dictation's model, about
630 MB, and walks you through the Microphone and Accessibility.

Logs: $HOME/Library/Logs/woofer
EOT
