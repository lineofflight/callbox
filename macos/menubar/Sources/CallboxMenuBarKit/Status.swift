import Foundation

/// dictation's state, as the daemon words it in `callbox status --json`.
public enum DictationState: String, Equatable {
    case off, starting, on, waiting, failed

    /// Whether dictation is on, or on its way: then You's switch shows on.
    public var isOn: Bool {
        switch self {
        case .on, .starting, .waiting: return true
        case .off, .failed: return false
        }
    }
}

/// What the menu needs of `callbox status --json`: whether the daemon
/// answers, whether agents are muted, dictation's state, the last mutes
/// asked for, newest first, and, while quiet hours are what mutes, when
/// they end.
public struct Status: Equatable {
    public let running: Bool
    public let muted: Bool
    public let dictation: DictationState
    public let recentMutes: [MuteChoice]
    /// When quiet hours end, as the clock reads it, `07:00`, while they
    /// are what mutes; else nil.
    public let quietUntil: String?
    /// The port speech answers on, where the level and the words are
    /// sent; nil while it does not answer.
    public let speechPort: Int?

    public init(running: Bool, muted: Bool, dictation: DictationState, recentMutes: [MuteChoice] = [], quietUntil: String? = nil, speechPort: Int? = nil) {
        self.running = running
        self.muted = muted
        self.dictation = dictation
        self.recentMutes = recentMutes
        self.quietUntil = quietUntil
        self.speechPort = speechPort
    }

    /// `{"daemon": ..., "speech": ...}`, each null when it does not answer;
    /// a time is read as a clock in `zone` reads it.
    public static func decode(_ json: String, zone: TimeZone = .current) throws -> Status {
        let raw = try JSONDecoder().decode(Raw.self, from: Data(json.utf8))
        let quietUntil: String? = raw.speech.flatMap { speech in
            guard speech.quiet_hours == true, let end = speech.unmute_at else { return nil }
            var calendar = Calendar(identifier: .gregorian)
            calendar.timeZone = zone
            let time = calendar.dateComponents([.hour, .minute], from: Date(timeIntervalSince1970: end))
            return String(format: "%02d:%02d", time.hour ?? 0, time.minute ?? 0)
        }
        return Status(
            running: raw.daemon != nil,
            muted: raw.speech?.muted ?? false,
            dictation: raw.daemon.flatMap { DictationState(rawValue: $0.dictation.state) } ?? .off,
            recentMutes: (raw.recent_mutes ?? []).map { MuteChoice(title: $0.title, argument: $0.when) },
            quietUntil: quietUntil,
            speechPort: raw.speech?.port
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
        let dictation: Part
    }

    private struct Part: Decodable {
        let state: String
    }

    private struct Speech: Decodable {
        let muted: Bool?
        let quiet_hours: Bool?
        /// When a mute until a time, or quiet hours, end, in seconds
        /// since 1970.
        let unmute_at: Double?
        let port: Int?
    }
}
