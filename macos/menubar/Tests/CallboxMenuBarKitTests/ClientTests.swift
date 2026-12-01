import Testing
@testable import CallboxMenuBarKit

/// A `callbox` that answers from a script: each call's arguments are kept,
/// and the reply is what the script holds for the first argument.
final class FakeRunner: Runner {
    var calls: [[String]] = []
    var replies: [String: Outcome] = [:]

    func run(_ arguments: [String]) -> Outcome {
        calls.append(arguments)
        return replies[arguments.joined(separator: " ")] ?? Outcome(status: 1, stdout: "", stderr: "callbox: unknown")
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
        #expect(reported == ["callbox status --json: unknown", "callbox history --json: unknown"])
    }

    @Test func aCallboxFromBeforeTheseCommandsIsNamedAsSuch() {
        let runner = FakeRunner()
        runner.replies["history --json"] = Outcome(status: 2, stdout: "", stderr: "error: unexpected argument '--json' found\n")
        let client = Client(runner: runner)
        var reported: [String] = []
        client.failed = { reported.append($0) }
        #expect(client.history().isEmpty)
        #expect(reported == ["callbox history --json: this Callbox is older than the menu bar; install Callbox again"])
    }

    @Test func theConfigIsAskedAsJsonAndChangesAreSet() throws {
        let runner = FakeRunner()
        runner.replies["config get --json"] = Outcome(status: 0, stdout: sampleConfig, stderr: "")
        runner.replies["config set speech.volume 0.5"] = Outcome(status: 0, stdout: "", stderr: "")
        runner.replies["config set speech.volume 2.0"] = Outcome(status: 1, stdout: "", stderr: "callbox: speech.volume: 2.0 is outside 0.1 to 1.0\n")
        let client = Client(runner: runner)
        #expect(try client.config().speech.voice.value == "vera")
        #expect(client.set(.speechVolume(0.5)) == nil)
        #expect(client.set(.speechVolume(2)) == "speech.volume: 2.0 is outside 0.1 to 1.0")
    }

    @Test func eachActionIsItsCommand() {
        let runner = FakeRunner()
        for line in ["history copy 2", "history clear", "mute 30m", "mute", "unmute", "dictation on", "dictation off", "live on", "live off", "start", "say --voice vera Hi, I'm Vera."] {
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
        #expect(client.preview(voice: "vera", name: "Vera") == nil)
        #expect(runner.calls == [
            ["history", "copy", "2"], ["history", "clear"], ["mute", "30m"], ["mute"], ["unmute"],
            ["dictation", "on"], ["dictation", "off"], ["live", "on"], ["live", "off"], ["start"],
            ["say", "--voice", "vera", "Hi, I'm Vera."],
        ])
    }

    @Test func anErrorIsWhatCallboxSaidWithoutItsName() {
        let runner = FakeRunner()
        runner.replies["history copy 9"] = Outcome(status: 1, stdout: "", stderr: "callbox: there is no dictation 9; see `callbox history`\n")
        #expect(Client(runner: runner).copy(9) == "there is no dictation 9; see `callbox history`")
        runner.replies["unmute"] = Outcome(status: 1, stdout: "", stderr: "")
        #expect(Client(runner: runner).unmute() == "callbox unmute failed (exit 1)")
    }
}
