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

    @Test func historyComesFirstThenTheSwitchesThenSettingsAndQuit() {
        let entries = menuEntries(status: status(), history: two, untilTime: nil)
        #expect(entries == [
            .disabled("Click a dictation to copy it"),
            .separator,
            .dictation(number: 1, label: "fix the test"),
            .dictation(number: 2, label: "run it again"),
            .separator,
            .deleteHistory,
            .separator,
            .mute(choices: MuteChoice.plain, enabled: true),
            .listen(turnOn: false, enabled: true),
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

    @Test func listenOffOffersTurningItOn() {
        for state in [ListenState.off, .failed] {
            let entries = menuEntries(status: status(listen: state), history: [], untilTime: nil)
            #expect(entries[1] == .listen(turnOn: true, enabled: true), "\(state)")
        }
        for state in [ListenState.on, .starting, .waiting] {
            let entries = menuEntries(status: status(listen: state), history: [], untilTime: nil)
            #expect(entries[1] == .listen(turnOn: false, enabled: true), "\(state)")
        }
    }

    @Test func notRunningDisablesTheSwitchesAndSaysSo() {
        for status in [status(running: false), nil] {
            let entries = menuEntries(status: status, history: two, untilTime: nil)
            #expect(entries[7] == .disabled("voice is not running"))
            #expect(entries[8] == .mute(choices: MuteChoice.plain, enabled: false))
            #expect(entries[9] == .listen(turnOn: true, enabled: false))
            #expect(entries.suffix(3) == [.separator, .settings, .quit])
        }
    }

    @Test func anActionStillRunningShowsAsALineAboveTheSwitches() {
        let entries = menuEntries(status: status(), history: two, untilTime: nil, pending: "turning listen on…")
        #expect(entries[6] == .separator)
        #expect(entries[7] == .disabled("turning listen on…"))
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
}
