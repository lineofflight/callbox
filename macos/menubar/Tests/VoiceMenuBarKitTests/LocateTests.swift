import Testing
@testable import VoiceMenuBarKit

@Suite struct LocateTests {
    let home = "/Users/me"
    let app = "/Users/me/Applications"

    @Test func theVoiceBesideTheAppComesFirst() {
        let found = locateVoice(appDirectory: app, home: home) { _ in true }
        #expect(found == "/Users/me/Applications/Voice.app/Contents/MacOS/voice")
    }

    @Test func thenApplicationsThenHomeThenTheLinkedCommand() {
        let order = voiceCandidates(appDirectory: "/tmp/stage", home: home)
        #expect(order == [
            "/tmp/stage/Voice.app/Contents/MacOS/voice",
            "/Applications/Voice.app/Contents/MacOS/voice",
            "/Users/me/Applications/Voice.app/Contents/MacOS/voice",
            "/Users/me/.local/bin/voice",
            "/opt/homebrew/bin/voice",
        ])
        let found = locateVoice(appDirectory: "/tmp/stage", home: home) { $0.hasPrefix("/Users/me/.local") }
        #expect(found == "/Users/me/.local/bin/voice")
    }

    @Test func noneIsNil() {
        #expect(locateVoice(appDirectory: app, home: home) { _ in false } == nil)
    }
}

@Suite struct LoginTests {
    @Test func registersOnlyFromAnApplicationsFolder() {
        #expect(installedInApplications("/Applications/Voice Menu Bar.app", home: "/Users/me"))
        #expect(installedInApplications("/Users/me/Applications/Voice Menu Bar.app", home: "/Users/me"))
        #expect(!installedInApplications("/Users/me/code/voice/target/stage/Voice Menu Bar.app", home: "/Users/me"))
        #expect(!installedInApplications("/Applications Backup/Voice Menu Bar.app", home: "/Users/me"))
    }
}
