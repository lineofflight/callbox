import Testing
@testable import VoiceMenuBarKit

let sampleConfig = """
{
  "file": "~/.config/voice/config.toml",
  "speech": {
    "voice": {"value": "emma", "help": "The voice that speaks agents' replies, in every language.", "choices": [
      {"id": "alba", "name": "Alba", "language": "English", "gender": "female"},
      {"id": "emma", "name": "Emma", "language": "English", "gender": "female"},
      {"id": "siwis", "name": "Siwis", "language": "French", "gender": "female"},
      {"id": "me", "name": "me", "language": null, "gender": null}]},
    "volume": {"value": 0.8, "help": "How loud the voice speaks, under your Mac's own volume.", "min": 0.1, "max": 1.0, "step": 0.05},
    "character": {"value": "Upbeat and dry.", "help": "How your agents sound.", "default": "Upbeat and dry.", "max": 500}
  },
  "dictation": {
    "key": {"value": "right-command", "help": "tap or hold to dictate", "choices": [{"id": "right-command", "label": "Right Command"}, {"id": "right-option", "label": "Right Option"}]},
    "language": {"value": "english", "help": "which model hears you", "choices": [{"id": "english", "label": "English"}, {"id": "any", "label": "Any language"}]},
    "sounds": {"value": true, "help": "a sound as dictation starts and stops"},
    "background": {"volume": {"value": 30, "help": "how loud the Mac's other sound plays while you dictate, as a percentage of your volume", "min": 0, "max": 100, "step": 5}},
    "fix": {"value": false, "help": "English only: as a dictation ends, it is heard again whole and the words it misheard retyped"},
    "history": {"value": true, "help": "keeps the last 10 for voice history; off forgets them"}
  }
}
"""

@Suite struct SettingsTests {
    @Test func theSnapshotIsDecoded() throws {
        let config = try Config.decode(sampleConfig)
        #expect(config.file == "~/.config/voice/config.toml")
        #expect(config.speech.voice.value == "emma")
        #expect(config.speech.voice.choices.count == 4)
        #expect(config.speech.voice.choices[3].language == nil)
        #expect(config.speech.volume.value == 0.8)
        #expect(config.speech.volume.step == 0.05)
        #expect(config.dictation.key.value == "right-command")
        #expect(config.dictation.key.choices.map(\.label) == ["Right Command", "Right Option"])
        #expect(config.dictation.language.choices.map(\.id) == ["english", "any"])
        #expect(config.dictation.sounds.value == true)
        #expect(config.dictation.background.volume.value == 30)
        #expect(config.dictation.background.volume.range == 0...100)
        #expect(config.dictation.background.volume.step == 5)
        #expect(config.dictation.history.help.hasPrefix("keeps"))
        #expect(config.dictation.fix.value == false)
        #expect(config.dictation.fix.help.hasPrefix("English only"))
    }

    /// dictation's background volume slides with no tick marks, as speech's volume does, and is
    /// saved and shown as a whole percentage at its nearest step.
    @Test func theDictationVolumeIsSavedAtItsNearestStep() throws {
        let volume = try Config.decode(sampleConfig).dictation.background.volume
        #expect(volume.stepped(32.4) == 30)
        #expect(volume.stepped(32.6) == 35)
        #expect(volume.stepped(-3) == 0)
        #expect(volume.stepped(104) == 100)
    }

    @Test func voicesAreSectionedByLanguageInOrderTheOwnOnesLast() throws {
        let config = try Config.decode(sampleConfig)
        let sections = voiceSections(config.speech.voice.choices)
        #expect(sections.map(\.title) == ["English", "French", "Your voices"])
        #expect(sections[0].voices.map(\.id) == ["alba", "emma"])
        #expect(sections[2].voices.map(\.id) == ["me"])
    }

    @Test func eachChangeIsAConfigSetCommand() {
        #expect(Change.speechVoice("emma").arguments == ["config", "set", "speech.voice", "emma"])
        #expect(Change.speechVolume(0.75).arguments == ["config", "set", "speech.volume", "0.75"])
        #expect(Change.speechVolume(0.8).arguments == ["config", "set", "speech.volume", "0.8"])
        #expect(Change.speechVolume(1).arguments == ["config", "set", "speech.volume", "1.0"])
        #expect(Change.dictationKey("right-option").arguments == ["config", "set", "dictation.key", "right-option"])
        #expect(Change.dictationLanguage("any").arguments == ["config", "set", "dictation.language", "any"])
        #expect(Change.dictationSounds(false).arguments == ["config", "set", "dictation.sounds", "false"])
        #expect(Change.dictationBackgroundVolume(0).arguments == ["config", "set", "dictation.background.volume", "0"])
        #expect(Change.dictationHistory(true).arguments == ["config", "set", "dictation.history", "true"])
        #expect(Change.dictationFix(false).arguments == ["config", "set", "dictation.fix", "false"])
    }
}
