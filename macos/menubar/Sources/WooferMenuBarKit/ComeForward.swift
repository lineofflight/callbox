import Foundation

/// When the Settings window must come to the front again after it opened.
/// Opened over an app in full screen, macOS switches to a desktop Space,
/// and only once there puts the app last used in it in front, over the
/// window. Bounded in time and count, so a Space or an app you go to
/// yourself stays in front.
public struct ComeForward {
    /// How long after opening the switch may take to land.
    static let patience: TimeInterval = 2
    /// How long after it lands the app that was there may still come
    /// forward.
    static let settling: TimeInterval = 0.5

    private enum Phase {
        case idle
        case opened(Date)
        case landed(Date)
    }

    private var phase = Phase.idle

    public init() {}

    /// The window was opened at `now`.
    public mutating func opened(at now: Date) {
        phase = .opened(now)
    }

    /// The Space changed at `now`, `toWindow` when the window is in the
    /// new one: whether to bring it forward.
    public mutating func switched(at now: Date, toWindow: Bool) -> Bool {
        guard case .opened(let opened) = phase, toWindow else { return false }
        guard now.timeIntervalSince(opened) <= Self.patience else {
            phase = .idle
            return false
        }
        phase = .landed(now)
        return true
    }

    /// Another app came to the front at `now`: whether to bring the
    /// window forward again.
    public mutating func overtaken(at now: Date) -> Bool {
        guard case .landed(let landed) = phase else { return false }
        phase = .idle
        return now.timeIntervalSince(landed) <= Self.settling
    }
}
