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

    /// Why the last dictation typed nothing, while it is news; unsaid by a
    /// callbox from before, and while there is none.
    @Test func nowSaysWhyTheLastDictationTypedNothing() throws {
        let json = #"{"n": 5, "dictating": false, "speaking": false, "speaker": null, "notice": {"n": 2, "why": "window", "kept": true}}"#
        #expect(try Now.decode(json).notice == Notice(n: 2, why: "window", kept: true))
        #expect(try Now.decode(#"{"n": 5, "dictating": false, "speaking": false}"#).notice == nil)
        let bare = #"{"n": 5, "dictating": false, "speaking": false, "notice": {"n": 3, "why": "silence"}}"#
        #expect(try Now.decode(bare).notice == Notice(n: 3, why: "silence"))
        let held = #"{"n": 5, "dictating": false, "speaking": false, "notice": {"n": 4, "why": "blocked", "held": "iTerm2 has Secure Keyboard Entry on"}}"#
        #expect(try Now.decode(held).notice == Notice(n: 4, why: "blocked", held: "iTerm2 has Secure Keyboard Entry on"))
    }

    /// Each reason in a line of its own, never the words; where they were
    /// kept, an aside says where to find them.
    @Test func eachNoticeReadsAsALine() {
        let line = { (why: String, kept: Bool) in noticeLine(Notice(n: 1, why: why, kept: kept)) }
        #expect(line("window", true) == NoticeLine(text: "Not typed: its window didn't come back", aside: "It's in the menu", symbol: "exclamationmark.circle"))
        #expect(line("window", false) == NoticeLine(text: "Not typed: its window didn't come back", aside: nil, symbol: "exclamationmark.circle"))
        #expect(line("app", true).text == "Not typed: no app for Live Mode is open")
        #expect(line("secure", true) == NoticeLine(text: "Not typed into a password field", aside: "It's in the menu", symbol: "lock"))
        #expect(line("typing", true).text == "Not typed: typing failed")
        #expect(line("recogniser", false) == NoticeLine(text: "Not heard: the recogniser failed", aside: nil, symbol: "exclamationmark.circle"))
        #expect(line("silence", false) == NoticeLine(text: "Not heard: the microphone sent only silence", aside: nil, symbol: "mic.slash"))
        #expect(line("something new", true) == NoticeLine(text: "Nothing typed", aside: "It's in the menu", symbol: "exclamationmark.circle"))
    }

    /// Where secure input lasts, the app holding it is named, as what to
    /// turn off; the key that started nothing says it can't.
    @Test func secureInputNamesWhoHoldsIt() {
        let held = "iTerm2 has Secure Keyboard Entry on"
        #expect(noticeLine(Notice(n: 1, why: "secure", kept: true, held: held)) == NoticeLine(text: "Not typed: iTerm2 has Secure Keyboard Entry on", aside: "It's in the menu", symbol: "lock"))
        #expect(noticeLine(Notice(n: 1, why: "blocked", held: held)) == NoticeLine(text: "Can't dictate: iTerm2 has Secure Keyboard Entry on", aside: nil, symbol: "lock"))
        #expect(noticeLine(Notice(n: 1, why: "blocked")).text == "Can't dictate: secure input is on")
    }

    /// A notice is shown once, as it comes: one already there as the
    /// window first hears from callbox is old news, and so is one heard
    /// again.
    @Test func aNoticeIsShownOnceAsItComes() {
        let now = { (n: UInt64, notice: UInt64?) in
            Now(n: n, dictating: false, speaking: false, notice: notice.map { Notice(n: $0, why: "window") })
        }
        var notices = Notices()
        #expect(notices.heard(now(1, 4)) == nil, "from before")
        #expect(notices.heard(now(2, 4)) == nil)
        #expect(notices.heard(now(3, nil)) == nil)
        #expect(notices.heard(now(4, 5))?.n == 5)
        #expect(notices.heard(now(5, 5)) == nil, "told already")
        #expect(notices.heard(now(6, 6))?.n == 6)
        notices.heard(nil)
        #expect(notices.heard(now(1, 7)) == nil, "callbox came back with it")
        #expect(notices.heard(now(2, 1))?.n == 1, "a callbox started since counts afresh")
    }

    /// A notice is set at 20 pt, smaller than your words so it is never
    /// taken for them, and smaller still, to a whole point, where it would
    /// not fit the room between the window's round ends.
    @Test func aNoticeFitsTheRoom() {
        #expect(noticeFontSize == 20)
        #expect(noticeSize(width: 300) == 20)
        #expect(noticeSize(width: 560) == 20)
        #expect(noticeSize(width: 600) == 18)
        #expect(noticeSize(width: 1120) == 10)
    }

    /// Long enough to read, short enough not to linger over the next.
    @Test func aNoticeShowsForFourSeconds() {
        #expect(noticeSeconds == 4)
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
