import Testing
@testable import VoiceMenuBarKit

@Suite struct StatusTests {
    let running = """
    {"daemon": {"version": "0.1.0", "pid": 4242, "speech": {"state": "on"}, "dictation": {"state": "on", "recogniser": "Parakeet Unified on Core ML", "key": "right-command", "recording": false, "dictations": 3}, "grants": {"accessibility": true, "microphone": "granted"}},
     "speech": {"name": "voice", "version": "0.1.0", "pid": 4242, "state": "idle", "speaking": false, "muted": true, "unmute_in_secs": 1740, "voice": "emma", "config": "/Users/me/.config/voice/config.toml", "hosts": [], "agents": []}}
    """

    @Test func aRunningVoiceIsDecoded() throws {
        let status = try Status.decode(running)
        #expect(status.running)
        #expect(status.muted)
        #expect(status.dictation == .on)
    }

    @Test func aStoppedVoiceIsNullsAllRound() throws {
        let status = try Status.decode(#"{"daemon": null, "speech": null}"#)
        #expect(!status.running)
        #expect(!status.muted)
        #expect(status.dictation == .off)
    }

    @Test func dictationStatesAreNamedAsTheDaemonNamesThem() throws {
        for (word, state) in [("off", DictationState.off), ("starting", .starting), ("on", .on), ("waiting", .waiting), ("failed", .failed)] {
            let json = #"{"daemon": {"version": "0.1.0", "pid": 1, "speech": {"state": "on"}, "dictation": {"state": "\#(word)"}}, "speech": {"state": "idle", "muted": false}}"#
            #expect(try Status.decode(json).dictation == state, "\(word)")
        }
    }

    @Test func dictationIsOnWhileStartingOrWaiting() {
        #expect(DictationState.on.isOn)
        #expect(DictationState.starting.isOn)
        #expect(DictationState.waiting.isOn)
        #expect(!DictationState.off.isOn)
        #expect(!DictationState.failed.isOn)
    }

    /// The last mutes asked for, newest first, as `voice status --json`
    /// lists them; none from a voice older than that.
    @Test func theRecentMutesAreDecoded() throws {
        let json = #"{"daemon": null, "speech": null, "recent_mutes": [{"when": "45m", "title": "45 minutes"}, {"when": "18:30", "title": "Until 18:30"}]}"#
        #expect(try Status.decode(json).recentMutes == [
            MuteChoice(title: "45 minutes", argument: "45m"),
            MuteChoice(title: "Until 18:30", argument: "18:30"),
        ])
        #expect(try Status.decode(running).recentMutes == [])
    }

    @Test func whatIsNotJsonIsAnError() {
        #expect(throws: (any Error).self) { try Status.decode("voice: speech is not running") }
    }
}
