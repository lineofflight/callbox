import Testing
@testable import WooferMenuBarKit

/// The volume slides freely, with no tick marks, and is saved to its
/// nearest step.
@Suite struct SnapTests {
    @Test func aValueIsSavedAtItsNearestStep() {
        #expect(snapped(0.8123, step: 0.05, in: 0.1...1.0) == 0.8)
        #expect(snapped(0.826, step: 0.05, in: 0.1...1.0) == 0.85)
    }

    @Test func itStaysInItsRange() {
        #expect(snapped(0.09, step: 0.05, in: 0.1...1.0) == 0.1)
        #expect(snapped(1.2, step: 0.05, in: 0.1...1.0) == 1.0)
    }

    @Test func noStepLeavesItAlone() {
        #expect(snapped(0.8123, step: 0, in: 0.1...1.0) == 0.8123)
    }
}

/// Help reads as a sentence under its setting, as Tailscale's does,
/// however `woofer config` words it.
@Suite struct SentenceTests {
    @Test func helpStartsWithACapitalAndEndsWithAFullStop() {
        #expect(sentence("tap or hold to dictate") == "Tap or hold to dictate.")
        #expect(sentence("The voice that speaks agents' replies, in every language.") == "The voice that speaks agents' replies, in every language.")
        #expect(sentence("macOS 26 or higher") == "macOS 26 or higher.")
        #expect(sentence("Starting…") == "Starting…")
        #expect(sentence("") == "")
    }
}
