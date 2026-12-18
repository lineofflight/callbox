import Foundation
import Testing
@testable import CallboxMenuBarKit

/// As callbox prints it on a Mac: no language among dictation's, as one
/// model hears every language there.
let sampleConfig = """
{
  "file": "~/.config/callbox/config.toml",
  "speech": {
    "voice": {"value": "vera", "help": "The voice that speaks agents' replies, in every language.", "choices": [
      {"id": "alba", "name": "Alba", "language": "English", "gender": "female"},
      {"id": "vera", "name": "Vera", "language": "English", "gender": "female"},
      {"id": "estelle", "name": "Estelle", "language": "French", "gender": "female"},
      {"id": "me", "name": "me", "language": null, "gender": null}]},
    "volume": {"value": 0.8, "help": "How loud the voice speaks, under your Mac's own volume.", "min": 0.1, "max": 1.0, "step": 0.05},
    "quiet_hours": {"value": "22:00-07:00", "help": "Hours when agents are muted, every day."},
    "character": {"value": "Upbeat and dry.", "help": "How your agents sound.", "default": "Upbeat and dry.", "max": 500}
  },
  "dictation": {
    "key": {"value": "right-command", "help": "tap or hold to dictate", "choices": [{"id": "right-command", "label": "Right Command"}, {"id": "right-option", "label": "Right Option"}]},
    "sounds": {"value": true, "help": "a sound as dictation starts and stops"},
    "background": {"volume": {"value": 30, "help": "how loud the Mac's other sound plays while you dictate, as a percentage of your volume", "min": 0, "max": 100, "step": 5}},
    "history": {"value": true, "help": "keeps the last 10 for callbox history; off forgets them"},
    "builtin_vocabulary": {"value": true, "help": "knows names such as Vercel and Netlify"},
    "learn_vocabulary": {"value": false, "help": "reads AGENTS.md and README.md locally (macOS 26 or higher)"},
    "apps": {"value": ["Herdr", "Zed"], "help": "only type into these apps"}
  }
}
"""

@Suite struct SettingsTests {
    @Test func theSnapshotIsDecoded() throws {
        let config = try Config.decode(sampleConfig)
        #expect(config.file == "~/.config/callbox/config.toml")
        #expect(config.speech.voice.value == "vera")
        #expect(config.speech.voice.choices.count == 4)
        #expect(config.speech.voice.choices[3].language == nil)
        #expect(config.speech.volume.value == 0.8)
        #expect(config.speech.volume.step == 0.05)
        #expect(config.dictation.key.value == "right-command")
        #expect(config.dictation.key.choices.map(\.label) == ["Right Command", "Right Option"])
        #expect(config.dictation.sounds.value == true)
        #expect(config.dictation.background.volume.value == 30)
        #expect(config.dictation.background.volume.range == 0...100)
        #expect(config.dictation.background.volume.step == 5)
        #expect(config.dictation.history.help.hasPrefix("keeps"))
        #expect(config.dictation.builtinVocabulary?.value == true)
        #expect(config.dictation.learnVocabulary?.value == false)
        #expect(config.dictation.learnVocabulary?.help.contains("AGENTS.md") == true)
    }

    /// A callbox from before it learned vocabularies offers no such
    /// setting.
    @Test func learningAVocabularyIsOfferedOnlyByACallboxThatCan() throws {
        let older = sampleConfig.replacingOccurrences(of: "\"learn_vocabulary\"", with: "\"other\"")
        #expect(try Config.decode(older).dictation.learnVocabulary == nil)
    }

    /// Nor did one from before it knew any names.
    @Test func theBuiltInVocabularyIsOfferedOnlyByACallboxThatHasOne() throws {
        let older = sampleConfig.replacingOccurrences(of: "\"builtin_vocabulary\"", with: "\"other\"")
        #expect(try Config.decode(older).dictation.builtinVocabulary == nil)
    }

    /// Apple's on-device model, which learns, came with macOS 26.
    @Test func learningAVocabularyNeedsDictationOnAndMacOS26() {
        #expect(learnVocabularyNote == "macOS 26 or higher")
        #expect(learnVocabularyEnabled(dictationOn: true, supported: true))
        #expect(!learnVocabularyEnabled(dictationOn: true, supported: false))
        #expect(!learnVocabularyEnabled(dictationOn: false, supported: true))
    }

    /// The apps dictation types into, none from a callbox before the
    /// command offered them.
    @Test func dictationsAppsAreOfferedOnlyByACallboxThatHasThem() throws {
        let apps = try Config.decode(sampleConfig).dictation.apps
        #expect(apps?.value == ["Herdr", "Zed"])
        #expect(apps?.help == "only type into these apps")
        let older = sampleConfig.replacingOccurrences(of: "\"apps\"", with: "\"other\"")
        #expect(try Config.decode(older).dictation.apps == nil)
    }

    /// Each app once, however it is cased, as callbox compares them, and
    /// never Callbox, which live mode passes over.
    @Test func anAppIsAddedOnceAndCallboxNever() {
        #expect(adding(["Zed", "Safari"], to: ["Herdr"]) == ["Herdr", "Zed", "Safari"])
        #expect(adding(["herdr", " Zed ", "ZED"], to: ["Herdr"]) == ["Herdr", "Zed"])
        #expect(adding(["Callbox", "callbox", "", "  "], to: ["Herdr"]) == ["Herdr"])
    }

    @Test func anAppIsRemovedAndTheOthersKeepTheirOrder() {
        #expect(removing("Zed", from: ["Herdr", "Zed", "Safari"]) == ["Herdr", "Safari"])
        #expect(removing("herdr", from: ["Herdr"]) == [])
        #expect(removing("Mail", from: ["Herdr"]) == ["Herdr"])
    }

    /// The name callbox knows an app by is its bundle's, without `.app`.
    @Test func anAppPickedIsNamedByItsBundle() {
        #expect(appName(URL(fileURLWithPath: "/Applications/Herdr.app")) == "Herdr")
        #expect(appName(URL(fileURLWithPath: "/Applications/Visual Studio Code.app", isDirectory: true)) == "Visual Studio Code")
        #expect(appName(URL(fileURLWithPath: "/Applications/Foo 2.1.app")) == "Foo 2.1")
        #expect(appName(URL(fileURLWithPath: "/Applications/Utilities")) == nil)
    }

    /// Where an app is, for its icon: your own Applications folder after
    /// the Mac's, then the system's; nil where none has it.
    @Test func anAppIsLookedForInTheApplicationsFolders() {
        let there: Set = ["/Users/me/Applications/Zed.app", "/System/Applications/Utilities/Terminal.app", "/Applications/Herdr.app", "/Users/me/Applications/Herdr.app"]
        let locate = { locateApp($0, home: "/Users/me", exists: there.contains) }
        #expect(locate("Herdr") == "/Applications/Herdr.app")
        #expect(locate("Zed") == "/Users/me/Applications/Zed.app")
        #expect(locate("Terminal") == "/System/Applications/Utilities/Terminal.app")
        #expect(locate("Mail") == nil)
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

    /// Quiet hours are a window of the day, in minutes, or none; a callbox
    /// from before them has none to offer.
    @Test func quietHoursAreAWindowOfTheDayOrOff() throws {
        let hours = try Config.decode(sampleConfig).speech.quietHours
        #expect(hours?.hours == QuietHours(start: 22 * 60, end: 7 * 60))
        #expect(QuietHours.night.written == "22:00-07:00")
        #expect(QuietHours(start: 9 * 60 + 5, end: 17 * 60 + 30).written == "09:05-17:30")
        #expect(QuietHours(written: "09:05-17:30") == QuietHours(start: 9 * 60 + 5, end: 17 * 60 + 30))
        for none in ["off", "", "22:00", "24:00-07:00", "22:60-07:00", "soon-07:00"] {
            #expect(QuietHours(written: none) == nil, "\(none)")
        }
        let off = sampleConfig.replacingOccurrences(of: "22:00-07:00", with: "off")
        #expect(try Config.decode(off).speech.quietHours?.hours == nil)
        let older = sampleConfig.replacingOccurrences(of: "\"quiet_hours\"", with: "\"other\"")
        #expect(try Config.decode(older).speech.quietHours == nil)
    }

    @Test func voicesAreSectionedByLanguageInOrderTheOwnOnesLast() throws {
        let config = try Config.decode(sampleConfig)
        let sections = voiceSections(config.speech.voice.choices)
        #expect(sections.map(\.title) == ["English", "French", "Your voices"])
        #expect(sections[0].voices.map(\.id) == ["alba", "vera"])
        #expect(sections[2].voices.map(\.id) == ["me"])
    }

    @Test func eachChangeIsAConfigSetCommand() {
        #expect(Change.speechVoice("vera").arguments == ["config", "set", "speech.voice", "vera"])
        #expect(Change.speechVolume(0.75).arguments == ["config", "set", "speech.volume", "0.75"])
        #expect(Change.speechVolume(0.8).arguments == ["config", "set", "speech.volume", "0.8"])
        #expect(Change.speechVolume(1).arguments == ["config", "set", "speech.volume", "1.0"])
        #expect(Change.speechQuietHours(.night).arguments == ["config", "set", "speech.quiet_hours", "22:00-07:00"])
        #expect(Change.speechQuietHours(nil).arguments == ["config", "set", "speech.quiet_hours", "off"])
        #expect(Change.dictationKey("right-option").arguments == ["config", "set", "dictation.key", "right-option"])
        #expect(Change.dictationSounds(false).arguments == ["config", "set", "dictation.sounds", "false"])
        #expect(Change.dictationBackgroundVolume(0).arguments == ["config", "set", "dictation.background.volume", "0"])
        #expect(Change.dictationHistory(true).arguments == ["config", "set", "dictation.history", "true"])
        #expect(Change.dictationBuiltinVocabulary(false).arguments == ["config", "set", "dictation.builtin_vocabulary", "false"])
        #expect(Change.dictationLearnVocabulary(true).arguments == ["config", "set", "dictation.learn_vocabulary", "true"])
        #expect(Change.dictationApps(["Herdr", "A/B, \"C\""]).arguments == ["config", "set", "dictation.apps", #"["Herdr","A/B, \"C\""]"#])
        #expect(Change.dictationApps([]).arguments == ["config", "set", "dictation.apps", "[]"])
    }
}
