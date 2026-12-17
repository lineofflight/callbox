import AppKit
import CallboxMenuBarKit

/// The menu bar icon, the speaker cone, drawn from an `IconShape` in a
/// 20 by 20 point image. At rest, paused and muted it is a template image,
/// so macOS colours it for the menu bar, light, dark or tinted; a
/// dictation and an agent speaking take their own colours, a shade for a
/// light menu bar and one for a dark, resolved as the image is drawn.
enum Icon {
    static let size = NSSize(width: iconSize, height: iconSize)

    static func image(_ shape: IconShape) -> NSImage {
        let image = NSImage(size: size, flipped: false) { rect in
            draw(shape, in: rect, color: color(shape.tint))
            return true
        }
        image.isTemplate = shape.tint == .template
        return image
    }

    /// Warm orange, your voice; calm blue, an agent's. Each darker on a
    /// light menu bar, to stand out on it.
    static func color(_ tint: IconTint) -> NSColor {
        switch tint {
        case .template: .black
        case .dictating: dynamic(light: 0xE86A00, dark: 0xFF7A00)
        case .agent: dynamic(light: 0x007AFF, dark: 0x33A1FF)
        }
    }

    private static func dynamic(light: Int, dark: Int) -> NSColor {
        NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? rgb(dark) : rgb(light)
        }
    }

    private static func rgb(_ hex: Int) -> NSColor {
        NSColor(
            srgbRed: CGFloat(hex >> 16 & 0xFF) / 255,
            green: CGFloat(hex >> 8 & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255,
            alpha: 1
        )
    }

    /// `shape` in `color`, in `rect`'s 20 point space. The cone is drawn
    /// in a layer of its own, so the slash's margin cuts through it alone,
    /// and the layer laid down at the shape's opacity for the menu bar it
    /// is drawn on, or `opacity`; the slash over it, whole.
    static func draw(_ shape: IconShape, in rect: NSRect, color: NSColor, opacity: CGFloat? = nil) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        let center = NSPoint(x: rect.midX, y: rect.midY)
        let dark = NSAppearance.currentDrawing().bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        context.saveGState()
        context.setAlpha(opacity ?? (dark ? shape.darkOpacity : shape.opacity))
        context.beginTransparencyLayer(auxiliaryInfo: nil)
        color.set()
        if shape.driver > 0 {
            NSBezierPath(ovalIn: circle(center, shape.driver)).fill()
        }
        if let pause = shape.pause {
            for side in [-1.0, 1.0] {
                let x = center.x + side * (pause.gap + pause.width) / 2
                let bar = NSRect(x: x - pause.width / 2, y: center.y - pause.height / 2, width: pause.width, height: pause.height)
                NSBezierPath(roundedRect: bar, xRadius: pause.width / 2, yRadius: pause.width / 2).fill()
            }
        }
        for ring in shape.rings {
            context.saveGState()
            context.setAlpha(ring.opacity)
            let path = NSBezierPath(ovalIn: circle(center, ring.radius))
            path.lineWidth = ring.width
            path.stroke()
            context.restoreGState()
        }
        context.setBlendMode(.clear)
        if shape.slash > 0 {
            slash(center, width: shape.slash + 1.6).stroke()
        }
        context.endTransparencyLayer()
        context.restoreGState()
        if shape.slash > 0 {
            color.set()
            slash(center, width: shape.slash).stroke()
        }
    }

    /// The slash, at 45 degrees from top left to bottom right, its round
    /// ends on the bezel.
    private static func slash(_ center: NSPoint, width: CGFloat) -> NSBezierPath {
        let reach: CGFloat = 6.9
        let path = NSBezierPath()
        path.move(to: NSPoint(x: center.x - reach, y: center.y + reach))
        path.line(to: NSPoint(x: center.x + reach, y: center.y - reach))
        path.lineWidth = width
        path.lineCapStyle = .round
        return path
    }

    private static func circle(_ center: NSPoint, _ radius: CGFloat) -> NSRect {
        NSRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2)
    }

    /// Every state on the sheet as a PNG at `scale` times, for a look:
    /// `CallboxMenuBar --icon out.png`. One row as a light menu bar shows
    /// it, a template black, and one as a dark one does, white; then, on
    /// the dark one, a voice silent and at its peak dimmed each way it
    /// could be, A, B and C, B the one drawn; each named under it.
    static func sheet(scale: CGFloat) -> Data? {
        let cell = NSSize(width: 52, height: 40)
        let columns = max(iconSheet.count, darkOptions.count * 2)
        let rows: [(NSAppearance.Name, NSColor, NSColor, NSColor, [(String, IconShape, NSColor?, CGFloat?)])] = [
            (.aqua, rgb(0xF2F2F2), .black, rgb(0x6E6E73), states),
            (.darkAqua, rgb(0x1F1F1F), .white, rgb(0x98989D), states),
            (.darkAqua, rgb(0x1F1F1F), .white, rgb(0x98989D), options(.dictating)),
            (.darkAqua, rgb(0x1F1F1F), .white, rgb(0x98989D), options(.agent)),
        ]
        let width = Int(cell.width * CGFloat(columns) * scale)
        let height = Int(cell.height * CGFloat(rows.count) * scale)
        guard let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height,
            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
        ), let context = NSGraphicsContext(bitmapImageRep: rep) else {
            return nil
        }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = context
        context.cgContext.scaleBy(x: scale, y: scale)
        for (row, (name, bar, template, label, cells)) in rows.enumerated() {
            let y = CGFloat(rows.count - 1 - row) * cell.height
            bar.setFill()
            NSRect(x: 0, y: y, width: cell.width * CGFloat(columns), height: cell.height).fill()
            NSAppearance(named: name)?.performAsCurrentDrawingAppearance {
                for (column, (title, shape, tint, opacity)) in cells.enumerated() {
                    let x = CGFloat(column) * cell.width
                    let tile = NSRect(x: x + (cell.width - size.width) / 2, y: y + 16, width: size.width, height: size.height)
                    draw(shape, in: tile, color: tint ?? (shape.tint == .template ? template : color(shape.tint)), opacity: opacity)
                    let text = NSAttributedString(string: title, attributes: [
                        .font: NSFont.systemFont(ofSize: 5.5, weight: .medium),
                        .foregroundColor: label,
                    ])
                    let bounds = text.size()
                    text.draw(at: NSPoint(x: x + (cell.width - bounds.width) / 2, y: y + 5))
                }
            }
        }
        NSGraphicsContext.restoreGraphicsState()
        return rep.representation(using: .png, properties: [:])
    }

    private static var states: [(String, IconShape, NSColor?, CGFloat?)] {
        iconSheet.map { ($0.label, iconShape($0.state, breath: 1), nil, nil) }
    }

    /// The ways a voice could dim in silence on a dark menu bar: as on a
    /// light one, half; less, as drawn; or not at all, blended halfway
    /// toward a gray instead.
    private static let darkOptions: [(name: String, opacity: CGFloat?, gray: Bool)] = [
        ("A 0.5", 0.5, false),
        ("B 0.7", nil, false),
        ("C gray", 1, true),
    ]

    /// A voice in `tint`, silent then at its peak, each way it could dim.
    private static func options(_ tint: IconTint) -> [(String, IconShape, NSColor?, CGFloat?)] {
        let state = { (level: Double) in tint == .agent ? CallboxIconState.agentSpeaking(level: level) : .dictating(level: level) }
        let label = tint == .agent ? "agent" : "dictating"
        return darkOptions.flatMap { option -> [(String, IconShape, NSColor?, CGFloat?)] in
            let silent = iconShape(state(0), breath: 1)
            let dark = rgb(tint == .agent ? 0x33A1FF : 0xFF7A00)
            let gray = option.gray ? dark.blended(withFraction: 0.5, of: rgb(0x6E6E73)) : nil
            return [
                ("\(option.name) \(label)", silent, gray, option.opacity),
                ("\(option.name) peak", iconShape(state(1)), nil, nil),
            ]
        }
    }
}
