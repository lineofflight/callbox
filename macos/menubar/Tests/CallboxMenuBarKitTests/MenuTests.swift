import Testing
@testable import CallboxMenuBarKit

@Suite struct MenuTests {
    func status(running: Bool = true, muted: Bool = false, dictation: DictationState = .on, recent: [MuteChoice] = [], quietUntil: String? = nil, mutedUntil: String? = nil) -> Status {
        Status(running: running, muted: muted, dictation: dictation, recentMutes: recent, quietUntil: quietUntil, mutedUntil: mutedUntil)
    }

    let plain = muteItems(recent: [])

    let two = [
        Dictation(number: 1, at: 2, ago: "just now", text: "fix the test"),
        Dictation(number: 2, at: 1, ago: "4 min ago", text: "run it again"),
    ]

    /// Dictation's switch is on Settings' You tab, not here.
    @Test func historyComesFirstThenMuteThenSettingsAndQuit() {
        let entries = menuEntries(status: status(), history: two)
        #expect(entries == [
            .disabled("Add to clipboard"),
            .separator,
            .dictation(number: 1, label: "fix the test"),
            .dictation(number: 2, label: "run it again"),
            .separator,
            .deleteHistory,
            .separator,
            .mute(items: plain, enabled: true),
            .separator,
            .settings,
            .quit,
        ])
    }

    @Test func noHistoryShowsNothingOfIt() {
        let entries = menuEntries(status: status(), history: [])
        #expect(entries.first == .mute(items: plain, enabled: true))
    }

    @Test func aLabelIsTheDictationOnOneLineCutShort() {
        let long = Dictation(number: 1, at: 0, ago: "", text: String(repeating: "word ", count: 20))
        let entries = menuEntries(status: status(), history: [long])
        guard case .dictation(_, let label) = entries[2] else {
            Issue.record("no dictation")
            return
        }
        #expect(label.count == 50)
        #expect(label.hasSuffix("…"))
    }

    @Test func mutedOffersUnmute() {
        let entries = menuEntries(status: status(muted: true), history: [])
        #expect(entries.prefix(2) == [.disabled("Muted"), .unmute])
    }

    @Test func aTimedMuteSaysUntilWhenAboveUnmute() {
        let entries = menuEntries(status: status(muted: true, mutedUntil: "14:30"), history: [])
        #expect(entries.prefix(2) == [.disabled("Muted until 14:30"), .unmute])
    }

    /// The icon is dimmed while a running callbox is muted, by the user
    /// or by quiet hours.
    @Test func theIconIsDimmedWhileMuted() {
        #expect(iconDimmed(status: status(muted: true)))
        #expect(iconDimmed(status: status(muted: true, quietUntil: "07:00")))
        #expect(!iconDimmed(status: status()))
        #expect(!iconDimmed(status: status(running: false, muted: true)))
        #expect(!iconDimmed(status: nil))
    }

    @Test func quietHoursSayUntilWhenAboveUnmute() {
        let entries = menuEntries(status: status(muted: true, quietUntil: "07:00"), history: [])
        #expect(entries.prefix(2) == [.disabled("Quiet hours until 07:00"), .unmute])
    }

    @Test func notRunningDisablesMuteAndSaysSo() {
        for status in [status(running: false), nil] {
            let entries = menuEntries(status: status, history: two)
            #expect(entries[7] == .disabled("Callbox is not running"))
            #expect(entries[8] == .mute(items: plain, enabled: false))
            #expect(entries.suffix(3) == [.separator, .settings, .quit])
        }
    }

    @Test func anActionStillRunningShowsAsALineAboveMute() {
        let entries = menuEntries(status: status(), history: two, pending: "deleting the history…")
        #expect(entries[6] == .separator)
        #expect(entries[7] == .disabled("deleting the history…"))
        #expect(entries[8] == .mute(items: plain, enabled: true))
        let none = menuEntries(status: status(), history: [], pending: "muting agents…")
        #expect(none[0] == .disabled("muting agents…"))
    }

    /// Before any is remembered: 15 minutes and 1 hour, then one asking
    /// for a time, and until unmuted under a separator.
    @Test func theMuteSubmenuOffersSpansATimeAndUntilUnmuted() {
        #expect(plain == [
            .choice(MuteChoice(title: "15 minutes", argument: "15m")),
            .choice(MuteChoice(title: "1 hour", argument: "1h")),
            .untilTime,
            .separator,
            .untilUnmuted,
        ])
    }

    /// The last ones asked for come first, the usual ones after, each
    /// once, 5 in all.
    @Test func theLastMutesAskedForComeFirst() {
        let recent = [
            MuteChoice(title: "45 minutes", argument: "45m"),
            MuteChoice(title: "1 hour", argument: "1h"),
        ]
        #expect(muteItems(recent: recent) == [
            .choice(MuteChoice(title: "45 minutes", argument: "45m")),
            .choice(MuteChoice(title: "1 hour", argument: "1h")),
            .choice(MuteChoice(title: "15 minutes", argument: "15m")),
            .untilTime,
            .separator,
            .untilUnmuted,
        ])
        let five = ["2h", "3h", "4h", "5h", "6h"].map { MuteChoice(title: $0, argument: $0) }
        #expect(Array(muteItems(recent: five).prefix(6)) == five.map(MuteItem.choice) + [.untilTime])
        let entries = menuEntries(status: status(recent: recent), history: [])
        #expect(entries[0] == .mute(items: muteItems(recent: recent), enabled: true))
    }

    /// You's switch: on while dictation is on or on its way, the rest of the
    /// tab grayed out while it is off.
    @Test func theDictationSwitchFollowsDictation() {
        #expect(dictationSwitch(status: status(dictation: .on), turning: nil) == DictationSwitch(on: true, enabled: true, note: nil))
        #expect(dictationSwitch(status: status(dictation: .off), turning: nil) == DictationSwitch(on: false, enabled: true, note: nil))
        #expect(dictationSwitch(status: status(dictation: .starting), turning: nil).on)
        #expect(dictationSwitch(status: status(dictation: .starting), turning: nil).note == "Starting…")
    }

    @Test func itSaysWhatDictationWaitsForOrWhyItStopped() {
        let waiting = dictationSwitch(status: status(dictation: .waiting), turning: nil)
        #expect(waiting.on && waiting.enabled)
        #expect(waiting.note == "Waiting for macOS's permission; run callbox dictation on in a terminal to give it.")
        let failed = dictationSwitch(status: status(dictation: .failed), turning: nil)
        #expect(!failed.on && failed.enabled)
        #expect(failed.note == "It could not start; callbox status says why.")
    }

    @Test func itWaitsWhileTurning() {
        #expect(dictationSwitch(status: status(dictation: .off), turning: true) == DictationSwitch(on: true, enabled: false, note: "Turning on…"))
        #expect(dictationSwitch(status: status(dictation: .on), turning: false) == DictationSwitch(on: false, enabled: false, note: "Turning off…"))
    }

    @Test func notRunningItIsOffAndSaysSo() {
        for status in [status(running: false), nil] {
            #expect(dictationSwitch(status: status, turning: nil) == DictationSwitch(on: false, enabled: false, note: "Callbox is not running."))
        }
    }
}
