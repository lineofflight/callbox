import CoreGraphics

/// Live Mode's switch in the menu, its track and knob: a fifth bigger
/// than macOS's own 36 by 20, so it reads beside the menu's words.
public enum Pill {
    public static let size = CGSize(width: 43, height: 24)
    /// How far the knob sits in from the track's edge.
    public static let inset: CGFloat = 2.4

    /// The knob in `track`, `position` 0 off, at the left, to 1 on.
    public static func knob(in track: CGRect, at position: CGFloat) -> CGRect {
        let side = track.height - inset * 2
        let travel = track.width - side - inset * 2
        return CGRect(x: track.minX + inset + travel * position, y: track.minY + inset, width: side, height: side)
    }
}

/// Live Mode's line at `fitting`, the size its words and switch need, now
/// it is `now`: as wide as the menu stretched it, or wider should the
/// words need it, so the switch at its right stays put as the words
/// change in an open menu, which never stretches it back.
public func liveLineSize(now: CGSize, fitting: CGSize) -> CGSize {
    CGSize(width: max(now.width, fitting.width), height: fitting.height)
}
