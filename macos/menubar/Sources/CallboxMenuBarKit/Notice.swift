import Foundation

/// Why callbox typed nothing of the last dictation, or the key started
/// none, as `callbox now --json` says it: a reason, never the words. `n`
/// counts them, so the same reason twice is two notices; `kept` says the
/// words are in the history the menu lists; `held`, where secure input
/// lasts, says which app holds it.
public struct Notice: Equatable, Decodable {
    public let n: UInt64
    public let why: String
    public let kept: Bool
    public let held: String?

    public init(n: UInt64, why: String, kept: Bool = false, held: String? = nil) {
        self.n = n
        self.why = why
        self.kept = kept
        self.held = held
    }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        n = try values.decode(UInt64.self, forKey: .n)
        why = try values.decode(String.self, forKey: .why)
        kept = try values.decodeIfPresent(Bool.self, forKey: .kept) ?? false
        held = try values.decodeIfPresent(String.self, forKey: .held)
    }

    private enum CodingKeys: String, CodingKey {
        case n, why, kept, held
    }
}

/// What the window says of a notice, in place of your words, so it is
/// never taken for them: a line, an aside after it, dimmer, and an SF
/// Symbol before it.
public struct NoticeLine: Equatable {
    public let text: String
    public let aside: String?
    public let symbol: String

    public init(text: String, aside: String?, symbol: String) {
        self.text = text
        self.aside = aside
        self.symbol = symbol
    }
}

/// The line for `notice`. A reason this menu bar does not know, from a
/// newer callbox, still says nothing was typed.
public func noticeLine(_ notice: Notice) -> NoticeLine {
    let (text, symbol): (String, String) = switch (notice.why, notice.held) {
    case ("window", _): ("Not typed: its window didn't come back", "exclamationmark.circle")
    case ("app", _): ("Not typed: no app for Live Mode is open", "exclamationmark.circle")
    case ("secure", nil): ("Not typed into a password field", "lock")
    case let ("secure", held?): ("Not typed: \(held)", "lock")
    case ("blocked", nil): ("Can't dictate: secure input is on", "lock")
    case let ("blocked", held?): ("Can't dictate: \(held)", "lock")
    case ("typing", _): ("Not typed: typing failed", "exclamationmark.circle")
    case ("recogniser", _): ("Not heard: the recogniser failed", "exclamationmark.circle")
    case ("silence", _): ("Not heard: the microphone sent only silence", "mic.slash")
    default: ("Nothing typed", "exclamationmark.circle")
    }
    return NoticeLine(text: text, aside: notice.kept ? "It's in the menu" : nil, symbol: symbol)
}

/// A notice's type size: smaller than your words, so it is never taken
/// for them.
public let noticeFontSize: CGFloat = 20

/// The type size for a notice `width` wide at `noticeFontSize`, its symbol
/// and all: that size where it fits the room between the window's round
/// ends, else smaller, to a whole point, until it does.
public func noticeSize(width: CGFloat) -> CGFloat {
    guard width > hudRoom else { return noticeFontSize }
    return (noticeFontSize * hudRoom / width).rounded(.down)
}

/// How long the window shows a notice, unless a dictation starts first.
public let noticeSeconds: TimeInterval = 4

/// Which notices the window shows: each once, as it comes. One already
/// there as the window first hears from callbox, after it starts or once
/// callbox answers again, is old news.
public struct Notices {
    /// The last notice seen; nil before the first answer.
    private var seen: UInt64??

    public init() {}

    /// The notice to show of `now`, if any; nil for `now` tells that
    /// callbox does not answer.
    @discardableResult
    public mutating func heard(_ now: Now?) -> Notice? {
        guard let now else {
            seen = nil
            return nil
        }
        let notice = now.notice
        defer { seen = .some(notice?.n) }
        guard let seen, let notice, notice.n != seen else { return nil }
        return notice
    }
}
