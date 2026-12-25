# The Homebrew cask, for the tap: scripts/release.sh renders it as
# dist/woofer.rb, with the version and the zip's SHA-256 filled in.
cask "woofer" do
  version "@@VERSION@@"
  sha256 "@@SHA256@@"

  url "https://github.com/lineofflight/woofer/releases/download/v#{version}/Woofer-#{version}-macos-arm64.zip"
  name "Woofer"
  desc "Voice in, voice out for agents"
  homepage "https://github.com/lineofflight/woofer"

  # Sparkle updates it, so brew upgrade leaves it be.
  auto_updates true
  depends_on arch: :arm64
  depends_on macos: ">= :sonoma"

  # In /Applications, at the same path every version, and signed by the
  # same team: macOS keeps the Accessibility and Microphone grants.
  app "Woofer.app"
  binary "#{appdir}/Woofer.app/Contents/MacOS/woofer"

  # The menu bar registered itself to start at login; it takes itself out
  # first, so no login item points at a deleted app.
  uninstall early_script: {
              executable: "#{appdir}/Woofer.app/Contents/MacOS/WooferMenuBar",
              args:       ["--unregister"],
            },
            launchctl:    "ht.lineofflig.woofer",
            delete:       "~/Library/LaunchAgents/ht.lineofflig.woofer.plist",
            quit:         "ht.lineofflig.woofer"

  zap trash: [
    "~/.config/woofer",
    "~/.local/share/woofer",
    "~/Library/Caches/ht.lineofflig.woofer",
    "~/Library/Caches/woofer",
    "~/Library/Logs/woofer",
  ]

  caveats <<~EOS
    Open Woofer to start it; it sits in the menu bar, with your last
    dictations and settings, and starts at login from then on. The first
    start downloads speech's Pocket TTS, about 370 MB:
      open -a Woofer
    For dictation, turn it on in Settings, on the You tab, or run this,
    which also walks you through the Microphone and Accessibility. The
    first time, it downloads Parakeet, about 630 MB:
      woofer dictation on
  EOS
end
