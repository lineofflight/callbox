#!/bin/sh
# On a Mac: take voice out of launchd, which ends it, and remove the app
# and its command. Config, history, models and logs stay; their paths and
# sizes are printed.
set -eu
app="$HOME/Applications/Voice.app"
# The one job `voice start` registers, and the two, one a part, the first
# build did.
for label in ht.lineofflig.voice ht.lineofflig.voice.say ht.lineofflig.voice.listen; do
	launchctl bootout "gui/$(id -u)/$label" 2>/dev/null || true
	rm -f "$HOME/Library/LaunchAgents/$label.plist"
done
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
