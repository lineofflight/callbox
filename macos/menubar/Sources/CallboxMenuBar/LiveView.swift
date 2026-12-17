import AppKit
import CallboxMenuBarKit

/// Live Mode's line at the top of the dropdown, as Tailscale draws its
/// own: the title in the menu's font, a smaller line under it saying how
/// it is, and a switch on the right (`PillSwitch`), inset as a menu's
/// words are. The app keeps one, so a flipped switch finishes sliding
/// across a rebuild.
final class LiveView: NSView {
    /// Told the switch's new position when it is flipped.
    var onFlip: (Bool) -> Void = { _ in }
    private let title = NSTextField(labelWithString: "Live Mode")
    private let subtitle = NSTextField(labelWithString: "")
    private let toggle = PillSwitch()

    /// A menu item's words sit 16 points in from either side.
    private static let inset: CGFloat = 16

    init() {
        super.init(frame: .zero)
        title.font = .menuFont(ofSize: 0)
        subtitle.font = .menuFont(ofSize: NSFont.smallSystemFontSize)
        subtitle.textColor = .secondaryLabelColor
        subtitle.lineBreakMode = .byTruncatingTail
        toggle.onFlip = { [weak self] on in self?.onFlip(on) }
        toggle.setAccessibilityLabel("Live Mode")
        let words = NSStackView(views: [title, subtitle])
        words.orientation = .vertical
        words.alignment = .leading
        words.spacing = 0
        for view in [words, toggle] {
            view.translatesAutoresizingMaskIntoConstraints = false
            addSubview(view)
        }
        NSLayoutConstraint.activate([
            words.leadingAnchor.constraint(equalTo: leadingAnchor, constant: Self.inset),
            words.topAnchor.constraint(equalTo: topAnchor, constant: 3),
            words.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -3),
            toggle.leadingAnchor.constraint(greaterThanOrEqualTo: words.trailingAnchor, constant: 20),
            toggle.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -Self.inset),
            toggle.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        autoresizingMask = .width
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// The whole line takes a click, as a menu item does, not the switch
    /// alone: one on its words or beside the switch flips it too.
    override func hitTest(_ point: NSPoint) -> NSView? {
        frame.contains(point) ? self : nil
    }

    /// Taken, so the menu doesn't act on it; the click flips the switch
    /// as it comes up, the one event a menu always hands its views.
    override func mouseDown(with event: NSEvent) {}

    override func mouseUp(with event: NSEvent) {
        if bounds.contains(convert(event.locationInWindow, from: nil)) {
            toggle.press()
        }
    }

    /// Shows `state`: the title grayed out as a disabled item's is when
    /// the switch cannot be flipped, the line under it saying why. As wide
    /// as it needs, or as the menu stretched it, which an open menu never
    /// does again: shrunk to its words, the switch would slide left.
    func show(_ state: LiveSwitch) {
        toggle.isOn = state.on
        toggle.isEnabled = state.enabled
        title.textColor = state.enabled ? .labelColor : .disabledControlTextColor
        subtitle.stringValue = state.subtitle
        setFrameSize(liveLineSize(now: frame.size, fitting: fittingSize))
    }
}
