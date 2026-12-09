import Foundation
import Testing
@testable import CallboxMenuBarKit

@Suite struct MenuTests {
    func status(running: Bool = true, muted: Bool = false, dictation: DictationState = .on, recent: [MuteChoice] = [], quietUntil: String? = nil, mutedUntil: String? = nil) -> Status {
        Status(running: running, muted: muted, dictation: dictation, recentMutes: recent, quietUntil: quietUntil, mutedUntil: mutedUntil)
    }

    /// A calendar no machine's settings move.
    let calendar: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }()

    func at(_ hour: Int, _ minute: Int = 0) -> Date {
        calendar.date(from: DateComponents(year: 2026, month: 12, day: 9, hour: hour, minute: minute))!
    }

    /// The dropdown at noon.
    func dropdown(status: Status?, history: [Dictation], pending: String? = nil) -> [MenuEntry] {
        menuEntries(status: status, history: history, pending: pending, now: at(12), calendar: calendar)
    }

    var plain: [MuteItem] { muteItems(recent: [], now: at(12), calendar: calendar) }

    let two = [
        Dictation(number: 1, at: 2, ago: "just now", text: "fix the test"),
        Dictation(number: 2, at: 1, ago: "4 min ago", text: "run it again"),
    ]

    /// Dictation's switch is on Settings' You tab, not here.
    @Test func historyComesFirstThenMuteThenSettingsAndQuit() {
        let entries = dropdown(status: status(), history: two)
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
        let entries = dropdown(status: status(), history: [])
        #expect(entries.first == .mute(items: plain, enabled: true))
    }

    @Test func aLabelIsTheDictationOnOneLineCutShort() {
        let long = Dictation(number: 1, at: 0, ago: "", text: String(repeating: "word ", count: 20))
        let entries = dropdown(status: status(), history: [long])
        guard case .dictation(_, let label) = entries[2] else {
            Issue.record("no dictation")
            return
        }
        #expect(label.count == 50)
        #expect(label.hasSuffix("…"))
    }

    @Test func mutedOffersUnmute() {
        let entries = dropdown(status: status(muted: true), history: [])
        #expect(entries.prefix(2) == [.disabled("Muted"), .unmute])
    }

    @Test func aTimedMuteSaysUntilWhenAboveUnmute() {
        let entries = dropdown(status: status(muted: true, mutedUntil: "14:30"), history: [])
        #expect(entries.prefix(2) == [.disabled("Muted until 14:30"), .unmute])
    }

    @Test func quietHoursSayUntilWhenAboveUnmute() {
        let entries = dropdown(status: status(muted: true, quietUntil: "07:00"), history: [])
        #expect(entries.prefix(2) == [.disabled("Quiet hours until 07:00"), .unmute])
    }

    @Test func notRunningDisablesMuteAndSaysSo() {
        for status in [status(running: false), nil] {
            let entries = dropdown(status: status, history: two)
            #expect(entries[7] == .disabled("Callbox is not running"))
            #expect(entries[8] == .mute(items: plain, enabled: false))
            #expect(entries.suffix(3) == [.separator, .settings, .quit])
        }
    }

    @Test func anActionStillRunningShowsAsALineAboveMute() {
        let entries = dropdown(status: status(), history: two, pending: "deleting the history…")
        #expect(entries[6] == .separator)
        #expect(entries[7] == .disabled("deleting the history…"))
        #expect(entries[8] == .mute(items: plain, enabled: true))
        let none = dropdown(status: status(), history: [], pending: "muting agents…")
        #expect(none[0] == .disabled("muting agents…"))
    }

    /// Before any is remembered, by day: 5 minutes and 1 hour, then one
    /// asking for a time, and until unmuted under a separator.
    @Test func theMuteSubmenuOffersSpansATimeAndUntilUnmuted() {
        #expect(plain == [
            .choice(MuteChoice(title: "5 minutes", argument: "5m")),
            .choice(MuteChoice(title: "1 hour", argument: "1h")),
            .untilTime,
            .separator,
            .untilUnmuted,
        ])
    }

    /// From 18:00 to 05:00 it also offers until morning.
    @Test func eveningAndNightOfferUntilMorning() {
        for now in [at(18), at(23, 59), at(1), at(4, 59)] {
            #expect(muteItems(recent: [], now: now, calendar: calendar) == [
                .choice(MuteChoice(title: "5 minutes", argument: "5m")),
                .choice(MuteChoice(title: "1 hour", argument: "1h")),
                .choice(MuteChoice(title: "Until morning", argument: "08:00")),
                .untilTime,
                .separator,
                .untilUnmuted,
            ])
        }
        for now in [at(5), at(17, 59)] {
            #expect(muteItems(recent: [], now: now, calendar: calendar) == plain)
        }
        let menu = menuEntries(status: status(), history: [], now: at(1), calendar: calendar)
        #expect(menu[0] == .mute(items: muteItems(recent: [], now: at(1), calendar: calendar), enabled: true))
    }

    /// The last ones asked for come first, the usual ones after, each
    /// once, 5 in all.
    @Test func theLastMutesAskedForComeFirst() {
        let recent = [
            MuteChoice(title: "45 minutes", argument: "45m"),
            MuteChoice(title: "1 hour", argument: "1h"),
        ]
        #expect(muteItems(recent: recent, now: at(12), calendar: calendar) == [
            .choice(MuteChoice(title: "45 minutes", argument: "45m")),
            .choice(MuteChoice(title: "1 hour", argument: "1h")),
            .choice(MuteChoice(title: "5 minutes", argument: "5m")),
            .untilTime,
            .separator,
            .untilUnmuted,
        ])
        let five = ["2h", "3h", "4h", "5h", "6h"].map { MuteChoice(title: $0, argument: $0) }
        #expect(Array(muteItems(recent: five, now: at(23), calendar: calendar).prefix(6)) == five.map(MuteItem.choice) + [.untilTime])
        let entries = dropdown(status: status(recent: recent), history: [])
        #expect(entries[0] == .mute(items: muteItems(recent: recent, now: at(12), calendar: calendar), enabled: true))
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
