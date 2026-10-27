import AppKit

/// The menu bar icon: a microphone, drawn as a template image so macOS
/// colours it for the menu bar, light or dark. An 18 by 18 point image,
/// the glyph on a 16 point grid inside it, strokes 1.5 points wide to
/// match the menu bar's regular text.
enum Icon {
    static let size = NSSize(width: 18, height: 18)

    static func template() -> NSImage {
        let image = NSImage(size: size, flipped: false) { rect in
            NSColor.black.setStroke()
            draw(in: rect)
            return true
        }
        image.isTemplate = true
        return image
    }

    /// The glyph, stroked in the current colour, in `rect`'s 18 point
    /// space: the capsule, the cradle under it, the stem and the base.
    /// Set half a point low: the capsule is the glyph's weight, so
    /// centred by geometry it would sit high.
    static func draw(in rect: NSRect) {
        let path = NSBezierPath()
        path.lineWidth = 1.5
        path.lineCapStyle = .round
        path.lineJoinStyle = .round
        let x = rect.minX + 1
        let y = rect.minY + 0.5
        path.appendRoundedRect(
            NSRect(x: x + 5.75, y: y + 6.75, width: 4.5, height: 7.5),
            xRadius: 2.25, yRadius: 2.25
        )
        path.move(to: NSPoint(x: x + 3.75, y: y + 8.5))
        path.appendArc(
            withCenter: NSPoint(x: x + 8, y: y + 8.5),
            radius: 4.25, startAngle: 180, endAngle: 360
        )
        path.move(to: NSPoint(x: x + 8, y: y + 4.25))
        path.line(to: NSPoint(x: x + 8, y: y + 2))
        path.move(to: NSPoint(x: x + 5.5, y: y + 1.75))
        path.line(to: NSPoint(x: x + 10.5, y: y + 1.75))
        path.stroke()
    }

    /// The icon as a PNG at `scale` times its size, black on white, for a
    /// look at it: `VoiceMenuBar --icon out.png`.
    static func png(scale: CGFloat) -> Data? {
        let pixels = Int(size.width * scale)
        guard let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels,
            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
        ), let context = NSGraphicsContext(bitmapImageRep: rep) else {
            return nil
        }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = context
        context.cgContext.scaleBy(x: scale, y: scale)
        NSColor.white.setFill()
        NSRect(origin: .zero, size: size).fill()
        NSColor.black.setStroke()
        draw(in: NSRect(origin: .zero, size: size))
        NSGraphicsContext.restoreGraphicsState()
        return rep.representation(using: .png, properties: [:])
    }
}
