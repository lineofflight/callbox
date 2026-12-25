import Foundation
import Testing
@testable import WooferMenuBarKit

/// A `woofer` that answers from a script: each call's arguments are kept,
/// and the reply is what the script holds for the first argument.
final class FakeRunner: Runner {
    var calls: [[String]] = []
    var replies: [String: Outcome] = [:]

    func run(_ arguments: [String]) -> Outcome {
        calls.append(arguments)
        return replies[arguments.joined(separator: " ")] ?? Outcome(status: 1, stdout: "", stderr: "woofer: unknown")
    }
}

@Suite struct ClientTests {
    @Test func statusAndHistoryAreAskedAsJson() throws {
        let runner = FakeRunner()
        runner.replies["status --json"] = Outcome(status: 0, stdout: #"{"daemon": null, "speech": null}"#, stderr: "")
        runner.replies["history --json"] = Outcome(status: 0, stdout: #"[{"number": 1, "at": 1, "ago": "just now", "text": "hi"}]"#, stderr: "")
        let client = Client(runner: runner)
        #expect(client.status()?.running == false)
        #expect(client.history().map(\.text) == ["hi"])
        #expect(runner.calls == [["status", "--json"], ["history", "--json"]])
    }

    @Test func aFailedStatusIsNilAndAFailedHistoryEmptyAndEachIsReported() {
        let client = Client(runner: FakeRunner())
        var reported: [String] = []
        client.failed = { reported.append($0) }
        #expect(client.status() == nil)
        #expect(client.history().isEmpty)
        #expect(reported == ["woofer status --json: unknown", "woofer history --json: unknown"])
    }

    @Test func aWooferFromBeforeTheseCommandsIsNamedAsSuch() {
        let runner = FakeRunner()
        runner.replies["history --json"] = Outcome(status: 2, stdout: "", stderr: "error: unexpected argument '--json' found\n")
        let client = Client(runner: runner)
        var reported: [String] = []
        client.failed = { reported.append($0) }
        #expect(client.history().isEmpty)
        #expect(reported == ["woofer history --json: this Woofer is older than the menu bar; install Woofer again"])
    }

    @Test func theConfigIsAskedAsJsonAndChangesAreSet() throws {
        let runner = FakeRunner()
        runner.replies["config get --json"] = Outcome(status: 0, stdout: sampleConfig, stderr: "")
        runner.replies["config set speech.volume 0.5"] = Outcome(status: 0, stdout: "", stderr: "")
        runner.replies["config set speech.volume 2.0"] = Outcome(status: 1, stdout: "", stderr: "woofer: speech.volume: 2.0 is outside 0.1 to 1.0\n")
        let client = Client(runner: runner)
        #expect(try client.config().speech.voice.value == "vera")
        #expect(client.set(.speechVolume(0.5)) == nil)
        #expect(client.set(.speechVolume(2)) == "speech.volume: 2.0 is outside 0.1 to 1.0")
    }

    /// An older woofer left running by an update is stopped, then the new
    /// one started; one that would not stop is not started over.
    @Test func restartStopsThenStarts() {
        let runner = FakeRunner()
        runner.replies["stop"] = Outcome(status: 0, stdout: "", stderr: "")
        runner.replies["start"] = Outcome(status: 0, stdout: "", stderr: "")
        #expect(Client(runner: runner).restart() == nil)
        #expect(runner.calls == [["stop"], ["start"]])
        let stuck = FakeRunner()
        stuck.replies["stop"] = Outcome(status: 1, stdout: "", stderr: "woofer: woofer did not stop within 20 s")
        #expect(Client(runner: stuck).restart() == "woofer did not stop within 20 s")
        #expect(stuck.calls == [["stop"]])
    }

    @Test func eachActionIsItsCommand() {
        let runner = FakeRunner()
        for line in ["history copy 2", "history clear", "mute 30m", "mute", "unmute", "dictation on", "dictation off", "live on", "live off", "start", "grant microphone", "grant accessibility", "say --voice vera Hi, I'm Vera."] {
            runner.replies[line] = Outcome(status: 0, stdout: "", stderr: "")
        }
        let client = Client(runner: runner)
        #expect(client.copy(2) == nil)
        #expect(client.deleteHistory() == nil)
        #expect(client.mute("30m") == nil)
        #expect(client.mute(nil) == nil)
        #expect(client.unmute() == nil)
        #expect(client.dictation(on: true) == nil)
        #expect(client.dictation(on: false) == nil)
        #expect(client.live(on: true) == nil)
        #expect(client.live(on: false) == nil)
        #expect(client.start() == nil)
        #expect(client.ask(for: .microphone) == nil)
        #expect(client.ask(for: .accessibility) == nil)
        #expect(client.preview(voice: "vera", name: "Vera") == nil)
        #expect(runner.calls == [
            ["history", "copy", "2"], ["history", "clear"], ["mute", "30m"], ["mute"], ["unmute"],
            ["dictation", "on"], ["dictation", "off"], ["live", "on"], ["live", "off"], ["start"],
            ["grant", "microphone"], ["grant", "accessibility"],
            ["say", "--voice", "vera", "Hi, I'm Vera."],
        ])
    }

    @Test func anErrorIsWhatWooferSaidWithoutItsName() {
        let runner = FakeRunner()
        runner.replies["history copy 9"] = Outcome(status: 1, stdout: "", stderr: "woofer: there is no dictation 9; see `woofer history`\n")
        #expect(Client(runner: runner).copy(9) == "there is no dictation 9; see `woofer history`")
        runner.replies["unmute"] = Outcome(status: 1, stdout: "", stderr: "")
        #expect(Client(runner: runner).unmute() == "woofer unmute failed (exit 1)")
    }
}

extension ShellTests {
    /// The files this process has open.
    static func openFiles() -> Int {
        (0..<getdtablesize()).count { fcntl($0, F_GETFD) != -1 }
    }

    /// How many more files are open after `runs` runs of `path`, counted
    /// on a thread of their own before it ends, as the one that waits on
    /// `woofer now` never does: it has no autorelease pool but its last.
    static func filesLeft(by path: String, runs: Int) async -> Int {
        await withCheckedContinuation { done in
            Thread {
                let shell = Shell(path: path)
                let before = openFiles()
                for _ in 0..<runs { _ = shell.run([]) }
                done.resume(returning: openFiles() - before)
            }.start()
        }
    }

    /// Room for what the tests beside it open meanwhile: a file left open
    /// by each run would be 100.
    @Test(arguments: ["/usr/bin/true", "/nowhere/woofer"])
    func runAfterRunLeavesNoFileOpen(path: String) async {
        let left = await Self.filesLeft(by: path, runs: 100)
        #expect(left < 50)
    }

    @Test func aRunIsItsStatusAndBothOutputs() {
        let outcome = Shell(path: "/bin/sh").run(["-c", "echo out; echo err >&2; exit 3"])
        #expect(outcome == Outcome(status: 3, stdout: "out\n", stderr: "err\n"))
    }
}
