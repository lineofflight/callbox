import Foundation

/// What callbox is doing, as `callbox now --json` says: `n` counts the
/// changes since the daemon started, so the next ask waits for one.
public struct Now: Equatable, Decodable {
    public let n: UInt64
    public let dictating: Bool
    public let speaking: Bool

    public init(n: UInt64, dictating: Bool, speaking: Bool) {
        self.n = n
        self.dictating = dictating
        self.speaking = speaking
    }

    public static func decode(_ json: String) throws -> Now {
        try JSONDecoder().decode(Now.self, from: Data(json.utf8))
    }
}

extension Client {
    /// `callbox now --json`, at once, or once it has changed since change
    /// `n`, which may be 5 minutes. Nil when callbox does not answer, which
    /// is not reported: the watcher asks again every few seconds.
    public func now(after n: UInt64? = nil) -> Now? {
        let arguments = ["now", "--json"] + (n.map { ["--after", String($0)] } ?? [])
        let outcome = runner.run(arguments)
        guard outcome.status == 0 else { return nil }
        return try? Now.decode(outcome.stdout)
    }
}

/// The level in a message of `/level`, `{"level":0.42}`, 0 to 1; nil for
/// anything else.
public func level(_ message: String) -> Double? {
    (try? JSONDecoder().decode(LevelMessage.self, from: Data(message.utf8)))?.level
}

/// The words in a message of `/words`, `{"words":"We split"}`, all heard
/// so far; empty once a dictation has ended. Nil for anything else.
public func words(_ message: String) -> String? {
    (try? JSONDecoder().decode(WordsMessage.self, from: Data(message.utf8)))?.words
}

private struct LevelMessage: Decodable {
    let level: Double
}

private struct WordsMessage: Decodable {
    let words: String
}

/// How strong the window's glow is at `level`, 0 to 1, nil while none
/// comes: a quarter with none, so it looks lit while you pause, and full
/// at the loudest.
public func hudGlow(_ level: Double?) -> Double {
    0.25 + 0.75 * min(max(level ?? 0, 0), 1)
}

/// The window's size, Spotlight's bar: a pill of one size whatever the
/// words, so they never pull it about, and its ends round.
public let hudSize = CGSize(width: 620, height: 88)
public let hudRadius = hudSize.height / 2

/// How far from the window's sides settled words, at full strength,
/// start and end, well inside its round ends, and how wide they may be
/// there.
public let hudAcross: CGFloat = 30
public let hudRoom = hudSize.width - 2 * hudAcross

/// How far outside the room, at each end, the words fade: the oldest
/// dissolve as they run off to the left, the newest come in on the right.
/// Nothing is drawn beyond it.
public let hudFade: CGFloat = 16

/// `words` on one line, a space between each.
public func oneLine(_ words: String) -> String {
    words.split(whereSeparator: \.isWhitespace).joined(separator: " ")
}

/// Where words `width` wide start in the room: at its left while they
/// fit; else so they end at its right, the newest in view and the oldest
/// run off to the left.
public func hudOffset(width: CGFloat) -> CGFloat {
    min(0, hudRoom - width)
}

/// Where the menu bar keeps whether the window shows while you dictate:
/// its own setting, as without the menu bar there is no window.
public let showsHudKey = "showDictationHUD"

/// Whether the window shows, from what the defaults hold: on unless
/// turned off.
public func showsHud(_ stored: Any?) -> Bool {
    stored as? Bool ?? true
}
