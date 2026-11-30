#!/bin/sh
# On a Mac: stop callbox and take it out of launchd, quit the menu bar and
# take it out of your login items, and remove the app and the command.
# Config, history, models and logs stay; their paths and sizes are
# printed.
set -eu
app="$HOME/Applications/Callbox.app"
# Where the menu bar was its own app, before it moved into Callbox.app.
old_menubar="$HOME/Applications/Callbox Menu Bar.app"
# `callbox stop` stops callbox and takes its one job out of launchd. Then
# the job is taken out by hand all the same: with no binary there is none
# to run.
if [ -x "$app/Contents/MacOS/callbox" ]; then
	"$app/Contents/MacOS/callbox" stop || true
fi
launchctl bootout "gui/$(id -u)/ht.lineofflig.callbox" 2>/dev/null || true
rm -f "$HOME/Library/LaunchAgents/ht.lineofflig.callbox.plist"
# The menu bar registered itself to start at login; it takes itself out.
for menubar in "$app" "$old_menubar"; do
	if [ -x "$menubar/Contents/MacOS/CallboxMenuBar" ]; then
		"$menubar/Contents/MacOS/CallboxMenuBar" --unregister 2>/dev/null || true
	fi
done
pkill -x CallboxMenuBar 2>/dev/null || true
rm -rf "$app" "$old_menubar"
rm -f "$HOME/.local/bin/callbox"
echo "removed $app and ~/.local/bin/callbox"
echo "kept:"
for dir in "${XDG_CONFIG_HOME:-$HOME/.config}/callbox" "${XDG_DATA_HOME:-$HOME/.local/share}/callbox" \
	"$HOME/Library/Caches/callbox" "$HOME/Library/Logs/callbox"; do
	if [ -d "$dir" ]; then
		du -sh "$dir"
	fi
done
