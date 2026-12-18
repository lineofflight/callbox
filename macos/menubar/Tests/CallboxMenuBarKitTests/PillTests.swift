import CoreGraphics
import Testing
@testable import CallboxMenuBarKit

/// Live Mode's switch in the menu: its track and where its knob sits.
@Suite struct PillTests {
    /// About a fifth bigger than macOS's own 36 by 20, its inset scaled
    /// with it.
    @Test func theSwitchIsAFifthBigger() {
        #expect(Pill.size == CGSize(width: 43, height: 24))
        #expect(abs(Pill.inset - 2.4) < 1e-9)
    }

    /// The knob fills the track's height, less the inset either side,
    /// off at the left, on at the right, centred from top to bottom.
    @Test func theKnobSitsInTheTrack() {
        let track = CGRect(x: 10, y: 5, width: 43, height: 24)
        let off = Pill.knob(in: track, at: 0)
        let on = Pill.knob(in: track, at: 1)
        #expect(abs(off.width - 19.2) < 1e-9)
        #expect(off.height == off.width)
        #expect(abs(off.minX - (track.minX + 2.4)) < 1e-9)
        #expect(abs(on.maxX - (track.maxX - 2.4)) < 1e-9)
        #expect(abs(off.midY - track.midY) < 1e-9)
        #expect(on.midY == off.midY)
        let half = Pill.knob(in: track, at: 0.5)
        #expect(abs(half.midX - track.midX) < 1e-9)
    }

    /// Redrawn in an open menu, as its words change, the line keeps the
    /// width the menu stretched it to, so the switch stays put at the
    /// right; it only grows, should the words need more, and takes the
    /// height its words do.
    @Test func theLineKeepsTheMenusWidth() {
        let stretched = CGSize(width: 300, height: 36)
        #expect(liveLineSize(now: stretched, fitting: CGSize(width: 180, height: 36)) == CGSize(width: 300, height: 36))
        #expect(liveLineSize(now: stretched, fitting: CGSize(width: 320, height: 38)) == CGSize(width: 320, height: 38))
        #expect(liveLineSize(now: .zero, fitting: CGSize(width: 180, height: 36)) == CGSize(width: 180, height: 36))
    }
}
