import Foundation

/// listen's state, as the daemon words it in `voice status --json`.
public enum ListenState: String, Equatable {
    case off, starting, on, waiting, failed

    /// Whether listen is on, or on its way: then the menu offers to turn
    /// it off.
    public var isOn: Bool {
        switch self {
        case .on, .starting, .waiting: return true
        case .off, .failed: return false
        }
    }
}

/// What the menu needs of `voice status --json`: whether the daemon
/// answers, whether agents are muted, and listen's state.
public struct Status: Equatable {
    public let running: Bool
    public let muted: Bool
    public let listen: ListenState

    public init(running: Bool, muted: Bool, listen: ListenState) {
        self.running = running
        self.muted = muted
        self.listen = listen
    }

    /// `{"daemon": ..., "say": ...}`, each null when it does not answer.
    public static func decode(_ json: String) throws -> Status {
        let raw = try JSONDecoder().decode(Raw.self, from: Data(json.utf8))
        return Status(
            running: raw.daemon != nil,
            muted: raw.say?.muted ?? false,
            listen: raw.daemon.flatMap { ListenState(rawValue: $0.listen.state) } ?? .off
        )
    }

    private struct Raw: Decodable {
        let daemon: Daemon?
        let say: Say?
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
