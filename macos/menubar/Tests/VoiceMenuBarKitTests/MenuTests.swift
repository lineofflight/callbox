import Testing
@testable import VoiceMenuBarKit

@Suite struct MenuTests {
    func status(running: Bool = true, muted: Bool = false, listen: ListenState = .on) -> Status {
        Status(running: running, muted: muted, listen: listen)
    }

    let two = [
        Dictation(number: 1, at: 2, ago: "just now", text: "fix the test"),
        Dictation(number: 2, at: 1, ago: "4 min ago", text: "run it again"),
    ]

    /// Listen's switch is on Settings' You tab, not here.
    @Test func historyComesFirstThenMuteThenSettingsAndQuit() {
        let entries = menuEntries(status: status(), history: two, untilTime: nil)
        #expect(entries == [
            .disabled("Select to add to clipboard"),
            .separator,
            .dictation(number: 1, label: "fix the test"),
            .dictation(number: 2, label: "run it again"),
            .separator,
            .deleteHistory,
            .separator,
            .mute(choices: MuteChoice.plain, enabled: true),
            .separator,
            .settings,
            .quit,
        ])
    }

    @Test func noHistoryShowsNothingOfIt() {
        let entries = menuEntries(status: status(), history: [], untilTime: nil)
        #expect(entries.first == .mute(choices: MuteChoice.plain, enabled: true))
    }

    @Test func aLabelIsTheDictationOnOneLineCutShort() {
        let long = Dictation(number: 1, at: 0, ago: "", text: String(repeating: "word ", count: 20))
        let entries = menuEntries(status: status(), history: [long], untilTime: nil)
        guard case .dictation(_, let label) = entries[2] else {
            Issue.record("no dictation")
            return
        }
        #expect(label.count == 50)
        #expect(label.hasSuffix("…"))
    }

    @Test func mutedOffersUnmute() {
        let entries = menuEntries(status: status(muted: true), history: [], untilTime: nil)
        #expect(entries[0] == .unmute)
    }

    @Test func notRunningDisablesMuteAndSaysSo() {
        for status in [status(running: false), nil] {
            let entries = menuEntries(status: status, history: two, untilTime: nil)
            #expect(entries[7] == .disabled("Voice is not running"))
            #expect(entries[8] == .mute(choices: MuteChoice.plain, enabled: false))
            #expect(entries.suffix(3) == [.separator, .settings, .quit])
        }
    }

    @Test func anActionStillRunningShowsAsALineAboveMute() {
        let entries = menuEntries(status: status(), history: two, untilTime: nil, pending: "deleting the history…")
        #expect(entries[6] == .separator)
        #expect(entries[7] == .disabled("deleting the history…"))
        #expect(entries[8] == .mute(choices: MuteChoice.plain, enabled: true))
        let none = menuEntries(status: status(), history: [], untilTime: nil, pending: "muting agents…")
        #expect(none[0] == .disabled("muting agents…"))
    }

    @Test func theMuteChoicesAreSpansThenUntilUnmutedWithATimeWhenThereIsOne() {
        #expect(MuteChoice.plain == [
            MuteChoice(title: "30 minutes", argument: "30m"),
            MuteChoice(title: "1 hour", argument: "1h"),
            MuteChoice(title: "Until unmuted", argument: nil),
        ])
        #expect(MuteChoice.choices(untilTime: "7:00") == [
            MuteChoice(title: "30 minutes", argument: "30m"),
            MuteChoice(title: "1 hour", argument: "1h"),
            MuteChoice(title: "Until 7:00", argument: "7:00"),
            MuteChoice(title: "Until unmuted", argument: nil),
        ])
        let entries = menuEntries(status: status(), history: [], untilTime: "7:00")
        #expect(entries[0] == .mute(choices: MuteChoice.choices(untilTime: "7:00"), enabled: true))
    }

    /// You's switch: on while listen is on or on its way, the rest of the
    /// tab grayed out while it is off.
    @Test func theDictationSwitchFollowsListen() {
        #expect(dictationSwitch(status: status(listen: .on), turning: nil) == DictationSwitch(on: true, enabled: true, note: nil))
        #expect(dictationSwitch(status: status(listen: .off), turning: nil) == DictationSwitch(on: false, enabled: true, note: nil))
        #expect(dictationSwitch(status: status(listen: .starting), turning: nil).on)
        #expect(dictationSwitch(status: status(listen: .starting), turning: nil).note == "Starting…")
    }

    @Test func itSaysWhatListenWaitsForOrWhyItStopped() {
        let waiting = dictationSwitch(status: status(listen: .waiting), turning: nil)
        #expect(waiting.on && waiting.enabled)
        #expect(waiting.note == "Waiting for macOS's permission; run voice start listen in a terminal to give it.")
        let failed = dictationSwitch(status: status(listen: .failed), turning: nil)
        #expect(!failed.on && failed.enabled)
        #expect(failed.note == "It could not start; voice status says why.")
    }

    @Test func itWaitsWhileTurning() {
        #expect(dictationSwitch(status: status(listen: .off), turning: true) == DictationSwitch(on: true, enabled: false, note: "Turning on…"))
        #expect(dictationSwitch(status: status(listen: .on), turning: false) == DictationSwitch(on: false, enabled: false, note: "Turning off…"))
    }

    @Test func notRunningItIsOffAndSaysSo() {
        for status in [status(running: false), nil] {
            #expect(dictationSwitch(status: status, turning: nil) == DictationSwitch(on: false, enabled: false, note: "Voice is not running."))
        }
    }
}
