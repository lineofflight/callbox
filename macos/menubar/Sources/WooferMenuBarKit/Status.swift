import Foundation

/// dictation's state, as the daemon words it in `woofer status --json`.
public enum DictationState: String, Equatable {
    case off, starting, on, waiting, failed

    /// Whether dictation is on, or on its way: then You's switch shows on.
    public var isOn: Bool {
        switch self {
        case .on, .starting, .waiting: return true
        case .off, .failed: return false
        }
    }

    /// Whether it waits for a grant or starts, and so may change unasked.
    public var isOnItsWay: Bool { self == .waiting || self == .starting }
}

/// What the menu needs of `woofer status --json`: whether the daemon
/// answers, and which version, whether agents are muted, dictation's state and whether it is
/// in live mode, the last mutes asked for, newest first, when quiet
/// hours or a timed mute end, and what macOS has granted.
public struct Status: Equatable {
    public let running: Bool
    /// The daemon's version; nil while it does not answer.
    public let version: String?
    public let muted: Bool
    public let dictation: DictationState
    /// Whether dictation is in live mode; false while dictation is off,
    /// and from a daemon older than live mode, which do not say.
    public let live: Bool
    public let recentMutes: [MuteChoice]
    /// When quiet hours end, as the clock reads it, `07:00`, while they
    /// are what mutes; else nil.
    public let quietUntil: String?
    /// When a timed mute of the user's own ends, as `quietUntil` is
    /// read; nil for one until unmuted.
    public let mutedUntil: String?
    /// The port speech answers on, where the window's words are sent;
    /// nil while it does not answer.
    public let speechPort: Int?
    /// What macOS has granted the daemon; nil while it does not answer,
    /// and off a Mac.
    public let grants: Grants?

    public init(running: Bool, version: String? = nil, muted: Bool, dictation: DictationState, live: Bool = false, recentMutes: [MuteChoice] = [], quietUntil: String? = nil, mutedUntil: String? = nil, speechPort: Int? = nil, grants: Grants? = nil) {
        self.running = running
        self.version = version
        self.muted = muted
        self.dictation = dictation
        self.live = live
        self.recentMutes = recentMutes
        self.quietUntil = quietUntil
        self.mutedUntil = mutedUntil
        self.speechPort = speechPort
        self.grants = grants
    }

    /// This status with live mode on or off, as `woofer now` says it
    /// turned since, by the key or `woofer live`.
    public func with(live: Bool) -> Status {
        Status(running: running, version: version, muted: muted, dictation: dictation, live: live, recentMutes: recentMutes, quietUntil: quietUntil, mutedUntil: mutedUntil, speechPort: speechPort, grants: grants)
    }

    /// This status while woofer starts again for a grant that came, until
    /// it answers: dictation starting, its grants not known.
    func startingAgain() -> Status {
        Status(running: true, version: version, muted: muted, dictation: .starting, recentMutes: recentMutes, quietUntil: quietUntil, mutedUntil: mutedUntil, speechPort: speechPort)
    }

    /// `{"daemon": ..., "speech": ...}`, each null when it does not answer;
    /// a time is read as a clock in `zone` reads it.
    public static func decode(_ json: String, zone: TimeZone = .current) throws -> Status {
        let raw = try JSONDecoder().decode(Raw.self, from: Data(json.utf8))
        func clock(_ seconds: Double) -> String {
            var calendar = Calendar(identifier: .gregorian)
            calendar.timeZone = zone
            let time = calendar.dateComponents([.hour, .minute], from: Date(timeIntervalSince1970: seconds))
            return String(format: "%02d:%02d", time.hour ?? 0, time.minute ?? 0)
        }
        let quiet = raw.speech?.quiet_hours == true
        let quietUntil = quiet ? raw.speech?.unmute_at.map(clock) : nil
        let mutedUntil = !quiet && raw.speech?.muted == true ? raw.speech?.mute_until.map(clock) : nil
        return Status(
            running: raw.daemon != nil,
            version: raw.daemon?.version,
            muted: raw.speech?.muted ?? false,
            dictation: raw.daemon.flatMap { DictationState(rawValue: $0.dictation.state) } ?? .off,
            live: raw.daemon?.dictation.live ?? false,
            recentMutes: (raw.recent_mutes ?? []).map { MuteChoice(title: $0.title, argument: $0.when) },
            quietUntil: quietUntil,
            mutedUntil: mutedUntil,
            speechPort: raw.speech?.port,
            grants: raw.daemon?.grants.flatMap { grants in
                MicrophoneGrant(rawValue: grants.microphone).map { Grants(accessibility: grants.accessibility, microphone: $0) }
            }
        )
    }

    private struct Raw: Decodable {
        let daemon: Daemon?
        let speech: Speech?
        let recent_mutes: [RecentMute]?
    }

    private struct RecentMute: Decodable {
        let when: String
        let title: String
    }

    private struct Daemon: Decodable {
        let version: String?
        let dictation: Part
        let grants: RawGrants?
    }

    private struct RawGrants: Decodable {
        let accessibility: Bool
        let microphone: String
    }

    private struct Part: Decodable {
        let state: String
        let live: Bool?
    }

    private struct Speech: Decodable {
        let muted: Bool?
        let quiet_hours: Bool?
        /// When a mute until a time, or quiet hours, end, in seconds
        /// since 1970.
        let unmute_at: Double?
        /// When any mute with an end does, a span's too.
        let mute_until: Double?
        let port: Int?
    }
}
