import Foundation
import Testing
@testable import WooferMenuBarKit

@Suite struct MenuTests {
    func status(running: Bool = true, muted: Bool = false, dictation: DictationState = .on, live: Bool = false, recent: [MuteChoice] = [], quietUntil: String? = nil, mutedUntil: String? = nil, grants: Grants? = nil) -> Status {
        Status(running: running, muted: muted, dictation: dictation, live: live, recentMutes: recent, quietUntil: quietUntil, mutedUntil: mutedUntil, grants: grants)
    }

    let off = MenuEntry.live(LiveSwitch(on: false, enabled: true, subtitle: "Off"))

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
    func dropdown(status: Status?, history: [Dictation], pending: String? = nil, turningLive: Bool? = nil, updates: Bool = false) -> [MenuEntry] {
        menuEntries(status: status, history: history, pending: pending, turningLive: turningLive, updates: updates, now: at(12), calendar: calendar)
    }

    var plain: [MuteItem] { muteItems(recent: [], now: at(12), calendar: calendar) }

    let two = [
        Dictation(number: 1, at: 2, ago: "just now", text: "fix the test"),
        Dictation(number: 2, at: 1, ago: "4 min ago", text: "run it again"),
    ]

    /// Dictation's switch is on Settings' You tab, not here.
    @Test func liveModeComesFirstThenHistoryThenMuteThenSettingsAndQuit() {
        let entries = dropdown(status: status(), history: two)
        #expect(entries == [
            off,
            .separator,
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
            .checkForUpdates(enabled: false),
            .quit,
        ])
    }

    /// Whether or not woofer runs: the app updates itself.
    @Test func updatesAreCheckedForOnlyWhenTheAppCan() {
        for status in [status(), status(running: false), nil] {
            #expect(dropdown(status: status, history: [], updates: true).suffix(2) == [.checkForUpdates(enabled: true), .quit])
            #expect(dropdown(status: status, history: [], updates: false).suffix(2) == [.checkForUpdates(enabled: false), .quit])
        }
    }

    @Test func noHistoryShowsNothingOfIt() {
        let entries = dropdown(status: status(), history: [])
        #expect(entries.prefix(3) == [off, .separator, .mute(items: plain, enabled: true)])
    }

    @Test func aLabelIsTheDictationOnOneLineCutShort() {
        let long = Dictation(number: 1, at: 0, ago: "", text: String(repeating: "word ", count: 20))
        let entries = dropdown(status: status(), history: [long])
        guard case .dictation(_, let label) = entries[4] else {
            Issue.record("no dictation")
            return
        }
        #expect(label.count == 50)
        #expect(label.hasSuffix("…"))
    }

    @Test func mutedOffersUnmute() {
        let entries = dropdown(status: status(muted: true), history: [])
        #expect(entries[2...3] == [.disabled("Muted"), .unmute])
    }

    @Test func aTimedMuteSaysUntilWhenAboveUnmute() {
        let entries = dropdown(status: status(muted: true, mutedUntil: "14:30"), history: [])
        #expect(entries[2...3] == [.disabled("Muted until 14:30"), .unmute])
    }

    @Test func quietHoursSayUntilWhenAboveUnmute() {
        let entries = dropdown(status: status(muted: true, quietUntil: "07:00"), history: [])
        #expect(entries[2...3] == [.disabled("Quiet hours until 07:00"), .unmute])
    }

    /// Stopped, or `woofer status` not answering: each says which.
    @Test func notRunningOrNotAnsweringDisablesMuteAndSaysSo() {
        for (status, line) in [(status(running: false), "Woofer is not running"), (nil, "Can't reach Woofer")] {
            let entries = dropdown(status: status, history: two)
            #expect(entries[9] == .disabled(line))
            #expect(entries[10] == .mute(items: plain, enabled: false))
            #expect(entries.suffix(4) == [.separator, .settings, .checkForUpdates(enabled: false), .quit])
        }
    }

    @Test func anActionStillRunningShowsAsALineAboveMute() {
        let entries = dropdown(status: status(), history: two, pending: "deleting the history…")
        #expect(entries[8] == .separator)
        #expect(entries[9] == .disabled("deleting the history…"))
        #expect(entries[10] == .mute(items: plain, enabled: true))
        let none = dropdown(status: status(), history: [], pending: "muting agents…")
        #expect(none[2] == .disabled("muting agents…"))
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
        #expect(menu[2] == .mute(items: muteItems(recent: [], now: at(1), calendar: calendar), enabled: true))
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
        #expect(entries[2] == .mute(items: muteItems(recent: recent, now: at(12), calendar: calendar), enabled: true))
    }

    /// You's switch: on while dictation is on or on its way, the rest of the
    /// tab grayed out while it is off.
    @Test func theDictationSwitchFollowsDictation() {
        #expect(dictationSwitch(status: status(dictation: .on), turning: nil) == DictationSwitch(on: true, enabled: true, note: nil))
        #expect(dictationSwitch(status: status(dictation: .off), turning: nil) == DictationSwitch(on: false, enabled: true, note: nil))
        #expect(dictationSwitch(status: status(dictation: .starting), turning: nil).on)
        #expect(dictationSwitch(status: status(dictation: .starting), turning: nil).note == "Starting…")
    }

    /// The rows under it say what is missing, so it says nothing then.
    @Test func itSaysWhatDictationWaitsForOrWhyItStopped() {
        let missing = Grants(accessibility: false, microphone: .notAsked)
        #expect(dictationSwitch(status: status(dictation: .waiting, grants: missing), turning: nil) == DictationSwitch(on: true, enabled: true, note: nil))
        let unknown = dictationSwitch(status: status(dictation: .waiting), turning: nil)
        #expect(unknown == DictationSwitch(on: true, enabled: true, note: "Waiting for macOS's permission."))
        let both = Grants(accessibility: true, microphone: .granted)
        #expect(dictationSwitch(status: status(dictation: .waiting, grants: both), turning: nil).note == "Start Woofer again to use its new permissions.")
        let failed = dictationSwitch(status: status(dictation: .failed), turning: nil)
        #expect(!failed.on && failed.enabled)
        #expect(failed.note == "It could not start; woofer status says why.")
    }

    @Test func itWaitsWhileTurning() {
        #expect(dictationSwitch(status: status(dictation: .off), turning: true) == DictationSwitch(on: true, enabled: false, note: "Turning on…"))
        #expect(dictationSwitch(status: status(dictation: .on), turning: false) == DictationSwitch(on: false, enabled: false, note: "Turning off…"))
    }

    @Test func notRunningItIsOffAndSaysSo() {
        for status in [status(running: false), nil] {
            #expect(dictationSwitch(status: status, turning: nil) == DictationSwitch(on: false, enabled: false, note: "Woofer is not running."))
        }
    }

    /// Live Mode's switch, at the top: on while dictation listens in live
    /// mode, the line under it saying so.
    @Test func theLiveSwitchFollowsLiveMode() {
        #expect(liveSwitch(status: status(live: true), turning: nil) == LiveSwitch(on: true, enabled: true, subtitle: "Listening"))
        #expect(liveSwitch(status: status(live: false), turning: nil) == LiveSwitch(on: false, enabled: true, subtitle: "Off"))
        #expect(menuEntries(status: status(live: true), history: two).first == .live(LiveSwitch(on: true, enabled: true, subtitle: "Listening")))
    }

    /// Turned on or off by the key or `woofer live`, as `woofer now`
    /// says, with the menu open: the status changes in that alone, and
    /// so does the menu, which redraws the switch in place.
    @Test func liveModeTurnedElsewhereChangesTheSwitchAlone() {
        let recent = [MuteChoice(title: "45 minutes", argument: "45m")]
        let was = status(recent: recent)
        let now = was.with(live: true)
        #expect(now == status(live: true, recent: recent))
        let before = menuEntries(status: was, history: two)
        let after = menuEntries(status: now, history: two)
        #expect(after.first == .live(LiveSwitch(on: true, enabled: true, subtitle: "Listening")))
        #expect(onlyLiveChanged(before, after))
        #expect(!onlyLiveChanged(before, before), "nothing changed")
        #expect(!onlyLiveChanged(before, menuEntries(status: now, history: [])))
    }

    /// Flipped, the switch is held until `woofer live` answers, then
    /// free again at once, where it was flipped to, unless that failed:
    /// not after the next read of the status.
    @Test func theLiveSwitchIsFreeOnceWooferAnswers() {
        let on = answered(status(), live: true, failed: false)
        #expect(on == status(live: true))
        #expect(liveSwitch(status: on, turning: nil) == LiveSwitch(on: true, enabled: true, subtitle: "Listening"))
        #expect(answered(status(live: true), live: false, failed: false) == status(live: false))
        #expect(answered(status(), live: true, failed: true) == status())
        #expect(answered(nil, live: true, failed: false) == nil)
    }

    @Test func liveModeWaitsForDictation() {
        for state in [DictationState.off, .failed] {
            #expect(liveSwitch(status: status(dictation: state), turning: nil) == LiveSwitch(on: false, enabled: false, subtitle: "Dictation is off"), "\(state)")
        }
        #expect(liveSwitch(status: status(dictation: .starting), turning: nil) == LiveSwitch(on: false, enabled: false, subtitle: "Dictation is starting"))
        #expect(liveSwitch(status: status(dictation: .waiting), turning: nil) == LiveSwitch(on: false, enabled: false, subtitle: "Needs permissions"))
    }

    /// While dictation waits, a line under Live Mode names what it waits
    /// for, and opens You.
    @Test func waitingForPermissionsOffersToGrantThem() {
        let held = MenuEntry.live(LiveSwitch(on: false, enabled: false, subtitle: "Needs permissions"))
        let cases: [(Grants?, macOS27: Bool, title: String)] = [
            (Grants(accessibility: true, microphone: .notAsked), false, "Grant Microphone permission…"),
            (Grants(accessibility: true, microphone: .denied), true, "Grant Microphone permission…"),
            (Grants(accessibility: false, microphone: .granted), false, "Grant Accessibility permission…"),
            (Grants(accessibility: false, microphone: .granted), true, "Grant Device Control & Data Access…"),
            (Grants(accessibility: false, microphone: .notAsked), true, "Grant dictation permissions…"),
            (nil, false, "Grant dictation permissions…"),
            // All there, but not seen yet: You says what to do.
            (Grants(accessibility: true, microphone: .granted), false, "Check dictation permissions…"),
        ]
        for (grants, macOS27, title) in cases {
            let waiting = status(dictation: .waiting, grants: grants)
            let entries = menuEntries(status: waiting, history: two, macOS27: macOS27, now: at(12), calendar: calendar)
            #expect(entries.prefix(5) == [held, .separator, .permissions(title: title), .separator, .disabled("Add to clipboard")])
        }
    }

    @Test func onlyWaitingOffersToGrantPermissions() {
        let missing = Grants(accessibility: false, microphone: .denied)
        for state in [DictationState.off, .starting, .on, .failed] {
            for entry in dropdown(status: status(dictation: state, grants: missing), history: two) {
                if case .permissions = entry { Issue.record("offered while \(state)") }
            }
        }
    }

    @Test func theLiveSwitchIsHeldWhileTurning() {
        #expect(liveSwitch(status: status(), turning: true) == LiveSwitch(on: true, enabled: false, subtitle: "Turning on…"))
        #expect(liveSwitch(status: status(live: true), turning: false) == LiveSwitch(on: false, enabled: false, subtitle: "Turning off…"))
        let entries = menuEntries(status: status(), history: [], turningLive: true)
        #expect(entries.first == .live(LiveSwitch(on: true, enabled: false, subtitle: "Turning on…")))
    }

    /// Why is said once, on the line below, not under Live Mode too.
    @Test func notRunningOrNotAnsweringLiveModeIsJustOff() {
        let held = LiveSwitch(on: false, enabled: false, subtitle: "Off")
        for (status, line) in [(status(running: false), "Woofer is not running"), (nil, "Can't reach Woofer")] {
            #expect(liveSwitch(status: status, turning: nil) == held)
            #expect(dropdown(status: status, history: []).prefix(3) == [.live(held), .separator, .disabled(line)])
        }
    }
}
