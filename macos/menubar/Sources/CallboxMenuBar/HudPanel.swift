import AppKit
import CallboxMenuBarKit

/// The window shown while you dictate, after Spotlight's bar: a pill of
/// smoked glass, dark in light mode too, what is behind it frosted
/// through, lit from within at its edge in the accent color, brighter as
/// you speak, over everything and every Space, never taking a click or
/// the keyboard. It shows empty the moment the key goes down, then your
/// words on one line, the newest always in view, the oldest running off
/// to the left.
final class HudPanel {
    static let font = NSFont.systemFont(ofSize: 30, weight: .regular)

    private let panel: NSPanel
    private let view = HudView()
    private var words = ""

    init() {
        panel = NSPanel(
            contentRect: CGRect(origin: .zero, size: hudSize),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: true
        )
        panel.level = .statusBar
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        panel.isOpaque = false
        panel.backgroundColor = .clear
        // No shadow: in dark mode the system draws a light line around a
        // window with one, a border by another name.
        panel.hasShadow = false
        panel.ignoresMouseEvents = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.animationBehavior = .none
        panel.appearance = NSAppearance(named: .darkAqua)
        panel.contentView = view
    }

    var isVisible: Bool { panel.isVisible }

    /// The window's number, for `screencapture -l` to take it alone.
    var windowNumber: Int { panel.windowNumber }

    /// Shows `words`, or none yet, on the screen under the pointer as it
    /// appears.
    func show(_ words: String) {
        let words = oneLine(words)
        guard !panel.isVisible else {
            guard words != self.words else { return }
            self.words = words
            view.words.show(words, sliding: true)
            return
        }
        let pointer = NSEvent.mouseLocation
        guard let screen = NSScreen.screens.first(where: { NSMouseInRect(pointer, $0.frame, false) }) ?? NSScreen.main else { return }
        self.words = words
        view.words.show(words, sliding: false)
        view.glow.tint()
        let frame = hudFrame(size: hudSize, in: screen.visibleFrame)
        panel.setFrame(frame, display: true)
        panel.orderFrontRegardless()
        log("hud: shown, window \(panel.windowNumber) at \(Int(frame.minX)),\(Int(frame.minY))")
    }

    /// How loud what callbox hears is, 0 to 1, for the glow; nil while no
    /// level comes, and it rests.
    func level(_ level: Double?) {
        view.glow.level = level
    }

    func hide() {
        guard panel.isVisible else { return }
        panel.orderOut(nil)
        log("hud: hidden")
        words = ""
        view.words.show("", sliding: false)
    }
}

/// What the window holds: the glass, its glow and the words, in the room
/// between its round ends.
private final class HudView: NSView {
    let glow = GlowView()
    let words = WordsView()

    init() {
        super.init(frame: CGRect(origin: .zero, size: hudSize))
        let glass = Self.glass()
        for view in [glass, glow, words] {
            view.frame = bounds
            view.autoresizingMask = [.width, .height]
            addSubview(view)
        }
        words.frame = bounds.insetBy(dx: hudAcross - hudFade, dy: 0)
    }

    required init?(coder: NSCoder) {
        fatalError("not from a nib")
    }

    /// Spotlight's glass: smoked, what is behind frosted through it. Clear
    /// glass, lightly smoked, shows about 45% of what is behind, blurred,
    /// and is still dark enough over a white page for white words: the
    /// frosted materials of NSVisualEffectView cover what is behind
    /// almost wholly over a dark one, and regular glass turns it milky.
    /// Before macOS 26, the frosted dark of a HUD.
    private static func glass() -> NSView {
        if #available(macOS 26, *) {
            let glass = NSGlassEffectView()
            glass.style = .clear
            glass.cornerRadius = hudRadius
            glass.tintColor = NSColor.black.withAlphaComponent(0.4)
            return glass
        }
        let effect = NSVisualEffectView()
        effect.material = .hudWindow
        effect.blendingMode = .behindWindow
        effect.state = .active
        effect.wantsLayer = true
        effect.layer?.cornerRadius = hudRadius
        effect.layer?.masksToBounds = true
        return effect
    }
}

/// The words on one line in the room between the window's round ends:
/// from the left while they fit, every one whole, else ending at the
/// right, the oldest running off to the left and dissolving, the newest
/// sliding in from the right, both over `hudFade` at the room's ends.
private final class WordsView: NSView {
    /// How long new words take to slide in.
    private static let slide: TimeInterval = 0.25

    private let fade = CAGradientLayer()
    private var line: CTLine?

    /// Where the words start, from the room's left, which slides.
    @objc dynamic var offset: CGFloat = 0 {
        didSet { needsDisplay = true }
    }

    override class func defaultAnimation(forKey key: NSAnimatablePropertyKey) -> Any? {
        key == "offset" ? CABasicAnimation() : super.defaultAnimation(forKey: key)
    }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        fade.colors = [NSColor.clear, .black, .black, .clear].map(\.cgColor)
        fade.startPoint = CGPoint(x: 0, y: 0.5)
        fade.endPoint = CGPoint(x: 1, y: 0.5)
        layer?.mask = fade
    }

    required init?(coder: NSCoder) {
        fatalError("not from a nib")
    }

    /// Shows `words`, sliding them to their place from where the last
    /// started, or there at once.
    func show(_ words: String, sliding: Bool) {
        let text = NSAttributedString(string: words, attributes: [
            .font: HudPanel.font,
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): NSColor.white.cgColor,
        ])
        let line = CTLineCreateWithAttributedString(text)
        self.line = line
        let to = hudOffset(width: ceil(CTLineGetTypographicBounds(line, nil, nil, nil)))
        needsDisplay = true
        let duration = sliding ? Self.slide : 0
        NSAnimationContext.runAnimationGroup { context in
            context.duration = duration
            context.timingFunction = CAMediaTimingFunction(name: .easeOut)
            animator().offset = to
        }
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        fade.frame = bounds
        let edge = Double(hudFade / max(bounds.width, 1))
        fade.locations = [0, NSNumber(value: edge), NSNumber(value: 1 - edge), 1]
        CATransaction.commit()
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let line, let context = NSGraphicsContext.current?.cgContext else { return }
        // Capitals in the middle, up and down.
        let baseline = ((bounds.height - HudPanel.font.capHeight) / 2).rounded()
        context.textMatrix = .identity
        context.textPosition = CGPoint(x: hudFade + offset, y: baseline)
        CTLineDraw(line, context)
    }
}

/// The glass's light: the accent color, as a focus ring glows, in from
/// every side, which lights up as you speak and dims in the pauses, and
/// no line anywhere. It comes from a ring just outside the glass, clipped
/// away, whose shadows fall inward: a tight one at the edge and a softer
/// one past it. Over the glass and under the words. White light was lost
/// on the glass: a faint one barely showed, and a bright one fogged it
/// over a light page.
private final class GlowView: NSView {
    /// How far the accent is lightened toward white: over a light page the
    /// glass is mid-grey, and the accent as it is, as dark as that grey,
    /// reads as a line rather than light.
    private static let lightened: CGFloat = 0.35
    /// How wide the ring is, all of it outside the glass: wider than the
    /// shadows' blur, so they fall in at full strength.
    private static let ring: CGFloat = 30
    /// How long it takes to light up as the level rises, and to dim as it
    /// falls: quick to follow a word, slow to let go of it, so it doesn't
    /// flicker between syllables.
    private static let rise: CFTimeInterval = 0.08
    private static let fall: CFTimeInterval = 0.4
    /// How strong the softer shadow is beside the tight one.
    private static let bloomed: Float = 0.6

    private let edge = CALayer()
    private let bloom = CALayer()
    private var strength = Float(hudGlow(nil))

    /// How loud what callbox hears is, 0 to 1; nil while none comes.
    var level: Double? {
        didSet {
            guard level != oldValue else { return }
            let to = Float(hudGlow(level))
            CATransaction.begin()
            CATransaction.setAnimationDuration(to > strength ? Self.rise : Self.fall)
            CATransaction.setAnimationTimingFunction(CAMediaTimingFunction(name: .easeOut))
            edge.shadowOpacity = to
            bloom.shadowOpacity = to * Self.bloomed
            CATransaction.commit()
            strength = to
        }
    }

    init() {
        super.init(frame: .zero)
        layer = CALayer()
        layer?.cornerRadius = hudRadius
        layer?.masksToBounds = true
        wantsLayer = true
        for (shadow, blur) in [(bloom, 14.0), (edge, 5.0)] {
            shadow.borderWidth = Self.ring
            shadow.borderColor = NSColor.white.cgColor
            shadow.cornerRadius = hudRadius + Self.ring
            shadow.shadowOffset = .zero
            shadow.shadowRadius = blur
            layer?.addSublayer(shadow)
        }
        edge.shadowOpacity = strength
        bloom.shadowOpacity = strength * Self.bloomed
        tint()
    }

    /// Takes the accent color as it is now, as the window appears, in case
    /// it was changed since.
    func tint() {
        var color = NSColor.controlAccentColor
        // The window is always dark.
        NSAppearance(named: .darkAqua)?.performAsCurrentDrawingAppearance {
            color = color.usingColorSpace(.sRGB) ?? color
        }
        let light = (color.blended(withFraction: Self.lightened, of: .white) ?? color).cgColor
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        edge.shadowColor = light
        bloom.shadowColor = light
        CATransaction.commit()
    }

    required init?(coder: NSCoder) {
        fatalError("not from a nib")
    }

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        edge.frame = bounds.insetBy(dx: -Self.ring, dy: -Self.ring)
        bloom.frame = edge.frame
        CATransaction.commit()
    }
}
