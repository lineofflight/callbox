import Testing
@testable import WooferMenuBarKit

@Suite struct LocateTests {
    let home = "/Users/me"
    let macOS = "/Users/me/Applications/Woofer.app/Contents/MacOS"

    @Test func theWooferBesideTheMenuBarComesFirst() {
        let found = locateWoofer(executableDirectory: macOS, home: home) { _ in true }
        #expect(found == "/Users/me/Applications/Woofer.app/Contents/MacOS/woofer")
    }

    /// Run from a build directory, as `swift run` does, there is none
    /// beside it: the installed ones, then the linked command.
    @Test func thenApplicationsThenHomeThenTheLinkedCommand() {
        let order = wooferCandidates(executableDirectory: "/tmp/menubar/.build/release", home: home)
        #expect(order == [
            "/tmp/menubar/.build/release/woofer",
            "/Applications/Woofer.app/Contents/MacOS/woofer",
            "/Users/me/Applications/Woofer.app/Contents/MacOS/woofer",
            "/Users/me/.local/bin/woofer",
            "/opt/homebrew/bin/woofer",
        ])
        let found = locateWoofer(executableDirectory: "/tmp/menubar/.build/release", home: home) {
            $0.hasPrefix("/Users/me/.local")
        }
        #expect(found == "/Users/me/.local/bin/woofer")
    }

    @Test func noneIsNil() {
        #expect(locateWoofer(executableDirectory: macOS, home: home) { _ in false } == nil)
    }
}

@Suite struct LoginTests {
    @Test func registersOnlyFromAnApplicationsFolder() {
        #expect(installedInApplications("/Applications/Woofer.app", home: "/Users/me"))
        #expect(installedInApplications("/Users/me/Applications/Woofer.app", home: "/Users/me"))
        #expect(!installedInApplications("/Users/me/code/woofer/target/stage/Woofer.app", home: "/Users/me"))
        #expect(!installedInApplications("/Applications Backup/Woofer.app", home: "/Users/me"))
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
    let app = ["/Applications/Woofer.app/Contents/MacOS/WooferMenuBar"]

    func running(_ version: String?) -> Status {
        Status(running: true, version: version, muted: false, dictation: .off)
    }

    @Test func startsAnInstalledAppsWooferThatIsNotRunning() {
        #expect(first(installed: true, app, stopped) == .start)
    }

    @Test func neverFromABuildDirectory() {
        #expect(first(installed: false, app, stopped) == nil)
        #expect(first(installed: false, app, running("0.1.0")) == nil)
    }

    @Test(arguments: ["--icon", "--icon-demo", "--hud-preview", "--hud-notice", "--unregister", "--extract-vocab"])
    func neverForAPreviewFlag(flag: String) {
        #expect(first(installed: true, app + [flag], stopped) == nil)
        #expect(first(installed: true, app + [flag], running("0.1.0")) == nil)
    }

    @Test func notWhenRunningNorWhenStatusDidNotAnswer() {
        #expect(first(installed: true, app, running("0.2.0")) == nil)
        #expect(first(installed: true, app, nil) == nil)
    }

    /// The app was updated under a woofer still running: it starts again
    /// as the new one.
    @Test func restartsAWooferOlderThanTheApp() {
        #expect(first(installed: true, app, running("0.1.0")) == .restart)
        #expect(first(installed: true, app, running("0.1.9")) == .restart)
    }

    /// A newer one is another install's, which would only restart it back.
    @Test func leavesANewerWooferOrOneWithNoVersion() {
        #expect(first(installed: true, app, running("0.10.0")) == nil)
        #expect(first(installed: true, app, running(nil)) == nil)
        #expect(first(installed: true, app, running("0.1.0"), version: nil) == nil)
    }

    /// Only the first status check decides: `woofer stop` later stays
    /// stopped.
    @Test(arguments: [true, false, nil] as [Bool?])
    func onlyOnceALaunch(running: Bool?) {
        var autostart = Autostart(installed: true, arguments: app, version: "0.2.0")
        _ = autostart.action(status: running.map { Status(running: $0, muted: false, dictation: .off) })
        let again = autostart.action(status: stopped)
        #expect(again == nil)
    }

    /// What the first status read decides.
    private func first(installed: Bool, _ arguments: [String], _ status: Status?, version: String? = "0.2.0") -> Autostart.Action? {
        var autostart = Autostart(installed: installed, arguments: arguments, version: version)
        return autostart.action(status: status)
    }
}
