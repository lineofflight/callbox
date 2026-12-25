/// `value` at its nearest `step` within `range`: the volume slides with
/// no tick marks, which a stepped slider draws, and is saved stepped.
public func snapped(_ value: Double, step: Double, in range: ClosedRange<Double>) -> Double {
    guard step > 0 else { return value }
    let stepped = range.lowerBound + ((value - range.lowerBound) / step).rounded() * step
    return (min(max(stepped, range.lowerBound), range.upperBound) * 1000).rounded() / 1000
}

/// A setting's help as a sentence, its first letter a capital and a full
/// stop at the end, unless it trails off: `woofer config`'s dictation help
/// is written as fragments.
public func sentence(_ help: String) -> String {
    guard let first = help.first else { return help }
    let capital = help.hasPrefix("macOS") ? help : first.uppercased() + help.dropFirst()
    return capital.hasSuffix(".") || capital.hasSuffix("…") ? capital : capital + "."
}
