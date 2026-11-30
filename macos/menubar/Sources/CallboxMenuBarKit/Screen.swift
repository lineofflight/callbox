import CoreGraphics

/// Where the Settings window goes so it opens on the screen whose menu bar
/// was used, `screen`: nil when its middle is on that screen already, so
/// a window you placed there stays put; else in the middle of `visible`,
/// that screen less its menu bar and Dock, its title bar kept on it.
/// macOS would put it back wherever it last was, another screen perhaps.
public func moved(_ window: CGRect, to screen: CGRect, visible: CGRect) -> CGRect? {
    if screen.contains(CGPoint(x: window.midX, y: window.midY)) {
        return nil
    }
    let x = max(visible.minX, min(visible.midX - window.width / 2, visible.maxX - window.width))
    let y = min(visible.maxY - window.height, max(visible.minY, visible.midY - window.height / 2))
    return CGRect(x: x, y: y, width: window.width, height: window.height)
}

/// Where the window shown while you dictate goes on a screen, `visible`
/// less its menu bar and Dock: in the middle across, its top a little
/// above the middle, where Spotlight's is, 24 points off every edge, on
/// whole points.
public func hudFrame(size: CGSize, in visible: CGRect) -> CGRect {
    let inside = visible.insetBy(dx: 24, dy: 24)
    let x = max(inside.minX, min(visible.midX - size.width / 2, inside.maxX - size.width))
    let y = max(inside.minY, min(visible.minY + visible.height * 0.64 - size.height, inside.maxY - size.height))
    return CGRect(x: x.rounded(), y: y.rounded(), width: size.width, height: size.height)
}
