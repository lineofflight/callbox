import AppKit

/// Live Mode's switch, drawn here: AppKit grays a stock NSSwitch out
/// whenever another app is in front, as one is while the menu is open, so
/// its color would come and go. This one is the accent color when on and
/// a light gray when off, with a white knob, whatever is in front, and
/// fades to half when it can't be flipped.
final class PillSwitch: NSView {
    /// Told the new position when it is flipped.
    var onFlip: (Bool) -> Void = { _ in }

    /// On or off; the knob slides there while it is on screen.
    var isOn = false {
        didSet {
            guard isOn != oldValue else { return }
            let to: CGFloat = isOn ? 1 : 0
            if window == nil {
                position = to
            } else {
                NSAnimationContext.runAnimationGroup { context in
                    context.duration = 0.15
                    animator().position = to
                }
            }
            setAccessibilityValue(isOn)
        }
    }

    var isEnabled = true {
        didSet { alphaValue = isEnabled ? 1 : 0.5 }
    }

    /// Where the knob is, 0 off to 1 on.
    @objc dynamic var position: CGFloat = 0 {
        didSet { needsDisplay = true }
    }

    static let size = NSSize(width: 36, height: 20)
    /// How far the knob sits in from the track's edge.
    private static let inset: CGFloat = 2

    init() {
        super.init(frame: NSRect(origin: .zero, size: Self.size))
        setAccessibilityElement(true)
        setAccessibilityRole(.checkBox)
        setAccessibilitySubrole(.switch)
        setAccessibilityValue(false)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override var intrinsicContentSize: NSSize { Self.size }

    override static func defaultAnimation(forKey key: NSAnimatablePropertyKey) -> Any? {
        key == "position" ? CABasicAnimation() : super.defaultAnimation(forKey: key)
    }

    override func draw(_ dirtyRect: NSRect) {
        let track = NSRect(
            x: bounds.midX - Self.size.width / 2,
            y: bounds.midY - Self.size.height / 2,
            width: Self.size.width,
            height: Self.size.height)
        let radius = track.height / 2
        let pill = NSBezierPath(roundedRect: track, xRadius: radius, yRadius: radius)
        NSColor.quaternaryLabelColor.setFill()
        pill.fill()
        NSColor.controlAccentColor.withAlphaComponent(position).setFill()
        pill.fill()
        let side = track.height - Self.inset * 2
        let travel = track.width - side - Self.inset * 2
        let knob = NSRect(
            x: track.minX + Self.inset + travel * position,
            y: track.minY + Self.inset,
            width: side,
            height: side)
        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow()
        shadow.shadowColor = NSColor.black.withAlphaComponent(0.3)
        shadow.shadowOffset = NSSize(width: 0, height: -0.5)
        shadow.shadowBlurRadius = 1.5
        shadow.set()
        NSColor.white.setFill()
        NSBezierPath(ovalIn: knob).fill()
        NSGraphicsContext.restoreGraphicsState()
    }

    /// Taken, so the menu doesn't act on it; the click flips the switch
    /// as it comes up, the one event a menu always hands its views.
    override func mouseDown(with event: NSEvent) {}

    override func mouseUp(with event: NSEvent) {
        let inside = bounds.contains(convert(event.locationInWindow, from: nil))
        if isEnabled && inside {
            flip()
        }
    }

    override func accessibilityPerformPress() -> Bool {
        guard isEnabled else { return false }
        flip()
        return true
    }

    override func isAccessibilityEnabled() -> Bool { isEnabled }

    private func flip() {
        isOn.toggle()
        onFlip(isOn)
    }
}
