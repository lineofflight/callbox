import Foundation

/// The voice `--icon-demo` makes up, as `/level` would send it for an
/// agent: about 3 s of connected syllables of uneven length and loudness,
/// each rising to a crest, held a moment as a vowel is, then gliding to
/// where the next begins, only now and then dipping, as at a stop; a short
/// silence; again.
public enum MadeUpVoice {
    /// A syllable: how long it is, how loud its crest and the trough it
    /// glides to, in decibels, and whether it ends in a dip.
    struct Syllable {
        let length: TimeInterval
        let crest: Double
        let trough: Double
        var dips = false
    }

    static let syllables = [
        Syllable(length: 0.2, crest: -19, trough: -25),
        Syllable(length: 0.25, crest: -21, trough: -25),
        Syllable(length: 0.3, crest: -18, trough: -23.5, dips: true),
        Syllable(length: 0.2, crest: -19.5, trough: -25),
        Syllable(length: 0.15, crest: -18.5, trough: -25),
        Syllable(length: 0.25, crest: -20, trough: -24.5),
        Syllable(length: 0.15, crest: -18, trough: -24.5),
        Syllable(length: 0.3, crest: -18.5, trough: -24, dips: true),
        Syllable(length: 0.2, crest: -20.5, trough: -25),
        Syllable(length: 0.15, crest: -18.5, trough: -25),
        Syllable(length: 0.25, crest: -19, trough: -24),
        Syllable(length: 0.2, crest: -18, trough: -25),
        Syllable(length: 0.15, crest: -19, trough: -25),
        Syllable(length: 0.25, crest: -19.5, trough: -25),
    ]
    /// How long a syllable takes to rise, holds its crest, and dips.
    static let step: TimeInterval = 0.05
    /// How quiet a dip is, in decibels.
    static let dip = -32.0
    /// How long one go takes, its silence included.
    public static let period: TimeInterval = syllables.map(\.length).reduce(0, +) + 0.4

    /// The level `seconds` in, 0 to 1, as `/level` reads decibels: 0 at
    /// -60, 1 at -15.
    public static func level(at seconds: TimeInterval) -> Double {
        var into = seconds.truncatingRemainder(dividingBy: period)
        var from = -60.0
        for syllable in syllables {
            if into < syllable.length {
                return (decibels(into, of: syllable, from: from) + 60) / 45
            }
            into -= syllable.length
            from = syllable.trough
        }
        return 0
    }

    /// The decibels `into` a syllable that rises `from` the last one's
    /// trough.
    private static func decibels(_ into: TimeInterval, of syllable: Syllable, from: Double) -> Double {
        if into < step {
            return from + (syllable.crest - from) * into / step
        }
        if into < 2 * step {
            return syllable.crest
        }
        let glided = syllable.length - (syllable.dips ? step : 0)
        if into >= glided {
            return dip
        }
        return syllable.crest + (syllable.trough - syllable.crest) * (into - 2 * step) / (glided - 2 * step)
    }
}
