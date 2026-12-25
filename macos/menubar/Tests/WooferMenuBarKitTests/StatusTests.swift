import Foundation
import Testing
@testable import WooferMenuBarKit

@Suite struct StatusTests {
    let running = """
    {"daemon": {"version": "0.1.0", "pid": 4242, "speech": {"state": "on"}, "dictation": {"state": "on", "recogniser": "Parakeet Ultra on Core ML", "key": "right-command", "recording": false, "dictations": 3}, "grants": {"accessibility": true, "microphone": "granted"}},
     "speech": {"name": "woofer", "version": "0.1.0", "pid": 4242, "state": "idle", "speaking": false, "muted": true, "unmute_in_secs": 1740, "voice": "vera", "config": "/Users/me/.config/woofer/config.toml", "hosts": [], "agents": []}}
    """

    @Test func aRunningWooferIsDecoded() throws {
        let status = try Status.decode(running)
        #expect(status.running)
        #expect(status.muted)
        #expect(status.dictation == .on)
    }

    /// The daemon's own, which an app updated under it is ahead of.
    @Test func theDaemonsVersionIsDecoded() throws {
        #expect(try Status.decode(running).version == "0.1.0")
        #expect(try Status.decode(running).with(live: true).version == "0.1.0")
        #expect(try Status.decode(#"{"daemon": null, "speech": null}"#).version == nil)
    }

    @Test func aStoppedWooferIsNullsAllRound() throws {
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

    /// The last mutes asked for, newest first, as `woofer status --json`
    /// lists them; none from a woofer older than that.
    @Test func theRecentMutesAreDecoded() throws {
        let json = #"{"daemon": null, "speech": null, "recent_mutes": [{"when": "45m", "title": "45 minutes"}, {"when": "18:30", "title": "Until 18:30"}]}"#
        #expect(try Status.decode(json).recentMutes == [
            MuteChoice(title: "45 minutes", argument: "45m"),
            MuteChoice(title: "Until 18:30", argument: "18:30"),
        ])
        #expect(try Status.decode(running).recentMutes == [])
    }

    /// While quiet hours are what mutes, when they end, as the clock
    /// reads it; not for a mute of the user's own.
    @Test func quietHoursSayWhenTheyEnd() throws {
        let json = #"{"daemon": null, "speech": {"muted": true, "quiet_hours": true, "unmute_in_secs": 60, "unmute_at": 1793163600}}"#
        let utc = try #require(TimeZone(identifier: "UTC"))
        let berlin = try #require(TimeZone(identifier: "Europe/Berlin"))
        #expect(try Status.decode(json, zone: utc).quietUntil == "05:00")
        #expect(try Status.decode(json, zone: berlin).quietUntil == "06:00")
        let own = #"{"daemon": null, "speech": {"muted": true, "unmute_at": 1793163600}}"#
        #expect(try Status.decode(own, zone: utc).quietUntil == nil)
        #expect(try Status.decode(running).quietUntil == nil)
    }

    /// When a mute of the user's own ends, timed by a span or a time;
    /// nil for one until unmuted, in quiet hours, or once not muted.
    @Test func aTimedMuteSaysWhenItEnds() throws {
        let utc = try #require(TimeZone(identifier: "UTC"))
        let timed = #"{"daemon": null, "speech": {"muted": true, "unmute_in_secs": 60, "mute_until": 1793163600}}"#
        #expect(try Status.decode(timed, zone: utc).mutedUntil == "05:00")
        let untimed = #"{"daemon": null, "speech": {"muted": true}}"#
        #expect(try Status.decode(untimed, zone: utc).mutedUntil == nil)
        let quiet = #"{"daemon": null, "speech": {"muted": true, "quiet_hours": true, "unmute_at": 1793163600, "mute_until": 1793163600}}"#
        #expect(try Status.decode(quiet, zone: utc).mutedUntil == nil)
        let unmuted = #"{"daemon": null, "speech": {"muted": false, "mute_until": 1793163600}}"#
        #expect(try Status.decode(unmuted, zone: utc).mutedUntil == nil)
    }

    /// The port speech answers on, where the window's words are sent;
    /// nil while woofer is not running.
    @Test func theSpeechPortIsDecoded() throws {
        let json = #"{"daemon": null, "speech": {"muted": false, "port": 9663}}"#
        #expect(try Status.decode(json).speechPort == 9663)
        #expect(try Status.decode(#"{"daemon": null, "speech": null}"#).speechPort == nil)
    }

    /// Whether dictation is in live mode; off when the daemon does not
    /// say, as it does not while dictation is off, or when it is older.
    @Test func liveModeIsDecoded() throws {
        func json(_ live: String) -> String {
            #"{"daemon": {"version": "0.1.0", "pid": 1, "speech": {"state": "on"}, "dictation": {"state": "on"\#(live)}}, "speech": {"state": "idle", "muted": false}}"#
        }
        #expect(try Status.decode(json(#", "live": true"#)).live)
        #expect(try !Status.decode(json(#", "live": false"#)).live)
        #expect(try !Status.decode(json("")).live)
        #expect(try !Status.decode(#"{"daemon": null, "speech": null}"#).live)
    }

    @Test func whatIsNotJsonIsAnError() {
        #expect(throws: (any Error).self) { try Status.decode("woofer: speech is not running") }
    }
}
