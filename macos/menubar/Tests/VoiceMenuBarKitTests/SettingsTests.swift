import Testing
@testable import VoiceMenuBarKit

let sampleConfig = """
{
  "file": "~/.config/voice/config.toml",
  "say": {
    "voice": {"value": "emma", "help": "The voice that speaks agents' replies, in every language.", "choices": [
      {"id": "alba", "name": "Alba", "language": "English", "gender": "female"},
      {"id": "emma", "name": "Emma", "language": "English", "gender": "female"},
      {"id": "siwis", "name": "Siwis", "language": "French", "gender": "female"},
      {"id": "me", "name": "me", "language": null, "gender": null}]},
    "volume": {"value": 0.8, "help": "How loud the voice speaks, under your Mac's own volume.", "min": 0.1, "max": 1.0, "step": 0.05},
    "character": {"value": "Upbeat and dry.", "help": "How your agents sound.", "default": "Upbeat and dry.", "max": 500}
  },
  "listen": {
    "key": {"value": "right-command", "help": "tap or hold to dictate", "choices": [{"id": "right-command", "label": "Right Command"}, {"id": "right-option", "label": "Right Option"}]},
    "language": {"value": "english", "help": "which model hears you", "choices": [{"id": "english", "label": "English"}, {"id": "any", "label": "Any language"}]},
    "sounds": {"value": true, "help": "a sound as dictation starts and stops"},
    "volume": {"value": 30, "help": "the Mac's volume while you dictate, as a percentage of yours", "min": 0, "max": 100, "step": 5},
    "fix": {"value": false, "help": "English only: as a dictation ends, it is heard again whole and the words it misheard retyped"},
    "history": {"value": true, "help": "keeps the last 10 for voice history; off forgets them"}
  }
}
"""

@Suite struct SettingsTests {
    @Test func theSnapshotIsDecoded() throws {
        let config = try Config.decode(sampleConfig)
        #expect(config.file == "~/.config/voice/config.toml")
        #expect(config.say.voice.value == "emma")
        #expect(config.say.voice.choices.count == 4)
        #expect(config.say.voice.choices[3].language == nil)
        #expect(config.say.volume.value == 0.8)
        #expect(config.say.volume.step == 0.05)
        #expect(config.listen.key.value == "right-command")
        #expect(config.listen.key.choices.map(\.label) == ["Right Command", "Right Option"])
        #expect(config.listen.language.choices.map(\.id) == ["english", "any"])
        #expect(config.listen.sounds.value == true)
        #expect(config.listen.volume.value == 30)
        #expect(config.listen.volume.range == 0...100)
        #expect(config.listen.volume.step == 5)
        #expect(config.listen.history.help.hasPrefix("keeps"))
        #expect(config.listen.fix.value == false)
        #expect(config.listen.fix.help.hasPrefix("English only"))
    }

    /// listen's volume slides with no tick marks, as say's does, and is
    /// saved and shown as a whole percentage at its nearest step.
    @Test func theDictationVolumeIsSavedAtItsNearestStep() throws {
        let volume = try Config.decode(sampleConfig).listen.volume
        #expect(volume.stepped(32.4) == 30)
        #expect(volume.stepped(32.6) == 35)
        #expect(volume.stepped(-3) == 0)
        #expect(volume.stepped(104) == 100)
    }

    @Test func voicesAreSectionedByLanguageInOrderTheOwnOnesLast() throws {
        let config = try Config.decode(sampleConfig)
        let sections = voiceSections(config.say.voice.choices)
        #expect(sections.map(\.title) == ["English", "French", "Your voices"])
        #expect(sections[0].voices.map(\.id) == ["alba", "emma"])
        #expect(sections[2].voices.map(\.id) == ["me"])
    }

    @Test func eachChangeIsAConfigSetCommand() {
        #expect(Change.voice("emma").arguments == ["config", "set", "voice", "emma"])
        #expect(Change.volume(0.75).arguments == ["config", "set", "volume", "0.75"])
        #expect(Change.volume(0.8).arguments == ["config", "set", "volume", "0.8"])
        #expect(Change.volume(1).arguments == ["config", "set", "volume", "1.0"])
        #expect(Change.listenKey("right-option").arguments == ["config", "set", "listen.key", "right-option"])
        #expect(Change.listenLanguage("any").arguments == ["config", "set", "listen.language", "any"])
        #expect(Change.listenSounds(false).arguments == ["config", "set", "listen.sounds", "false"])
        #expect(Change.listenVolume(0).arguments == ["config", "set", "listen.volume", "0"])
        #expect(Change.listenHistory(true).arguments == ["config", "set", "listen.history", "true"])
        #expect(Change.listenFix(false).arguments == ["config", "set", "listen.fix", "false"])
    }
}
