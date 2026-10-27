#!/bin/sh
# On a Mac: stop voice and take it out of launchd, quit the menu bar and
# take it out of your login items, and remove both apps and the command.
# Config, history, models and logs stay; their paths and sizes are
# printed.
set -eu
app="$HOME/Applications/Voice.app"
menubar="$HOME/Applications/Voice Menu Bar.app"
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
# The menu bar registered itself to start at login; it takes itself out.
if [ -x "$menubar/Contents/MacOS/VoiceMenuBar" ]; then
	"$menubar/Contents/MacOS/VoiceMenuBar" --unregister 2>/dev/null || true
fi
pkill -x VoiceMenuBar 2>/dev/null || true
rm -rf "$app" "$menubar"
rm -f "$HOME/.local/bin/voice"
echo "removed $app, $menubar and ~/.local/bin/voice"
echo "kept:"
for dir in "${XDG_CONFIG_HOME:-$HOME/.config}/voice" "${XDG_DATA_HOME:-$HOME/.local/share}/voice" \
	"$HOME/Library/Caches/voice" "$HOME/Library/Logs/voice"; do
	if [ -d "$dir" ]; then
		du -sh "$dir"
	fi
done
