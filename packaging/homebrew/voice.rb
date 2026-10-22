# The Homebrew cask, for the tap: scripts/release.sh renders it as
# dist/voice.rb, with the version and the zip's SHA-256 filled in.
cask "voice" do
  version "@@VERSION@@"
  sha256 "@@SHA256@@"

  url "https://github.com/lineofflight/voice/releases/download/v#{version}/Voice-#{version}-macos-arm64.zip"
  name "Voice"
  desc "Talk with your agents"
  homepage "https://github.com/lineofflight/voice"

  depends_on arch: :arm64
  depends_on macos: ">= :sonoma"

  # In /Applications, at the same path every version, and signed by the
  # same team: macOS keeps the Accessibility and Microphone grants.
  app "Voice.app"
  binary "#{appdir}/Voice.app/Contents/MacOS/voice"

  uninstall launchctl: [
              "ht.lineofflig.voice.say",
              "ht.lineofflig.voice.listen",
            ],
            delete:    [
              "~/Library/LaunchAgents/ht.lineofflig.voice.say.plist",
              "~/Library/LaunchAgents/ht.lineofflig.voice.listen.plist",
            ]

  zap trash: [
    "~/.config/voice",
    "~/.local/share/voice",
    "~/Library/Caches/voice",
    "~/Library/Logs/voice",
  ]

  caveats <<~EOS
    Start say and listen; the first start downloads their models, say's
    Kokoro and listen's Parakeet, about 1.5 GB in all:
      voice start
  EOS
end
