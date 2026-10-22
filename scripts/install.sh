#!/bin/sh
# On a Mac: build voice, wrap it in an app bundle signed with your
# Developer ID, and install it as ~/Applications/Voice.app, with the
# `voice` command linked from ~/.local/bin. Then start say and listen
# under launchd, so they also start at login, unless --no-start.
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
bin="$HOME/.local/bin"
if [ -x "$dest/Contents/MacOS/voice" ]; then
	"$dest/Contents/MacOS/voice" stop >/dev/null 2>&1 || true
fi
mkdir -p "$HOME/Applications" "$bin"
rm -rf "$dest"
mv "$stage/Voice.app" "$dest"
echo "installed $dest, signed by $(cat "$stage/.signed-by")"
rm -rf "$stage"
ln -sf "$dest/Contents/MacOS/voice" "$bin/voice"
echo "linked $bin/voice"

if [ "$start" = 1 ]; then
	"$dest/Contents/MacOS/voice" start
	echo "macOS asks for Accessibility now and for the Microphone at your first dictation."
fi

cat <<EOF

Connect your agents next: their MCP server is voice, at
http://127.0.0.1:8642/mcp (see "Agent integrations" in the README).

Logs: $HOME/Library/Logs/voice
EOF
