#!/bin/sh
# On a Mac: stop voice and take it out of launchd, and remove the app
# and its command. Config, history, models and logs stay; their paths and
# sizes are printed.
set -eu
app="$HOME/Applications/Voice.app"
# `voice stop` stops voice and takes its one job out of launchd. Then the
# one job and the first build's two, one a part, are taken out by hand
# all the same: an older `voice stop` may only have turned parts off, and
# with no binary there is none to run.
if [ -x "$app/Contents/MacOS/voice" ]; then
	"$app/Contents/MacOS/voice" stop || true
fi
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
