import Testing
@testable import CallboxMenuBarKit

@Suite struct LocateTests {
    let home = "/Users/me"
    let macOS = "/Users/me/Applications/Callbox.app/Contents/MacOS"

    @Test func theCallboxBesideTheMenuBarComesFirst() {
        let found = locateCallbox(executableDirectory: macOS, home: home) { _ in true }
        #expect(found == "/Users/me/Applications/Callbox.app/Contents/MacOS/callbox")
    }

    /// Run from a build directory, as `swift run` does, there is none
    /// beside it: the installed ones, then the linked command.
    @Test func thenApplicationsThenHomeThenTheLinkedCommand() {
        let order = callboxCandidates(executableDirectory: "/tmp/menubar/.build/release", home: home)
        #expect(order == [
            "/tmp/menubar/.build/release/callbox",
            "/Applications/Callbox.app/Contents/MacOS/callbox",
            "/Users/me/Applications/Callbox.app/Contents/MacOS/callbox",
            "/Users/me/.local/bin/callbox",
            "/opt/homebrew/bin/callbox",
        ])
        let found = locateCallbox(executableDirectory: "/tmp/menubar/.build/release", home: home) {
            $0.hasPrefix("/Users/me/.local")
        }
        #expect(found == "/Users/me/.local/bin/callbox")
    }

    @Test func noneIsNil() {
        #expect(locateCallbox(executableDirectory: macOS, home: home) { _ in false } == nil)
    }
}

@Suite struct LoginTests {
    @Test func registersOnlyFromAnApplicationsFolder() {
        #expect(installedInApplications("/Applications/Callbox.app", home: "/Users/me"))
        #expect(installedInApplications("/Users/me/Applications/Callbox.app", home: "/Users/me"))
        #expect(!installedInApplications("/Users/me/code/callbox/target/stage/Callbox.app", home: "/Users/me"))
        #expect(!installedInApplications("/Applications Backup/Callbox.app", home: "/Users/me"))
    }

    @Test func registersTheFirstTimeItRunsInstalled() {
        #expect(registersAtLogin(installed: true, offered: false, registered: false))
    }

    /// Launch at login turned off stays off, however often the app is
    /// opened again.
    @Test func neverAgainOnceOffered() {
        #expect(!registersAtLogin(installed: true, offered: true, registered: false))
    }

    @Test func notWhenAlreadyRegisteredNorFromABuildDirectory() {
        #expect(!registersAtLogin(installed: true, offered: false, registered: true))
        #expect(!registersAtLogin(installed: false, offered: false, registered: false))
    }
}

@Suite struct AutostartTests {
    let stopped = Status(running: false, muted: false, dictation: .off)
    let running = Status(running: true, muted: false, dictation: .off)
    let app = ["/Applications/Callbox.app/Contents/MacOS/CallboxMenuBar"]

    @Test func startsAnInstalledAppsCallboxThatIsNotRunning() {
        #expect(first(installed: true, app, stopped))
    }

    @Test func neverFromABuildDirectory() {
        #expect(!first(installed: false, app, stopped))
    }

    @Test(arguments: ["--icon", "--icon-demo", "--hud-preview", "--hud-notice", "--unregister", "--extract-vocab"])
    func neverForAPreviewFlag(flag: String) {
        #expect(!first(installed: true, app + [flag], stopped))
    }

    @Test func notWhenRunningNorWhenStatusDidNotAnswer() {
        #expect(!first(installed: true, app, running))
        #expect(!first(installed: true, app, nil))
    }

    /// Only the first status check decides: `callbox stop` later stays
    /// stopped.
    @Test(arguments: [true, false, nil] as [Bool?])
    func onlyOnceALaunch(running: Bool?) {
        var autostart = Autostart(installed: true, arguments: app)
        _ = autostart.starts(status: running.map { Status(running: $0, muted: false, dictation: .off) })
        let again = autostart.starts(status: stopped)
        #expect(!again)
    }

    /// What the first status read decides.
    private func first(installed: Bool, _ arguments: [String], _ status: Status?) -> Bool {
        var autostart = Autostart(installed: installed, arguments: arguments)
        return autostart.starts(status: status)
    }
}
