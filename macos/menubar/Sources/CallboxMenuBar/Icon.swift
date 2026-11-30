import AppKit

/// The menu bar icon: the app icon's vintage microphone, its slatted
/// head on a short neck, leaning left as the app icon's does, with no
/// stand, so the head fills the height and its slats read. Drawn as a
/// template image so macOS colours it for the menu bar, light or dark,
/// in an 18 by 18 point image.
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
    /// head, with 4 slots cut across it, on its neck, tilted 12 degrees
    /// to the left about the neck's foot. Set a point right: the head
    /// leans left, so centred by geometry the glyph would sit left.
    static func draw(in rect: NSRect) {
        let x = rect.minX + 10
        let y = rect.minY + 1
        let head = NSBezierPath(
            roundedRect: NSRect(x: x - 4.25, y: y + 2.25, width: 8.5, height: 13),
            xRadius: 4, yRadius: 4
        )
        for slot in [5.5, 7.75, 10, 12.25] {
            head.appendRoundedRect(
                NSRect(x: x - 2.75, y: y + slot, width: 5.5, height: 1.25),
                xRadius: 0.625, yRadius: 0.625
            )
        }
        head.appendRoundedRect(NSRect(x: x - 1.25, y: y, width: 2.5, height: 2.75), xRadius: 0.5, yRadius: 0.5)
        head.windingRule = .evenOdd
        var tilt = AffineTransform(translationByX: x, byY: y)
        tilt.rotate(byDegrees: 12)
        tilt.translate(x: -x, y: -y)
        head.transform(using: tilt)
        head.fill()
    }

    /// The icon as a PNG at `scale` times its size, for a look at it:
    /// `CallboxMenuBar --icon out.png`. Twice, side by side: black on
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
