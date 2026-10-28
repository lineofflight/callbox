import AppKit

/// The menu bar icon: the app icon's vintage microphone, its slatted
/// head tilted on its stand, drawn as a template image so macOS colours
/// it for the menu bar, light or dark. An 18 by 18 point image, the
/// glyph about as tall as the system's microphone symbol, its frame,
/// slats and stand 1.5 points wide to match the menu bar's regular text.
enum Icon {
    static let size = NSSize(width: 18, height: 18)

    static func template() -> NSImage {
        let image = NSImage(size: size, flipped: false) { rect in
            NSColor.black.set()
            draw(in: rect)
            return true
        }
        image.isTemplate = true
        return image
    }

    /// The glyph, in the current colour, in `rect`'s 18 point space: the
    /// head, with 4 slots cut across it, and its neck, tilted 12 degrees
    /// on the pivot as the app icon's are; the stem and the foot upright
    /// under them. Set ¾ point left: the head leans right, so centred by
    /// geometry the glyph would sit right.
    static func draw(in rect: NSRect) {
        let x = rect.minX - 0.75
        let y = rect.minY
        let head = NSBezierPath(
            roundedRect: NSRect(x: x + 5.25, y: y + 6, width: 7.5, height: 10.5),
            xRadius: 3.25, yRadius: 3.25
        )
        for slot in [7.75, 9.75, 11.75, 13.75] {
            head.appendRoundedRect(
                NSRect(x: x + 6.75, y: y + slot, width: 4.5, height: 1),
                xRadius: 0.5, yRadius: 0.5
            )
        }
        head.appendRect(NSRect(x: x + 7.75, y: y + 4.5, width: 2.5, height: 1.5))
        head.windingRule = .evenOdd
        var tilt = AffineTransform(translationByX: x + 9, byY: y + 4.5)
        tilt.rotate(byDegrees: -12)
        tilt.translate(x: -(x + 9), y: -(y + 4.5))
        head.transform(using: tilt)
        head.fill()

        let stand = NSBezierPath()
        stand.lineWidth = 1.5
        stand.lineCapStyle = .round
        stand.move(to: NSPoint(x: x + 9, y: y + 4.5))
        stand.line(to: NSPoint(x: x + 9, y: y + 2))
        stand.move(to: NSPoint(x: x + 6.5, y: y + 1.75))
        stand.line(to: NSPoint(x: x + 11.5, y: y + 1.75))
        stand.stroke()
    }

    /// The icon as a PNG at `scale` times its size, for a look at it:
    /// `VoiceMenuBar --icon out.png`. Twice, side by side: black on
    /// white, as a light menu bar shows it, and white on black, as a
    /// dark one does.
    static func png(scale: CGFloat) -> Data? {
        let width = Int(size.width * 2 * scale)
        let height = Int(size.height * scale)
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
        for (column, (bar, glyph)) in [(NSColor.white, NSColor.black), (.black, .white)].enumerated() {
            let tile = NSRect(origin: NSPoint(x: CGFloat(column) * size.width, y: 0), size: size)
            bar.setFill()
            tile.fill()
            glyph.set()
            draw(in: tile)
        }
        NSGraphicsContext.restoreGraphicsState()
        return rep.representation(using: .png, properties: [:])
    }
}
