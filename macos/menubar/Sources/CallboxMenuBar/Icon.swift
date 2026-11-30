import AppKit

/// The menu bar icon: the app icon's callbox, a pill with its round
/// speaker cut out above and, below, its button, a disc in a ring cut
/// round it. Drawn as a template image so macOS colours it for the menu
/// bar, light or dark, in an 18 by 18 point image.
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
    /// path filled even-odd, so the speaker and the button's ring cut out
    /// of the pill and the button inside the ring stays. The pill is 10
    /// wide, so its sides land on whole points, and the speaker sits
    /// centred in its rounded top.
    static func draw(in rect: NSRect) {
        let x = rect.midX
        let speaker = rect.minY + 12.5
        let button = rect.minY + 5
        let path = NSBezierPath(
            roundedRect: NSRect(x: x - 5, y: rect.minY + 0.5, width: 10, height: 17),
            xRadius: 5, yRadius: 5
        )
        path.appendOval(in: circle(x, speaker, 3.5))
        path.appendOval(in: circle(x, button, 2.5))
        path.appendOval(in: circle(x, button, 1.5))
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
