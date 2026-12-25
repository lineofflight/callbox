import Foundation
import Testing
@testable import WooferMenuBarKit

@Suite struct GrantsTests {
    static let microphones: [MicrophoneGrant] = [.granted, .notAsked, .denied, .restricted]

    func status(_ dictation: DictationState, _ grants: Grants?, running: Bool = true) -> Status {
        Status(running: running, muted: false, dictation: dictation, grants: grants)
    }

    func json(_ grants: String) -> String {
        #"{"daemon": {"version": "0.1.0", "pid": 1, "speech": {"state": "on"}, "dictation": {"state": "waiting", "detail": "waiting for the Microphone"}\#(grants)}, "speech": null}"#
    }

    @Test func theGrantsAreDecodedAsTheDaemonNamesThem() throws {
        for (word, microphone) in [("granted", MicrophoneGrant.granted), ("not-asked", .notAsked), ("denied", .denied), ("restricted", .restricted)] {
            for accessibility in [true, false] {
                let status = try Status.decode(json(#", "grants": {"accessibility": \#(accessibility), "microphone": "\#(word)"}"#))
                #expect(status.grants == Grants(accessibility: accessibility, microphone: microphone))
            }
        }
    }

    /// None off a Mac, with woofer not running, or in a word this menu bar
    /// does not know: the rest of the status is read all the same.
    @Test func aStatusWithoutGrantsHasNone() throws {
        for grants in ["", #", "grants": null"#, #", "grants": {"accessibility": true, "microphone": "someday"}"#] {
            let status = try Status.decode(json(grants))
            #expect(status.grants == nil)
            #expect(status.dictation == .waiting)
        }
        #expect(try Status.decode(#"{"daemon": null, "speech": null}"#).grants == nil)
    }

    @Test func liveModeTurningKeepsTheGrants() {
        let grants = Grants(accessibility: true, microphone: .denied)
        #expect(status(.on, grants).with(live: true).grants == grants)
    }

    /// What is granted shows beside what is missing, the Microphone first.
    @Test func bothPermissionsShowWhileOneIsMissing() {
        let rows = permissionRows(status: status(.waiting, Grants(accessibility: false, microphone: .granted)))
        #expect(rows.map(\.permission) == [.microphone, .accessibility])
        #expect(rows.map(\.granted) == [true, false])
        #expect(rows.map(\.words) == ["Granted", "Not granted"])
        #expect(rows[0].button == nil)
    }

    /// Each as macOS has it, whatever the other is.
    @Test(arguments: microphones, [true, false])
    func eachPermissionSaysHowItIsAndWhatGivesIt(microphone: MicrophoneGrant, accessibility: Bool) {
        let rows = permissionRows(status: status(.waiting, Grants(accessibility: accessibility, microphone: microphone)))
        let pane = "x-apple.systempreferences:com.apple.preference.security?Privacy_"
        let first = switch microphone {
        case .granted:
            PermissionRow(permission: .microphone, granted: true, words: "Granted", button: nil)
        case .notAsked:
            PermissionRow(permission: .microphone, granted: false, words: "Not granted", button: PermissionButton(title: "Allow", asks: .microphone, opens: nil))
        case .denied:
            PermissionRow(permission: .microphone, granted: false, words: "Not granted", button: PermissionButton(title: "Open Settings", asks: nil, opens: URL(string: pane + "Microphone")))
        case .restricted:
            PermissionRow(permission: .microphone, granted: false, words: "Restricted on this Mac", button: nil)
        }
        let second = accessibility
            ? PermissionRow(permission: .accessibility, granted: true, words: "Granted", button: nil)
            : PermissionRow(permission: .accessibility, granted: false, words: "Not granted", button: PermissionButton(title: "Open Settings", asks: .accessibility, opens: URL(string: pane + "Accessibility")))
        #expect(rows == [first, second])
    }

    /// macOS 27 names Accessibility's pane anew; its address stays, as the
    /// rows above open it.
    @Test func eachPermissionIsNamedAsSystemSettingsNamesIt() {
        #expect(Permission.accessibility.title(macOS27: false) == "Accessibility")
        #expect(Permission.accessibility.title(macOS27: true) == "Device Control & Data Access")
        for macOS27 in [false, true] {
            #expect(Permission.microphone.title(macOS27: macOS27) == "Microphone")
            #expect(permissionsHelp(macOS27: macOS27).contains(Permission.accessibility.title(macOS27: macOS27)))
        }
        #expect(permissionsHelp(macOS27: false) == "The Microphone to hear you, Accessibility to watch the key and type.")
    }

    /// Only while dictation is on or on its way, and only while one is
    /// missing or dictation still waits.
    @Test func thePermissionsShowOnlyWhenTheyMatter() {
        for state in [DictationState.off, .starting, .on, .waiting, .failed] {
            for microphone in Self.microphones {
                for accessibility in [true, false] {
                    let grants = Grants(accessibility: accessibility, microphone: microphone)
                    let missing = !accessibility || microphone != .granted
                    let shows = state == .waiting || (state.isOn && missing)
                    #expect(permissionRows(status: status(state, grants)).isEmpty == !shows, "\(state) \(grants)")
                }
            }
            #expect(permissionRows(status: status(state, nil)).isEmpty, "\(state), grants unknown")
        }
        #expect(permissionRows(status: status(.off, nil, running: false)).isEmpty)
        #expect(permissionRows(status: nil).isEmpty)
    }

    /// `woofer dictation on`, run by the switch, fails while a grant is
    /// missing: the rows say so, not an error that sends you to a terminal.
    @Test func waitingForAGrantIsNoErrorOnceTheRowsSayIt() {
        let why = "dictation is waiting for the Microphone: run `woofer dictation on` in a terminal to grant it"
        let missing = Grants(accessibility: true, microphone: .notAsked)
        #expect(dictationError(why, status: status(.waiting, missing)) == nil)
        #expect(dictationError(why, status: status(.waiting, nil)) == why)
        #expect(dictationError("no network", status: status(.off, missing)) == "no network")
        #expect(dictationError("no network", status: nil) == "no network")
        #expect(dictationError(nil, status: status(.on, missing)) == nil)
    }
}

/// The status as You follows it while dictation is on its way.
@Suite struct StatusWatchTests {
    let missing = Grants(accessibility: false, microphone: .granted)
    let both = Grants(accessibility: true, microphone: .granted)
    let start = Date(timeIntervalSince1970: 1_000)
    let stopped = Status(running: false, muted: false, dictation: .off)

    func status(_ dictation: DictationState, _ grants: Grants?) -> Status {
        Status(running: true, muted: true, dictation: dictation, grants: grants)
    }

    @Test func itPollsOnlyWhileDictationIsOnItsWay() {
        for (state, polls) in [(DictationState.off, false), (.starting, true), (.on, false), (.waiting, true), (.failed, false)] {
            var watch = StatusWatch()
            #expect(!watch.polls)
            watch.read(status(state, both), at: start)
            #expect(watch.polls == polls, "\(state)")
            #expect(watch.status == status(state, both))
        }
    }

    /// Accessibility granted has woofer start again: not answering
    /// meanwhile, it shows as starting, and is asked on until it is on.
    @Test func itWaitsOutTheRestart() {
        var watch = StatusWatch()
        watch.read(status(.waiting, missing), at: start)
        for (read, at) in [(stopped, 1.0), (nil, 2), (stopped, 30)] {
            watch.read(read, at: start + at)
            #expect(watch.polls)
            #expect(watch.status?.running == true)
            #expect(watch.status?.dictation == .starting)
            #expect(watch.status?.muted == true)
            #expect(permissionRows(status: watch.status).isEmpty)
        }
        watch.read(status(.starting, both), at: start + 31)
        #expect(watch.polls)
        watch.read(status(.on, both), at: start + 32)
        #expect(!watch.polls)
        #expect(watch.status == status(.on, both))
    }

    @Test func itGivesUpOnAWooferGoneForLong() {
        for gone in [stopped, nil] {
            var watch = StatusWatch()
            watch.read(status(.waiting, missing), at: start)
            watch.read(gone, at: start + 31)
            #expect(!watch.polls)
            #expect(watch.status == gone)
        }
    }

    @Test func aWooferThatWasNotOnItsWayIsGoneAtOnce() {
        var watch = StatusWatch()
        watch.read(status(.on, both), at: start)
        watch.read(stopped, at: start + 1)
        #expect(!watch.polls)
        #expect(watch.status == stopped)
    }
}
