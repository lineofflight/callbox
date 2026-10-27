#!/bin/sh
# On a Mac: builds the menu bar in release and runs its tests. Run it
# from the repository's root, or anywhere. The tests' macros are in the
# toolchain's testing plugins, which a plain `swift test` under the
# Command Line Tools loses track of once another toolchain, or a release
# build, has used the same .build: the path is given outright.
set -eu
cd "$(dirname "$0")/../macos/menubar"
plugins="$(dirname "$(dirname "$(xcrun --find swift)")")/lib/swift/host/plugins/testing"
swift build -c release --quiet
if [ -d "$plugins" ]; then
	swift test -Xswiftc -plugin-path -Xswiftc "$plugins"
else
	swift test
fi
