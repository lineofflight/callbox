import Foundation
import Testing
@testable import CallboxMenuBarKit

/// The window shown while you dictate: what callbox says it is doing, the
/// words it sends, and where they go.
@Suite struct HudTests {
    @Test func nowIsDecodedWithOrWithoutASpeaker() throws {
        #expect(try Now.decode(#"{"n": 3, "dictating": true, "speaking": false, "speaker": null}"#) == Now(n: 3, dictating: true, speaking: false))
        let speaking = #"{"n": 9, "dictating": false, "speaking": true, "speaker": {"pid": 42, "name": "claude", "project": "/Users/me/callbox", "label": "t3"}}"#
        #expect(try Now.decode(speaking) == Now(n: 9, dictating: false, speaking: true))
        #expect(throws: (any Error).self) { try Now.decode("callbox: callbox is not running") }
    }

    /// Whether agents are muted, so the icon follows it; unsaid by a
    /// callbox from before.
    @Test func nowSaysWhetherAgentsAreMuted() throws {
        let json = #"{"n": 3, "dictating": false, "speaking": false, "speaker": null, "muted": true}"#
        #expect(try Now.decode(json).muted == true)
        #expect(try Now.decode(#"{"n": 3, "dictating": false, "speaking": false}"#).muted == nil)
    }

    /// Whether live mode is on, which the menu's switch follows; a daemon
    /// from before live mode does not say, and it is off.
    @Test func nowSaysWhetherLiveModeIsOn() throws {
        #expect(try Now.decode(#"{"n": 7, "dictating": false, "speaking": false, "speaker": null, "live": true}"#) == Now(n: 7, dictating: false, speaking: false, live: true))
        #expect(try Now.decode(#"{"n": 7, "dictating": false, "speaking": false}"#).live == false)
    }

    @Test func nowIsAskedAtOnceThenAfterTheLastChange() {
        let runner = FakeRunner()
        runner.replies["now --json"] = Outcome(status: 0, stdout: #"{"n": 4, "dictating": false, "speaking": false, "speaker": null}"#, stderr: "")
        runner.replies["now --json --after 4"] = Outcome(status: 0, stdout: #"{"n": 5, "dictating": true, "speaking": false, "speaker": null}"#, stderr: "")
        let client = Client(runner: runner)
        #expect(client.now() == Now(n: 4, dictating: false, speaking: false))
        #expect(client.now(after: 4) == Now(n: 5, dictating: true, speaking: false))
        #expect(runner.calls == [["now", "--json"], ["now", "--json", "--after", "4"]])
    }

    /// callbox not running is no news: the watcher asks again every few
    /// seconds, so it is not reported each time.
    @Test func nowIsNilAndUnreportedWhenCallboxDoesNotAnswer() {
        let client = Client(runner: FakeRunner())
        var reported: [String] = []
        client.failed = { reported.append($0) }
        #expect(client.now() == nil)
        #expect(reported.isEmpty)
    }

    @Test func theWordsAreReadFromTheirMessages() {
        #expect(words(#"{"words":"We split the daemon"}"#) == "We split the daemon")
        #expect(words(#"{"words":""}"#) == "")
        #expect(words(#"{"level":0.42}"#) == nil)
        #expect(words("not json") == nil)
    }

    /// Spotlight's bar: a pill of one size whatever the words, its ends
    /// round, the words well inside them.
    @Test func theWindowIsOnePillOfOneSize() {
        #expect(hudSize == CGSize(width: 620, height: 88))
        #expect(hudRadius == 44)
        #expect(hudAcross == 30)
        #expect(hudRoom == 560)
        #expect(hudFade == 16)
    }

    /// The words run on one line, a space between each.
    @Test func theWordsAreOneLine() {
        #expect(oneLine("We split  the\ndaemon ") == "We split the daemon")
        #expect(oneLine("\n ") == "")
        #expect(oneLine("") == "")
    }

    /// Words that fit start at the left; more end at the right, the
    /// oldest run off to the left.
    @Test func theWordsStartLeftThenEndRight() {
        #expect(hudOffset(width: 0) == 0)
        #expect(hudOffset(width: 300) == 0)
        #expect(hudOffset(width: 560) == 0)
        #expect(hudOffset(width: 600) == -40)
    }

    @Test func theWindowShowsUnlessTurnedOff() {
        #expect(showsHud(nil))
        #expect(showsHud(true))
        #expect(!showsHud(false))
        #expect(showsHud("yes"))
    }
}

/// `Shell.terminate` ends what it runs, so quitting the app never waits
/// on a `callbox now` that waits for a change.
@Suite struct ShellTests {
    @Test func aRunIsEndedByTerminate() async throws {
        let shell = Shell(path: "/bin/sleep")
        let started = Date()
        let run = Task.detached { shell.run(["30"]) }
        try await Task.sleep(for: .milliseconds(300))
        shell.terminate()
        let outcome = await run.value
        #expect(outcome.status != 0)
        #expect(Date().timeIntervalSince(started) < 5)
    }
}
