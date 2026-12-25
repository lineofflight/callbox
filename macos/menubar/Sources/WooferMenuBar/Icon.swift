import AppKit
import WooferMenuBarKit

/// The menu bar icon, the speaker cone, drawn from an `IconShape` in a
/// 20 by 20 point image. At rest, paused and muted it is a template image,
/// so macOS colours it for the menu bar, light, dark or tinted; a
/// dictation and an agent speaking take their own colours, a shade for a
/// light menu bar and one for a dark, resolved as the image is drawn. A
/// badge has a colour of its own, which a template would lose, so under
/// one the woofer is drawn black or white here.
enum Icon {
    static let size = NSSize(width: iconSize, height: iconSize)

    static func image(_ shape: IconShape) -> NSImage {
        let template = shape.tint == .template && shape.badge == nil
        let image = NSImage(size: size, flipped: false) { rect in
            draw(shape, in: rect, color: template || shape.tint != .template ? color(shape.tint) : dynamic(light: 0x000000, dark: 0xFFFFFF))
            return true
        }
        image.isTemplate = template
        return image
    }

    /// The tint's shades, resolved as the image is drawn; black for a
    /// template, which macOS colours itself.
    static func color(_ tint: IconTint) -> NSColor {
        guard let shades = tint.shades else { return .black }
        return dynamic(light: shades.light, dark: shades.dark)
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
    /// in a layer of its own, so the slash's and the badge's margins cut
    /// through it alone, and the layer laid down at the shape's opacity;
    /// the slash and the badge over it, whole.
    static func draw(_ shape: IconShape, in rect: NSRect, color: NSColor) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        let center = NSPoint(x: rect.midX, y: rect.midY)
        context.saveGState()
        context.setAlpha(shape.opacity)
        context.beginTransparencyLayer(auxiliaryInfo: nil)
        color.set()
        if shape.driver > 0 {
            context.saveGState()
            context.setAlpha(shape.driverOpacity)
            NSBezierPath(ovalIn: circle(center, shape.driver)).fill()
            context.restoreGState()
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
            let path = outline(ring, center)
            path.lineWidth = ring.width
            path.stroke()
            context.restoreGState()
        }
        context.setBlendMode(.clear)
        if shape.slash > 0 {
            slash(center, width: shape.slash + 1.6).stroke()
        }
        let dot = shape.badge.map { NSPoint(x: center.x + $0.offset, y: center.y - $0.offset) }
        if let badge = shape.badge, let dot {
            NSBezierPath(ovalIn: circle(dot, badge.radius + badge.margin)).fill()
        }
        context.endTransparencyLayer()
        context.restoreGState()
        if shape.slash > 0 {
            color.set()
            slash(center, width: shape.slash).stroke()
        }
        if let badge = shape.badge, let dot {
            Self.color(badge.tint).set()
            NSBezierPath(ovalIn: circle(dot, badge.radius)).fill()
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

    /// The ring's line: a whole circle, or the arcs its gaps leave.
    private static func outline(_ ring: IconRing, _ center: NSPoint) -> NSBezierPath {
        guard ring.gaps != .none else { return NSBezierPath(ovalIn: circle(center, ring.radius)) }
        let path = NSBezierPath()
        for arc in ring.gaps.arcs {
            let start = arc.lowerBound * .pi / 180
            path.move(to: NSPoint(x: center.x + ring.radius * cos(start), y: center.y + ring.radius * sin(start)))
            path.appendArc(withCenter: center, radius: ring.radius, startAngle: arc.lowerBound, endAngle: arc.upperBound)
        }
        return path
    }

    private static func circle(_ center: NSPoint, _ radius: CGFloat) -> NSRect {
        NSRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2)
    }

    /// Every state on the sheet as a PNG at `scale` times, for a look:
    /// `WooferMenuBar --icon out.png`. One row as a light menu bar shows
    /// it, a template black, and one as a dark one does, white; each
    /// state named under it.
    static func sheet(scale: CGFloat) -> Data? {
        let cell = NSSize(width: 56, height: 40)
        let light: (NSAppearance.Name, NSColor, NSColor, NSColor) = (.aqua, rgb(0xF2F2F2), .black, rgb(0x6E6E73))
        let dark: (NSAppearance.Name, NSColor, NSColor, NSColor) = (.darkAqua, rgb(0x1F1F1F), .white, rgb(0x98989D))
        let states = iconSheet.map { ($0.label, iconShape($0.state)) }
        let rows = [(light, states), (dark, states)]
        let columns = rows.map(\.1.count).max() ?? 0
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
        for (row, ((name, bar, template, label), cells)) in rows.enumerated() {
            let y = CGFloat(rows.count - 1 - row) * cell.height
            bar.setFill()
            NSRect(x: 0, y: y, width: cell.width * CGFloat(columns), height: cell.height).fill()
            NSAppearance(named: name)?.performAsCurrentDrawingAppearance {
                for (column, (title, shape)) in cells.enumerated() {
                    let x = CGFloat(column) * cell.width
                    let tile = NSRect(x: x + (cell.width - size.width) / 2, y: y + 16, width: size.width, height: size.height)
                    draw(shape, in: tile, color: shape.tint == .template ? template : color(shape.tint))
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
}
