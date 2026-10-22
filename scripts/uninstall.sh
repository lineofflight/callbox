#!/bin/sh
# On a Mac: stop say and listen, take them out of launchd, and remove the
# app and its command. Config, history, models and logs stay; their paths
# and sizes are printed.
set -eu
app="$HOME/Applications/Voice.app"
if [ -x "$app/Contents/MacOS/voice" ]; then
	"$app/Contents/MacOS/voice" stop || true
else
	# No binary left to ask: undo what `voice start` did by hand.
	for part in say listen; do
		launchctl bootout "gui/$(id -u)/ht.lineofflig.voice.$part" 2>/dev/null || true
		rm -f "$HOME/Library/LaunchAgents/ht.lineofflig.voice.$part.plist"
	done
fi
rm -rf "$app"
rm -f "$HOME/.local/bin/voice"
echo "removed $app and ~/.local/bin/voice"
echo "kept:"
for dir in "${XDG_CONFIG_HOME:-$HOME/.config}/voice" "${XDG_DATA_HOME:-$HOME/.local/share}/voice" \
	"$HOME/Library/Caches/voice" "$HOME/Library/Logs/voice"; do
	if [ -d "$dir" ]; then
		du -sh "$dir"
	fi
done
