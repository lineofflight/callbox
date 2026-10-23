#!/bin/sh
# On a Mac: build voice, wrap it in an app bundle signed with your
# Developer ID, and install it as ~/Applications/Voice.app, with the
# `voice` command linked from ~/.local/bin. Then start voice under
# launchd, so it also starts at login, unless --no-start.
#
# macOS gives Accessibility and the Microphone to the bundle by its
# identifier and your team, so the grants survive each reinstall. Signed
# ad hoc, for want of a Developer ID, it asks again after every install.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
start=1
[ "${1:-}" = "--no-start" ] && start=0

cd "$root"
# VOICE_FEATURES names cargo features to build with, such as `coreml`.
cargo build --release ${VOICE_FEATURES:+--features "$VOICE_FEATURES"}
stage=$(mktemp -d)
scripts/bundle.sh "$stage"

dest="$HOME/Applications/Voice.app"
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
mkdir -p "$HOME/Applications" "$bin"
rm -rf "$dest"
mv "$stage/Voice.app" "$dest"
echo "installed $dest, signed by $(cat "$stage/.signed-by")"
rm -rf "$stage"
ln -sf "$dest/Contents/MacOS/voice" "$bin/voice"
echo "linked $bin/voice"

if [ "$start" = 1 ]; then
	"$dest/Contents/MacOS/voice" start
fi

cat <<EOF

Connect your agents next: their MCP server is voice, at
http://127.0.0.1:8642/mcp (see "Agent integrations" in the README).

For dictation, run \`voice start listen\`: it fetches listen's model, about
1.2 GB, and walks you through the Microphone and Accessibility.

Logs: $HOME/Library/Logs/voice
EOF
