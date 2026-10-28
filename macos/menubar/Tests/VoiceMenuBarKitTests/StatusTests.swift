import Testing
@testable import VoiceMenuBarKit

@Suite struct StatusTests {
    let running = """
    {"daemon": {"version": "0.1.0", "pid": 4242, "say": {"state": "on"}, "listen": {"state": "on", "recogniser": "Parakeet Unified on Core ML", "key": "right-command", "recording": false, "dictations": 3}, "grants": {"accessibility": true, "microphone": "granted"}},
     "say": {"name": "voice", "version": "0.1.0", "pid": 4242, "state": "idle", "speaking": false, "muted": true, "unmute_in_secs": 1740, "voice": "emma", "config": "/Users/me/.config/voice/config.toml", "hosts": [], "agents": []}}
    """

    @Test func aRunningVoiceIsDecoded() throws {
        let status = try Status.decode(running)
        #expect(status.running)
        #expect(status.muted)
        #expect(status.listen == .on)
    }

    @Test func aStoppedVoiceIsNullsAllRound() throws {
        let status = try Status.decode(#"{"daemon": null, "say": null}"#)
        #expect(!status.running)
        #expect(!status.muted)
        #expect(status.listen == .off)
    }

    @Test func listenStatesAreNamedAsTheDaemonNamesThem() throws {
        for (word, state) in [("off", ListenState.off), ("starting", .starting), ("on", .on), ("waiting", .waiting), ("failed", .failed)] {
            let json = #"{"daemon": {"version": "0.1.0", "pid": 1, "say": {"state": "on"}, "listen": {"state": "\#(word)"}}, "say": {"state": "idle", "muted": false}}"#
            #expect(try Status.decode(json).listen == state, "\(word)")
        }
    }

    @Test func listenIsOnWhileStartingOrWaiting() {
        #expect(ListenState.on.isOn)
        #expect(ListenState.starting.isOn)
        #expect(ListenState.waiting.isOn)
        #expect(!ListenState.off.isOn)
        #expect(!ListenState.failed.isOn)
    }

    /// The last mutes asked for, newest first, as `voice status --json`
    /// lists them; none from a voice older than that.
    @Test func theRecentMutesAreDecoded() throws {
        let json = #"{"daemon": null, "say": null, "recent_mutes": [{"when": "45m", "title": "45 minutes"}, {"when": "18:30", "title": "Until 18:30"}]}"#
        #expect(try Status.decode(json).recentMutes == [
            MuteChoice(title: "45 minutes", argument: "45m"),
            MuteChoice(title: "Until 18:30", argument: "18:30"),
        ])
        #expect(try Status.decode(running).recentMutes == [])
    }

    @Test func whatIsNotJsonIsAnError() {
        #expect(throws: (any Error).self) { try Status.decode("voice: say is not running") }
    }
}
