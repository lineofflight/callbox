import Testing
@testable import CallboxMenuBarKit

@Suite struct LocateTests {
    let home = "/Users/me"
    let app = "/Users/me/Applications"

    @Test func theCallboxBesideTheAppComesFirst() {
        let found = locateCallbox(appDirectory: app, home: home) { _ in true }
        #expect(found == "/Users/me/Applications/Callbox.app/Contents/MacOS/callbox")
    }

    @Test func thenApplicationsThenHomeThenTheLinkedCommand() {
        let order = callboxCandidates(appDirectory: "/tmp/stage", home: home)
        #expect(order == [
            "/tmp/stage/Callbox.app/Contents/MacOS/callbox",
            "/Applications/Callbox.app/Contents/MacOS/callbox",
            "/Users/me/Applications/Callbox.app/Contents/MacOS/callbox",
            "/Users/me/.local/bin/callbox",
            "/opt/homebrew/bin/callbox",
        ])
        let found = locateCallbox(appDirectory: "/tmp/stage", home: home) { $0.hasPrefix("/Users/me/.local") }
        #expect(found == "/Users/me/.local/bin/callbox")
    }

    @Test func noneIsNil() {
        #expect(locateCallbox(appDirectory: app, home: home) { _ in false } == nil)
    }
}

@Suite struct LoginTests {
    @Test func registersOnlyFromAnApplicationsFolder() {
        #expect(installedInApplications("/Applications/Callbox Menu Bar.app", home: "/Users/me"))
        #expect(installedInApplications("/Users/me/Applications/Callbox Menu Bar.app", home: "/Users/me"))
        #expect(!installedInApplications("/Users/me/code/callbox/target/stage/Callbox Menu Bar.app", home: "/Users/me"))
        #expect(!installedInApplications("/Applications Backup/Callbox Menu Bar.app", home: "/Users/me"))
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
