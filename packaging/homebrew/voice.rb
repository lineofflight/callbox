# The Homebrew cask, for the tap: scripts/release.sh renders it as
# dist/voice.rb, with the version and the zip's SHA-256 filled in.
cask "voice" do
  version "@@VERSION@@"
  sha256 "@@SHA256@@"

  url "https://github.com/lineofflight/voice/releases/download/v#{version}/Voice-#{version}-macos-arm64.zip"
  name "Voice"
  desc "Voice in, voice out, for your agents"
  homepage "https://github.com/lineofflight/voice"

  depends_on arch: :arm64
  depends_on macos: ">= :sonoma"

  # In /Applications, at the same path every version, and signed by the
  # same team: macOS keeps the Accessibility and Microphone grants.
  app "Voice.app"
  app "Voice Menu Bar.app"
  binary "#{appdir}/Voice.app/Contents/MacOS/voice"

  # The menu bar registered itself to start at login; it takes itself out
  # first, so no login item points at a deleted app.
  uninstall early_script: {
              executable: "#{appdir}/Voice Menu Bar.app/Contents/MacOS/VoiceMenuBar",
              args:       ["--unregister"],
            },
            launchctl:    "ht.lineofflig.voice",
            delete:       "~/Library/LaunchAgents/ht.lineofflig.voice.plist",
            quit:         "ht.lineofflig.voice.menubar"

  zap trash: [
    "~/.config/voice",
    "~/.local/share/voice",
    "~/Library/Caches/voice",
    "~/Library/Logs/voice",
  ]

  caveats <<~EOS
    Start voice; the first start downloads say's Pocket TTS, about 370 MB:
      voice start
    For dictation, turn listen on too: it downloads Parakeet, about 610 MB
    for English, and walks you through the Microphone and Accessibility:
      voice start listen
    For a microphone in the menu bar, with your last dictations and the
    settings, open Voice Menu Bar once; it starts at login from then on:
      open -a "Voice Menu Bar"
  EOS
end
