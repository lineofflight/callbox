import Foundation

/// The voice `--icon-demo` makes up, as `/level` would send it: syllables
/// of uneven length and loudness, each hitting at once, held a moment as
/// a vowel is, then falling away fast; a pause; again.
public enum MadeUpVoice {
    /// Each syllable's length and its peak, in order.
    static let syllables: [(length: TimeInterval, peak: Double)] = [
        (0.22, 0.9), (0.18, 0.45), (0.3, 0.75), (0.16, 0.3),
        (0.26, 0.95), (0.2, 0.55), (0.34, 0.8), (0.18, 0.4),
        (0.24, 0.7), (0.2, 0.85), (0.28, 0.35), (0.22, 0.65),
    ]
    /// How long a syllable holds its peak, and the time constant it falls
    /// with after.
    static let hold: TimeInterval = 0.06
    static let fall: TimeInterval = 0.04
    /// How long one go takes, its pause included.
    public static let period: TimeInterval = 3.6

    /// The level `seconds` in, 0 to 1.
    public static func level(at seconds: TimeInterval) -> Double {
        var into = seconds.truncatingRemainder(dividingBy: period)
        for syllable in syllables {
            if into < syllable.length {
                return into < hold ? syllable.peak : syllable.peak * exp(-(into - hold) / fall)
            }
            into -= syllable.length
        }
        return 0
    }
}
