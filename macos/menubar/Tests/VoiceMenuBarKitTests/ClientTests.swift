import Testing
@testable import VoiceMenuBarKit

/// A `voice` that answers from a script: each call's arguments are kept,
/// and the reply is what the script holds for the first argument.
final class FakeRunner: Runner {
    var calls: [[String]] = []
    var replies: [String: Outcome] = [:]

    func run(_ arguments: [String]) -> Outcome {
        calls.append(arguments)
        return replies[arguments.joined(separator: " ")] ?? Outcome(status: 1, stdout: "", stderr: "voice: unknown")
    }
}

@Suite struct ClientTests {
    @Test func statusAndHistoryAreAskedAsJson() throws {
        let runner = FakeRunner()
        runner.replies["status --json"] = Outcome(status: 0, stdout: #"{"daemon": null, "say": null}"#, stderr: "")
        runner.replies["history --json"] = Outcome(status: 0, stdout: #"[{"number": 1, "at": 1, "ago": "just now", "text": "hi"}]"#, stderr: "")
        let client = Client(runner: runner)
        #expect(client.status()?.running == false)
        #expect(client.history().map(\.text) == ["hi"])
        #expect(runner.calls == [["status", "--json"], ["history", "--json"]])
    }

    @Test func aFailedStatusIsNilAndAFailedHistoryEmpty() {
        let client = Client(runner: FakeRunner())
        #expect(client.status() == nil)
        #expect(client.history().isEmpty)
    }

    @Test func theConfigIsAskedAsJsonAndChangesAreSet() throws {
        let runner = FakeRunner()
        runner.replies["config get --json"] = Outcome(status: 0, stdout: sampleConfig, stderr: "")
        runner.replies["config set volume 0.5"] = Outcome(status: 0, stdout: "", stderr: "")
        runner.replies["config set volume 2.0"] = Outcome(status: 1, stdout: "", stderr: "voice: volume: 2.0 is outside 0.1 to 1.0\n")
        let client = Client(runner: runner)
        #expect(try client.config().say.voice.value == "emma")
        #expect(client.set(.volume(0.5)) == nil)
        #expect(client.set(.volume(2)) == "volume: 2.0 is outside 0.1 to 1.0")
    }

    @Test func eachActionIsItsCommand() {
        let runner = FakeRunner()
        for line in ["copy 2", "mute 30m", "mute", "unmute", "start listen", "stop listen", "say --voice emma Hi, I'm Emma."] {
            runner.replies[line] = Outcome(status: 0, stdout: "", stderr: "")
        }
        let client = Client(runner: runner)
        #expect(client.copy(2) == nil)
        #expect(client.mute("30m") == nil)
        #expect(client.mute(nil) == nil)
        #expect(client.unmute() == nil)
        #expect(client.listen(on: true) == nil)
        #expect(client.listen(on: false) == nil)
        #expect(client.preview(voice: "emma", name: "Emma") == nil)
        #expect(runner.calls == [
            ["copy", "2"], ["mute", "30m"], ["mute"], ["unmute"],
            ["start", "listen"], ["stop", "listen"],
            ["say", "--voice", "emma", "Hi, I'm Emma."],
        ])
    }

    @Test func anErrorIsWhatVoiceSaidWithoutItsName() {
        let runner = FakeRunner()
        runner.replies["copy 9"] = Outcome(status: 1, stdout: "", stderr: "voice: there is no dictation 9; see `voice history`\n")
        #expect(Client(runner: runner).copy(9) == "there is no dictation 9; see `voice history`")
        runner.replies["unmute"] = Outcome(status: 1, stdout: "", stderr: "")
        #expect(Client(runner: runner).unmute() == "voice unmute failed (exit 1)")
    }
}
