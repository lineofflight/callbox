#!/bin/sh
# On a Mac: build callbox and the menu bar, wrap both in one app bundle
# signed with your Developer ID, and install it as
# ~/Applications/Callbox.app, with the `callbox` command linked from
# ~/.local/bin. Then start callbox under launchd, so it also starts at
# login, and open the app, the menu bar, which registers itself to start
# at login. With --no-start neither happens: callbox stays stopped, and
# the menu bar, quit for the install, stays quit until `open -a Callbox`
# or the next login, either of which starts callbox too.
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

dest="$HOME/Applications/Callbox.app"
# Where the menu bar was its own app, before it moved into Callbox.app.
old_menubar="$HOME/Applications/Callbox Menu Bar.app"
bin="$HOME/.local/bin"
if [ -x "$dest/Contents/MacOS/callbox" ]; then
	"$dest/Contents/MacOS/callbox" stop >/dev/null 2>&1 || true
fi
# An older binary's `callbox stop` may only have turned its parts off, its
# daemon still running: its job is booted out, which ends it. `callbox
# start` registers it again below.
launchctl bootout "gui/$(id -u)/ht.lineofflig.callbox" 2>/dev/null || true
# The old menu bar takes itself out of the login items, so none points
# at the app removed below; Callbox.app registers itself in its place.
if [ -x "$old_menubar/Contents/MacOS/CallboxMenuBar" ]; then
	"$old_menubar/Contents/MacOS/CallboxMenuBar" --unregister 2>/dev/null || true
fi
# The menu bar that runs ends, so the new one takes its place: by its
# name, with no Apple event, which would ask for the Automation grant.
pkill -x CallboxMenuBar 2>/dev/null || true
mkdir -p "$HOME/Applications" "$bin"
rm -rf "$dest" "$old_menubar"
mv "$stage/Callbox.app" "$dest"
echo "installed $dest, signed by $(cat "$stage/.signed-by")"
rm -rf "$stage"
ln -sf "$dest/Contents/MacOS/callbox" "$bin/callbox"
echo "linked $bin/callbox"

if [ "$start" = 1 ]; then
	"$dest/Contents/MacOS/callbox" start
	open "$dest"
fi

cat <<EOT

Connect your agents next: their MCP server is callbox, at
http://127.0.0.1:2255/mcp (see "Connect your agents" in the README).

For dictation, run \`callbox dictation on\`: it fetches dictation's model, about
630 MB, and walks you through the Microphone and Accessibility.

Logs: $HOME/Library/Logs/callbox
EOT
