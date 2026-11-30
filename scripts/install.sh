#!/bin/sh
# On a Mac: build callbox, wrap it in an app bundle signed with your
# Developer ID, and install it as ~/Applications/Callbox.app, with the
# `callbox` command linked from ~/.local/bin, and the menu bar as
# ~/Applications/Callbox Menu Bar.app beside it. Then start callbox under
# launchd, so it also starts at login, and open the menu bar, which
# registers itself to start at login. With --no-start neither happens:
# callbox stays stopped, and the menu bar, quit for the install, stays
# quit until `open -a "Callbox Menu Bar"` or the next login.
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
menubar="$HOME/Applications/Callbox Menu Bar.app"
bin="$HOME/.local/bin"
if [ -x "$dest/Contents/MacOS/callbox" ]; then
	"$dest/Contents/MacOS/callbox" stop >/dev/null 2>&1 || true
fi
# An older binary's `callbox stop` may only have turned its parts off, its
# daemon still running: its job is booted out, which ends it. `callbox
# start` registers it again below.
launchctl bootout "gui/$(id -u)/ht.lineofflig.callbox" 2>/dev/null || true
# The menu bar that runs ends, so the new one takes its place: by its
# name, with no Apple event, which would ask for the Automation grant.
pkill -x CallboxMenuBar 2>/dev/null || true
mkdir -p "$HOME/Applications" "$bin"
rm -rf "$dest" "$menubar"
mv "$stage/Callbox.app" "$dest"
mv "$stage/Callbox Menu Bar.app" "$menubar"
echo "installed $dest and $menubar, signed by $(cat "$stage/.signed-by")"
rm -rf "$stage"
ln -sf "$dest/Contents/MacOS/callbox" "$bin/callbox"
echo "linked $bin/callbox"

if [ "$start" = 1 ]; then
	"$dest/Contents/MacOS/callbox" start
	open "$menubar"
fi

cat <<EOT

Connect your agents next: their MCP server is callbox, at
http://127.0.0.1:8642/mcp (see "Agent integrations" in the README).

For dictation, run \`callbox dictation on\`: it fetches dictation's model, about
610 MB for English, and walks you through the Microphone and Accessibility.

Logs: $HOME/Library/Logs/callbox
EOT
