#!/bin/sh
# On a Mac: stop woofer and take it out of launchd, quit the menu bar and
# take it out of your login items, and remove the app and the command.
# Config, history, models and logs stay; their paths and sizes are
# printed.
set -eu
app="$HOME/Applications/Woofer.app"
# Where the menu bar was its own app, before it moved into Woofer.app.
old_menubar="$HOME/Applications/Woofer Menu Bar.app"
# `woofer stop` stops woofer and takes its one job out of launchd. Then
# the job is taken out by hand all the same: with no binary there is none
# to run.
if [ -x "$app/Contents/MacOS/woofer" ]; then
	"$app/Contents/MacOS/woofer" stop || true
fi
launchctl bootout "gui/$(id -u)/ht.lineofflig.woofer" 2>/dev/null || true
rm -f "$HOME/Library/LaunchAgents/ht.lineofflig.woofer.plist"
# The menu bar registered itself to start at login; it takes itself out.
for menubar in "$app" "$old_menubar"; do
	if [ -x "$menubar/Contents/MacOS/WooferMenuBar" ]; then
		"$menubar/Contents/MacOS/WooferMenuBar" --unregister 2>/dev/null || true
	fi
done
pkill -x WooferMenuBar 2>/dev/null || true
rm -rf "$app" "$old_menubar"
rm -f "$HOME/.local/bin/woofer"
echo "removed $app and ~/.local/bin/woofer"
echo "kept:"
for dir in "${XDG_CONFIG_HOME:-$HOME/.config}/woofer" "${XDG_DATA_HOME:-$HOME/.local/share}/woofer" \
	"$HOME/Library/Caches/woofer" "$HOME/Library/Logs/woofer"; do
	if [ -d "$dir" ]; then
		du -sh "$dir"
	fi
done
