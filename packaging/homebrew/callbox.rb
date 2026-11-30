# The Homebrew cask, for the tap: scripts/release.sh renders it as
# dist/callbox.rb, with the version and the zip's SHA-256 filled in.
cask "callbox" do
  version "@@VERSION@@"
  sha256 "@@SHA256@@"

  url "https://github.com/lineofflight/callbox/releases/download/v#{version}/Callbox-#{version}-macos-arm64.zip"
  name "Callbox"
  desc "Voice in, voice out, for your agents"
  homepage "https://github.com/lineofflight/callbox"

  depends_on arch: :arm64
  depends_on macos: ">= :sonoma"

  # In /Applications, at the same path every version, and signed by the
  # same team: macOS keeps the Accessibility and Microphone grants.
  app "Callbox.app"
  app "Callbox Menu Bar.app"
  binary "#{appdir}/Callbox.app/Contents/MacOS/callbox"

  # The menu bar registered itself to start at login; it takes itself out
  # first, so no login item points at a deleted app.
  uninstall early_script: {
              executable: "#{appdir}/Callbox Menu Bar.app/Contents/MacOS/CallboxMenuBar",
              args:       ["--unregister"],
            },
            launchctl:    "ht.lineofflig.callbox",
            delete:       "~/Library/LaunchAgents/ht.lineofflig.callbox.plist",
            quit:         "ht.lineofflig.callbox.menubar"

  zap trash: [
    "~/.config/callbox",
    "~/.local/share/callbox",
    "~/Library/Caches/callbox",
    "~/Library/Logs/callbox",
  ]

  caveats <<~EOS
    Start callbox; the first start downloads speech's Pocket TTS, about 370 MB:
      callbox start
    For dictation, turn it on too: it downloads Parakeet, about 610 MB
    for English, and walks you through the Microphone and Accessibility:
      callbox dictation on
    For a microphone in the menu bar, with your last dictations and the
    settings, open Callbox Menu Bar once; it starts at login from then on:
      open -a "Callbox Menu Bar"
  EOS
end
