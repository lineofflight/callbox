import Foundation

/// listen's state, as the daemon words it in `voice status --json`.
public enum ListenState: String, Equatable {
    case off, starting, on, waiting, failed

    /// Whether listen is on, or on its way: then You's switch shows on.
    public var isOn: Bool {
        switch self {
        case .on, .starting, .waiting: return true
        case .off, .failed: return false
        }
    }
}

/// What the menu needs of `voice status --json`: whether the daemon
/// answers, whether agents are muted, listen's state, and the last mutes
/// asked for, newest first.
public struct Status: Equatable {
    public let running: Bool
    public let muted: Bool
    public let listen: ListenState
    public let recentMutes: [MuteChoice]

    public init(running: Bool, muted: Bool, listen: ListenState, recentMutes: [MuteChoice] = []) {
        self.running = running
        self.muted = muted
        self.listen = listen
        self.recentMutes = recentMutes
    }

    /// `{"daemon": ..., "say": ...}`, each null when it does not answer.
    public static func decode(_ json: String) throws -> Status {
        let raw = try JSONDecoder().decode(Raw.self, from: Data(json.utf8))
        return Status(
            running: raw.daemon != nil,
            muted: raw.say?.muted ?? false,
            listen: raw.daemon.flatMap { ListenState(rawValue: $0.listen.state) } ?? .off,
            recentMutes: (raw.recent_mutes ?? []).map { MuteChoice(title: $0.title, argument: $0.when) }
        )
    }

    private struct Raw: Decodable {
        let daemon: Daemon?
        let say: Say?
        let recent_mutes: [RecentMute]?
    }

    private struct RecentMute: Decodable {
        let when: String
        let title: String
    }

    private struct Daemon: Decodable {
        let listen: Part
    }

    private struct Part: Decodable {
        let state: String
    }

    private struct Say: Decodable {
        let muted: Bool?
    }
}
