import AppKit

/// The menu bar icon: the app icon's callbox, a pill with its round
/// speaker above and its button below. A ring is cut round the speaker,
/// its cloth is a grid of small square holes, and the button is a ring.
/// Drawn as a template image so macOS colours it for the menu bar, light
/// or dark, in an 18 by 18 point image.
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

    /// The glyph, in the current colour, in `rect`'s 18 point space: one
    /// path filled even-odd, so each shape cuts out of the one it sits in
    /// and the next one in fills again.
    static func draw(in rect: NSRect) {
        let x = rect.midX
        let speaker = rect.minY + 12.75
        let button = rect.minY + 5.25
        let path = NSBezierPath(
            roundedRect: NSRect(x: x - 4.75, y: rect.minY + 0.5, width: 9.5, height: 17),
            xRadius: 4.75, yRadius: 4.75
        )
        path.appendOval(in: circle(x, speaker, 3.5))
        path.appendOval(in: circle(x, speaker, 2.75))
        let hole: CGFloat = 0.65
        for dx in [-1.3, 0, 1.3] as [CGFloat] {
            for dy in [-1.3, 0, 1.3] as [CGFloat] {
                path.appendRect(NSRect(x: x + dx - hole / 2, y: speaker + dy - hole / 2, width: hole, height: hole))
            }
        }
        path.appendOval(in: circle(x, button, 1.75))
        path.appendOval(in: circle(x, button, 1))
        path.windingRule = .evenOdd
        path.fill()
    }

    private static func circle(_ x: CGFloat, _ y: CGFloat, _ radius: CGFloat) -> NSRect {
        NSRect(x: x - radius, y: y - radius, width: radius * 2, height: radius * 2)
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
