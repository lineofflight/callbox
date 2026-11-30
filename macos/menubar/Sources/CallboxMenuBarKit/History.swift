import Foundation

/// One dictation, as `callbox history --json` lists it: `number` is what
/// `callbox history copy` takes.
public struct Dictation: Decodable, Equatable {
    public let number: Int
    public let at: Int
    public let ago: String
    public let text: String

    public init(number: Int, at: Int, ago: String, text: String) {
        self.number = number
        self.at = at
        self.ago = ago
        self.text = text
    }

    /// The array `callbox history --json` prints, newest first.
    public static func decode(_ json: String) throws -> [Dictation] {
        try JSONDecoder().decode([Dictation].self, from: Data(json.utf8))
    }
}

/// A dictation as one menu line: newlines become spaces, the ends are
/// trimmed, and past `limit` characters it is cut to `limit - 1` and an
/// ellipsis. Counted in characters, so an emoji is never split. After
/// OpenWhisperer's `TranscriptHistoryBuffer.menuLabel`.
public func menuLabel(_ text: String, limit: Int = 50) -> String {
    let flat = text
        .replacingOccurrences(of: "\r\n", with: " ")
        .replacingOccurrences(of: "\n", with: " ")
        .replacingOccurrences(of: "\r", with: " ")
        .trimmingCharacters(in: .whitespacesAndNewlines)
    guard limit >= 1, flat.count > limit else { return flat }
    return flat.prefix(limit - 1) + "…"
}
