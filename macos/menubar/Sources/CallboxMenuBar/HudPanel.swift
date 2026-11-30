import AppKit
import CallboxMenuBarKit

/// The window shown while you dictate, after Spotlight's bar: a pill of
/// smoked glass, dark in light mode too, what is behind it frosted
/// through, over everything and every Space, never taking a click or the
/// keyboard. It shows empty the moment the key goes down, then your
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
        let frame = hudFrame(size: hudSize, in: screen.visibleFrame)
        panel.setFrame(frame, display: true)
        panel.orderFrontRegardless()
        log("hud: shown, window \(panel.windowNumber) at \(Int(frame.minX)),\(Int(frame.minY))")
    }

    func hide() {
        guard panel.isVisible else { return }
        panel.orderOut(nil)
        log("hud: hidden")
        words = ""
        view.words.show("", sliding: false)
    }
}

/// What the window holds: the glass and the words, in the room between
/// its round ends.
private final class HudView: NSView {
    let words = WordsView()

    init() {
        super.init(frame: CGRect(origin: .zero, size: hudSize))
        let glass = Self.glass()
        for view in [glass, words] {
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
