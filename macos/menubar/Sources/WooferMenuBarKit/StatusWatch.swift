import Foundation

/// woofer's status as You follows it: asked for again and again while
/// dictation waits for a grant or starts, through woofer starting again
/// once Accessibility comes, when it does not answer for a while.
public struct StatusWatch {
    /// How long woofer may go unanswering before it counts as gone, as
    /// long as `woofer dictation on` gives it.
    static let patience: TimeInterval = 30

    /// What to show: as last read, or dictation starting while woofer
    /// starts again.
    public private(set) var status: Status?
    /// When dictation was last seen on its way; nil once it is not.
    private var onItsWay: Date?

    public init() {}

    /// Whether to ask again soon.
    public var polls: Bool { onItsWay != nil }

    /// Takes the status as `read` at `now`, nil when `woofer status` did
    /// not answer.
    public mutating func read(_ read: Status?, at now: Date) {
        if let read, read.running {
            status = read
            onItsWay = read.dictation == .waiting || read.dictation == .starting ? now : nil
        } else if let onItsWay, let status, now.timeIntervalSince(onItsWay) <= Self.patience {
            self.status = status.startingAgain()
        } else {
            status = read
            onItsWay = nil
        }
    }
}
