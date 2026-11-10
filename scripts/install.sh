#!/bin/sh
# On a Mac: build voice, wrap it in an app bundle signed with your
# Developer ID, and install it as ~/Applications/Voice.app, with the
# `voice` command linked from ~/.local/bin, and the menu bar as
# ~/Applications/Voice Menu Bar.app beside it. Then start voice under
# launchd, so it also starts at login, and open the menu bar, which
# registers itself to start at login. With --no-start neither happens:
# voice stays stopped, and the menu bar, quit for the install, stays
# quit until `open -a "Voice Menu Bar"` or the next login.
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

dest="$HOME/Applications/Voice.app"
menubar="$HOME/Applications/Voice Menu Bar.app"
bin="$HOME/.local/bin"
if [ -x "$dest/Contents/MacOS/voice" ]; then
	"$dest/Contents/MacOS/voice" stop >/dev/null 2>&1 || true
fi
# An older binary's `voice stop` may only have turned its parts off, its
# daemon still running: its job is booted out, which ends it. `voice
# start` registers it again below.
launchctl bootout "gui/$(id -u)/ht.lineofflig.voice" 2>/dev/null || true
# The first build's two jobs, one a part, which the one job replaces.
for label in ht.lineofflig.voice.say ht.lineofflig.voice.listen; do
	plist="$HOME/Library/LaunchAgents/$label.plist"
	if [ -f "$plist" ]; then
		launchctl bootout "gui/$(id -u)/$label" 2>/dev/null || true
		rm -f "$plist"
	fi
done
# The menu bar that runs ends, so the new one takes its place: by its
# name, with no Apple event, which would ask for the Automation grant.
pkill -x VoiceMenuBar 2>/dev/null || true
mkdir -p "$HOME/Applications" "$bin"
rm -rf "$dest" "$menubar"
mv "$stage/Voice.app" "$dest"
mv "$stage/Voice Menu Bar.app" "$menubar"
echo "installed $dest and $menubar, signed by $(cat "$stage/.signed-by")"
rm -rf "$stage"
ln -sf "$dest/Contents/MacOS/voice" "$bin/voice"
echo "linked $bin/voice"

if [ "$start" = 1 ]; then
	"$dest/Contents/MacOS/voice" start
	open "$menubar"
fi

cat <<EOT

Connect your agents next: their MCP server is voice, at
http://127.0.0.1:8642/mcp (see "Agent integrations" in the README).

For dictation, run \`voice dictation on\`: it fetches dictation's model, about
610 MB for English, and walks you through the Microphone and Accessibility.

Logs: $HOME/Library/Logs/voice
EOT
