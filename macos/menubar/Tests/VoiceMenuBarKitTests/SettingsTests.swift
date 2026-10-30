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
    "volume": {"value": 30, "help": "the Mac's volume while you dictate, as a percentage of yours", "choices": [0, 10, 20, 30, 50, 100]},
    "on_start": {"value": null, "help": "command run as a dictation starts"},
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
        #expect(config.say.character.value == "Upbeat and dry.")
        #expect(config.say.character.isDefault)
        #expect(config.say.character.max == 500)
        #expect(config.listen.key.value == "right-command")
        #expect(config.listen.key.choices.map(\.label) == ["Right Command", "Right Option"])
        #expect(config.listen.language.choices.map(\.id) == ["english", "any"])
        #expect(config.listen.sounds.value == true)
        #expect(config.listen.volume.choices == [0, 10, 20, 30, 50, 100])
        #expect(config.listen.onStart.value == nil)
        #expect(config.listen.history.help.hasPrefix("keeps"))
    }

    @Test func anOnStartCommandIsAString() throws {
        let json = sampleConfig.replacingOccurrences(of: #""on_start": {"value": null"#, with: #""on_start": {"value": "voice hush""#)
        #expect(try Config.decode(json).listen.onStart.value == "voice hush")
    }

    @Test func aCharacterOfYourOwnIsNotTheDefault() throws {
        let json = sampleConfig.replacingOccurrences(of: #""character": {"value": "Upbeat and dry.""#, with: #""character": {"value": "Calm.""#)
        let character = try Config.decode(json).say.character
        #expect(character.value == "Calm.")
        #expect(!character.isDefault)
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
        #expect(Change.character("Calm.").arguments == ["config", "set", "character", "Calm."])
        #expect(Change.character("").arguments == ["config", "set", "character", ""])
        #expect(Change.listenKey("right-option").arguments == ["config", "set", "listen.key", "right-option"])
        #expect(Change.listenLanguage("any").arguments == ["config", "set", "listen.language", "any"])
        #expect(Change.listenSounds(false).arguments == ["config", "set", "listen.sounds", "false"])
        #expect(Change.listenVolume(0).arguments == ["config", "set", "listen.volume", "0"])
        #expect(Change.listenOnStart("voice hush").arguments == ["config", "set", "listen.on_start", "voice hush"])
        #expect(Change.listenOnStart("").arguments == ["config", "set", "listen.on_start", ""])
        #expect(Change.listenHistory(true).arguments == ["config", "set", "listen.history", "true"])
    }
}
