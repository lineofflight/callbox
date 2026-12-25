import Foundation
import Testing
@testable import WooferMenuBarKit

/// The menu bar icon, the speaker cone: which state woofer is in, how
/// loud, and the woofer drawn for it.
@Suite struct ConeTests {
    // MARK: The level

    @Test func theLevelIsReadFromItsMessages() {
        #expect(level(#"{"level":0.42}"#) == 0.42)
        #expect(level(#"{"level":0}"#) == 0)
        #expect(level(#"{"words":"We split"}"#) == nil)
        #expect(level("not json") == nil)
    }

    @Test func theLevelIsHeldBetweenZeroAndOne() {
        #expect(level(#"{"level":1.5}"#) == 1)
        #expect(level(#"{"level":-0.2}"#) == 0)
    }

    // MARK: The state

    @Test func nothingGoingOnIsAtRest() {
        #expect(iconState(dictating: false, speaking: false, muted: false, level: 0) == .atRest)
    }

    @Test func mutedAgentsAreMuted() {
        #expect(iconState(dictating: false, speaking: false, muted: true, level: 0) == .muted)
    }

    /// A dictation is one state, silent or loud: as loud as it is.
    @Test func aDictationIsDictatingAtAnyLevel() {
        #expect(iconState(dictating: true, speaking: false, muted: false, level: 0) == .dictating(level: 0))
        #expect(iconState(dictating: true, speaking: false, muted: false, level: 0.05) == .dictating(level: 0.05))
        #expect(iconState(dictating: true, speaking: false, muted: false, level: 0.3) == .dictating(level: 0.3))
        let was = WooferIconState.dictating(level: 0.3)
        #expect(iconState(dictating: true, speaking: false, muted: false, level: 0, was: was) == .dictating(level: 0))
    }

    /// An agent's turn before anything sounds is the hand-off, paused;
    /// once it sounds it speaks, and stays speaking through the gaps
    /// between its sentences.
    @Test func anAgentPausesThenSpeaks() {
        #expect(iconState(dictating: false, speaking: true, muted: false, level: 0) == .paused)
        #expect(iconState(dictating: false, speaking: true, muted: false, level: 0.4) == .agentSpeaking(level: 0.4))
        let was = WooferIconState.agentSpeaking(level: 0.4)
        #expect(iconState(dictating: false, speaking: true, muted: false, level: 0, was: was) == .agentSpeaking(level: 0))
    }

    /// What was heard, not how far the cone has moved, says an agent
    /// sounds: a voice too quiet to move it still leaves the pause.
    @Test func aQuietAgentStillLeavesThePause() {
        let whisper = 0.3
        #expect(travel(whisper, agent: true) == 0)
        #expect(iconState(dictating: false, speaking: true, muted: false, level: 0, heard: whisper) == .agentSpeaking(level: 0))
        #expect(iconState(dictating: false, speaking: true, muted: false, level: 0, heard: 0.02) == .paused)
    }

    /// A dictation comes first, as what agents say waits for it; an
    /// agent speaking, before a mute.
    @Test func dictationThenSpeechThenMute() {
        #expect(iconState(dictating: true, speaking: true, muted: true, level: 0.5) == .dictating(level: 0.5))
        #expect(iconState(dictating: true, speaking: false, muted: true, level: 0) == .dictating(level: 0))
        #expect(iconState(dictating: false, speaking: true, muted: true, level: 0.5) == .agentSpeaking(level: 0.5))
    }

    /// Live mode listening between turns is a dictation's cone, silent
    /// or loud, over a mute too: the microphone is open.
    @Test func liveModeListeningIsDictating() {
        #expect(iconState(dictating: false, speaking: false, muted: false, live: true, level: 0) == .dictating(level: 0))
        #expect(iconState(dictating: false, speaking: false, muted: true, live: true, level: 0.3) == .dictating(level: 0.3))
        #expect(iconState(dictating: true, speaking: false, muted: false, live: true, level: 0.3) == .dictating(level: 0.3))
    }

    /// An agent speaking over live mode is the agent's cone, paused
    /// before it sounds as ever, until a turn is said over it.
    @Test func anAgentSpeaksOverLiveModeUntilATurnIsSaid() {
        #expect(iconState(dictating: false, speaking: true, muted: false, live: true, level: 0) == .paused)
        #expect(iconState(dictating: false, speaking: true, muted: false, live: true, level: 0.4) == .agentSpeaking(level: 0.4))
        let was = WooferIconState.agentSpeaking(level: 0.4)
        #expect(iconState(dictating: false, speaking: true, muted: false, live: true, level: 0, was: was) == .agentSpeaking(level: 0))
        #expect(iconState(dictating: true, speaking: true, muted: false, live: true, level: 0.4, was: was) == .dictating(level: 0.4))
    }

    /// Dictation waiting on permissions shows only over the icon at rest:
    /// whatever woofer is doing, and a mute, come first.
    @Test func waitingOnPermissionsShowsAtRestAlone() {
        #expect(iconState(dictating: false, speaking: false, muted: false, waiting: true, level: 0) == .needsPermissions)
        #expect(iconState(dictating: true, speaking: false, muted: false, waiting: true, level: 0) == .dictating(level: 0))
        #expect(iconState(dictating: false, speaking: true, muted: false, waiting: true, level: 0) == .paused)
        #expect(iconState(dictating: false, speaking: true, muted: false, waiting: true, level: 0.4) == .agentSpeaking(level: 0.4))
        #expect(iconState(dictating: false, speaking: false, muted: false, live: true, waiting: true, level: 0) == .dictating(level: 0))
        #expect(iconState(dictating: false, speaking: false, muted: true, waiting: true, level: 0) == .muted)
        #expect(steady(.needsPermissions) == .needsPermissions)
        #expect(WooferIconState.needsPermissions.label == "Needs permissions")
    }

    /// Under reduced motion a voiced state holds one size whatever the
    /// level; the others are as they are.
    @Test func aSteadyIconHoldsOneLevel() {
        #expect(steady(.dictating(level: 0)) == steady(.dictating(level: 0.9)))
        #expect(steady(.agentSpeaking(level: 0)) == steady(.agentSpeaking(level: 1)))
        #expect(steady(.paused) == .paused)
        #expect(steady(.muted) == .muted)
    }

    /// Reduced motion holds the middle of the travel.
    @Test func aSteadyIconIsHalfway() {
        #expect(steady(.dictating(level: 1)) == .dictating(level: 0.5))
        #expect(steady(.agentSpeaking(level: 0)) == .agentSpeaking(level: 0.5))
    }

    // MARK: The travel

    /// The level `/level` sends for `db` decibels.
    private func raw(_ db: Double) -> Double {
        (db + 60) / 45
    }

    /// An agent's voice moves the cone over the 12 dB its syllables
    /// cover, -28 to -16, always the same ones.
    @Test func anAgentsVoiceTravelsOverItsOwnDecibels() {
        for (db, want) in [(-60.0, 0.0), (-32, 0), (-28, 0), (-25, 0.25), (-22, 0.5), (-18, 5.0 / 6), (-16, 1), (-15, 1)] {
            #expect(abs(travel(raw(db), agent: true) - want) < 1e-9, "\(db)")
        }
    }

    /// The microphone's level moves it as it is.
    @Test func aDictationTravelsAsItIsHeard() {
        for level in [0, 0.3, 0.8, 1] {
            #expect(travel(level, agent: false) == level)
        }
    }

    // MARK: The ballistics

    /// It rises over 25 ms, a time constant, most of the way in a frame.
    @Test func theAttackIsQuick() {
        var ballistics = Ballistics()
        ballistics.step(toward: 1, over: 0.025)
        #expect(abs(ballistics.value - (1 - exp(-1))) < 1e-9)
    }

    /// It falls back over 55 ms, at once, with no hold.
    @Test func theReleaseIsQuick() {
        var ballistics = Ballistics(value: 1)
        ballistics.step(toward: 0, over: 0.055)
        #expect(abs(ballistics.value - exp(-1)) < 1e-9)
    }

    /// It lands on the level, so frames can stop.
    @Test func itSettles() {
        var ballistics = Ballistics(value: 1)
        #expect(!ballistics.settled(at: 0))
        ballistics.step(toward: 0, over: 2)
        #expect(ballistics.value == 0)
        #expect(ballistics.settled(at: 0))
        ballistics.step(toward: 0.4, over: 0)
        #expect(ballistics.value == 0)
    }

    // MARK: The shape

    /// The icon is 20 points, the bezel near its edge.
    @Test func theIconIsTwentyPoints() {
        #expect(iconSize == 20)
    }

    /// A bold woofer: a driver, its flare and a bezel at the edge,
    /// in the menu bar's own colour, eased back so it doesn't blaze on a
    /// dark one.
    @Test func atRestIsTheBoldWoofer() {
        let shape = iconShape(.atRest)
        #expect(shape.tint == .template)
        #expect(shape.opacity == 0.75)
        #expect(shape.driver == 2.9)
        #expect(shape.pause == nil)
        #expect(shape.slash == 0)
        #expect(shape.rings == [
            IconRing(radius: 5.85, width: 0.65, opacity: 0.85),
            IconRing(radius: 9.05, width: 1.1, opacity: 1),
        ])
    }

    private static let voices: [(Double) -> WooferIconState] = [{ .dictating(level: $0) }, { .agentSpeaking(level: $0) }]

    private func near(_ a: Double, _ b: Double) -> Bool { abs(a - b) < 1e-9 }

    /// The driver and flare pump from well in to well out, brightening as
    /// they go, whoever speaks.
    @Test func aVoicePumpsTheDriverAndFlare() {
        for voice in Self.voices {
            let (silent, half, full) = (iconShape(voice(0)), iconShape(voice(0.5)), iconShape(voice(1)))
            #expect(near(silent.driver, 2.2) && near(silent.driverOpacity, 0.8))
            #expect(near(full.driver, 4.45) && near(full.driverOpacity, 1))
            #expect(near(silent.rings[0].radius, 5.25) && near(silent.rings[0].width, 0.9) && near(silent.rings[0].opacity, 0.75))
            #expect(near(full.rings[0].radius, 6.75) && near(full.rings[0].width, 1) && near(full.rings[0].opacity, 1))
            // The travel is even: halfway is halfway.
            #expect(near(half.driver, (2.2 + 4.45) / 2))
            #expect(near(half.rings[0].radius, 6))
        }
    }

    /// Louder, the driver and flare move outward and brighten, never back.
    @Test func theWooferGrowsWithTheVoice() {
        for voice in Self.voices {
            var last = iconShape(voice(0))
            for step in 1...100 {
                let shape = iconShape(voice(Double(step) / 100))
                #expect(shape.driver > last.driver)
                #expect(shape.driverOpacity > last.driverOpacity)
                #expect(shape.rings[0].radius > last.rings[0].radius)
                #expect(shape.rings[0].width > last.rings[0].width)
                #expect(shape.rings[0].opacity > last.rings[0].opacity)
                last = shape
            }
        }
    }

    /// The bezel is the frame the rest moves in: one size, fully lit, at
    /// any level, and the whole never dims.
    @Test func theBezelHoldsStillAsAVoicePumps() {
        for voice in Self.voices {
            for step in 0...20 {
                let shape = iconShape(voice(Double(step) / 20))
                #expect(shape.rings[1] == IconRing(radius: 9.05, width: 1.1, opacity: 1))
                #expect(shape.opacity == 1)
            }
        }
    }

    /// The flare is cut by whoever speaks, so orange and blue need not be
    /// told apart: at top and bottom for your voice, at the sides for an
    /// agent's.
    @Test func theFlareIsCutByWhoSpeaks() {
        for level in [0, 0.5, 1] {
            #expect(iconShape(.dictating(level: level)).rings[0].gaps == .topAndBottom)
            #expect(iconShape(.agentSpeaking(level: level)).rings[0].gaps == .sides)
        }
        for state: WooferIconState in [.atRest, .paused, .muted] {
            #expect(iconShape(state).rings[0].gaps == .none, "\(state)")
        }
    }

    /// Each cut leaves two arcs of 144 degrees, the 36 between them
    /// centered on 12 and 6 o'clock, or 3 and 9.
    @Test func theCutsAre36Degrees() {
        #expect(IconGaps.none.arcs == [])
        #expect(IconGaps.topAndBottom.arcs == [108...252, 288...432])
        #expect(IconGaps.sides.arcs == [18...162, 198...342])
    }

    /// Without a voice the bezel holds the bold resting edge, and the
    /// driver is lit as the rest.
    @Test func theBezelRestsAtTheEdge() {
        for state: WooferIconState in [.atRest, .paused, .muted] {
            #expect(iconShape(state).rings[1] == IconRing(radius: 9.05, width: 1.1, opacity: 1), "\(state)")
            #expect(iconShape(state).driverOpacity == 1, "\(state)")
        }
    }

    @Test func dictatingIsOrangeAndWhole() {
        let shape = iconShape(.dictating(level: 0.5))
        #expect(shape.tint == .dictating)
        #expect(shape.driver > 0)
        #expect(shape.pause == nil)
    }

    /// An agent's driver stays whole: the pause is for paused alone.
    @Test func anAgentSpeakingIsWhole() {
        let shape = iconShape(.agentSpeaking(level: 0.5))
        #expect(shape.tint == .agent)
        #expect(shape.driver > 0)
        #expect(shape.pause == nil)
        #expect(iconShape(.agentSpeaking(level: 0)).pause == nil)
    }

    /// Paused swaps the driver for a pause sign, two rounded bars whose
    /// inner edges land on whole points.
    @Test func pausedIsAPauseSignInTheWoofer() {
        let shape = iconShape(.paused)
        #expect(shape.tint == .template)
        #expect(shape.opacity == 1)
        #expect(shape.driver == 0)
        #expect(shape.pause == IconPause(width: 1.6, height: 5.6, gap: 2))
        #expect(shape.rings == iconShape(.atRest).rings)
    }

    /// The bars sit well inside the flare, never touching it.
    @Test func thePauseFitsInsideTheFlare() throws {
        let shape = iconShape(.paused)
        let pause = try #require(shape.pause)
        let corner = (x: pause.gap / 2 + pause.width, y: pause.height / 2)
        let reach = (corner.x * corner.x + corner.y * corner.y).squareRoot()
        let flare = shape.rings[0]
        #expect(reach + 0.5 <= flare.radius - flare.width / 2)
    }

    @Test func mutedIsTheWooferFadedAndSlashed() {
        let shape = iconShape(.muted)
        #expect(shape.tint == .template)
        #expect(shape.opacity == 0.4)
        #expect(shape.slash == 1.5)
        #expect(shape.pause == nil)
        #expect(shape.rings == iconShape(.atRest).rings)
    }

    /// The woofer at rest with an orange dot on its bezel, inside the
    /// icon, big enough to see at 1x.
    @Test func needingPermissionsIsTheWooferAtRestWithADot() throws {
        let (shape, rest) = (iconShape(.needsPermissions), iconShape(.atRest))
        #expect(shape.tint == rest.tint && shape.opacity == rest.opacity)
        #expect(shape.driver == rest.driver && shape.rings == rest.rings)
        #expect(shape.pause == nil && shape.slash == 0)
        let badge = try #require(shape.badge)
        #expect(badge.tint == .dictating)
        #expect(badge.radius >= 2.5 && badge.margin >= 1)
        #expect(badge.offset + badge.radius <= iconSize / 2)
        // Clear of the flare, its margin too.
        let reach = badge.offset * 2.0.squareRoot() - badge.radius - badge.margin
        #expect(reach >= rest.rings[0].radius - rest.rings[0].width / 2)
        for state: WooferIconState in [.atRest, .paused, .muted, .dictating(level: 1), .agentSpeaking(level: 1)] {
            #expect(iconShape(state).badge == nil, "\(state)")
        }
    }

    /// Whatever the state or level: it fits within 9.85 points of
    /// the centre, no stroke is thinner than a pixel at 1x, and a clear
    /// gap stands between the driver, the flare and the bezel.
    @Test func everyShapeFitsAndStandsApart() {
        var states: [WooferIconState] = [.atRest, .paused, .muted, .needsPermissions]
        for step in 0...20 {
            let level = Double(step) / 20
            states += [.dictating(level: level), .agentSpeaking(level: level)]
        }
        for state in states {
            let shape = iconShape(state)
            #expect(shape.rings.count == 2, "\(state)")
            for ring in shape.rings {
                #expect(ring.radius + ring.width / 2 <= 9.85 + 1e-9, "\(state)")
                #expect(ring.width >= 0.55 - 1e-9, "\(state)")
                #expect((0...1).contains(ring.opacity), "\(state)")
            }
            let (flare, bezel) = (shape.rings[0], shape.rings[1])
            #expect(flare.radius - flare.width / 2 >= shape.driver + 1.8 - 1e-9, "\(state)")
            #expect((bezel.radius - bezel.width / 2) - (flare.radius + flare.width / 2) >= 1.2 - 1e-9, "\(state)")
        }
    }

    // MARK: The demo's voice

    /// The decibels made up `seconds` in.
    private func decibels(_ seconds: Double) -> Double {
        MadeUpVoice.level(at: seconds) * 45 - 60
    }

    /// Each syllable with when it starts.
    private var syllables: [(start: Double, syllable: MadeUpVoice.Syllable)] {
        var start = 0.0
        return MadeUpVoice.syllables.map { syllable in
            defer { start += syllable.length }
            return (start, syllable)
        }
    }

    /// Each syllable rises over 50 ms, holds its crest for 50, then
    /// glides to where the next one starts, as Pocket's speech does.
    @Test func madeUpSyllablesAreConnected() {
        for (start, syllable) in syllables {
            #expect((0.15...0.3).contains(syllable.length))
            #expect((-21 ... -18).contains(syllable.crest))
            #expect((-25 ... -23).contains(syllable.trough))
            #expect(abs(decibels(start + 0.05) - syllable.crest) < 1e-6)
            #expect(abs(decibels(start + 0.0999) - syllable.crest) < 0.1)
            let glided = start + syllable.length - (syllable.dips ? 0.05 : 0)
            #expect(abs(decibels(glided - 1e-6) - syllable.trough) < 0.01)
            if syllable.dips {
                #expect(abs(decibels(glided + 0.025) + 32) < 1e-6)
            }
        }
        let dips = MadeUpVoice.syllables.filter(\.dips).count
        #expect(dips > 0 && dips <= MadeUpVoice.syllables.count / 4, "now and then")
    }

    /// About 3 s of speech, then 400 ms of quiet, and again.
    @Test func theMadeUpVoicePausesAndRepeats() {
        let spoken = MadeUpVoice.syllables.map(\.length).reduce(0, +)
        #expect(abs(spoken - 3) < 0.2)
        #expect(abs(MadeUpVoice.period - spoken - 0.4) < 1e-9)
        #expect(MadeUpVoice.level(at: MadeUpVoice.period - 0.1) == 0)
        #expect(abs(MadeUpVoice.level(at: MadeUpVoice.period + 0.12) - MadeUpVoice.level(at: 0.12)) < 1e-9)
    }

    /// The cone moves with every syllable of connected speech, out and
    /// back between its ends, waiting for no pause: the made up voice
    /// heard 20 times a second and drawn 30, as the menu bar does,
    /// whichever comes first.
    @Test(arguments: [0, 1]) func connectedSpeechKeepsTheConeMoving(phase: Int) {
        var needle = Ballistics()
        var target = 0.0
        // The needle each 60th of a second: a level comes every 3, a frame
        // every 2.
        let travelled = (0..<Int(MadeUpVoice.period * 60)).map { step in
            if step % 3 == 0 {
                target = travel(MadeUpVoice.level(at: Double(step) / 60 + 1e-6), agent: true)
            }
            if step % 2 == phase {
                needle.step(toward: target, over: 1.0 / 30)
            }
            return needle.value
        }
        func needles(_ from: Double, _ to: Double) -> ArraySlice<Double> {
            travelled[Int((from * 60).rounded())..<Int((to * 60).rounded())]
        }
        for (now, next) in zip(syllables, syllables.dropFirst()) {
            let crest = needles(now.start, next.start).max()!
            // Its trough, until the next one's rise is heard.
            let trough = needles(now.start + 0.1, next.start + 0.05).min()!
            let after = needles(next.start, next.start + next.syllable.length).max()!
            // 0.15 is a third of a point of the driver's radius.
            #expect(crest - trough > 0.15, "falls: \(now)")
            #expect(after - trough > 0.15, "rises: \(next)")
            #expect(crest < 0.95, "never pinned: \(now)")
            #expect(trough > 0.1, "never at rest: \(now)")
        }
    }

    // MARK: The colours

    /// WCAG's contrast between two sRGB colours, by their lightness.
    private func contrast(_ a: (Double, Double, Double), _ b: (Double, Double, Double)) -> Double {
        func luminance(_ c: (Double, Double, Double)) -> Double {
            func linear(_ v: Double) -> Double { v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4) }
            return 0.2126 * linear(c.0) + 0.7152 * linear(c.1) + 0.0722 * linear(c.2)
        }
        let (l, d) = (max(luminance(a), luminance(b)), min(luminance(a), luminance(b)))
        return (l + 0.05) / (d + 0.05)
    }

    private func rgb(_ hex: Int) -> (Double, Double, Double) {
        (Double(hex >> 16 & 0xFF) / 255, Double(hex >> 8 & 0xFF) / 255, Double(hex & 0xFF) / 255)
    }

    /// `hex` laid over `bar` at `opacity`.
    private func over(_ hex: Int, _ bar: Int, _ opacity: Double) -> (Double, Double, Double) {
        let (c, b) = (rgb(hex), rgb(bar))
        return (c.0 * opacity + b.0 * (1 - opacity), c.1 * opacity + b.1 * (1 - opacity), c.2 * opacity + b.2 * (1 - opacity))
    }

    /// Your voice is a warm orange, an agent's a calm blue, each with a
    /// shade to stand out on a light menu bar and one on a dark: 3.26:1 or
    /// more at 0.75, the faintest any part is drawn, over the 3:1 a
    /// graphic needs.
    @Test func theColoursStandOutOnEitherMenuBar() throws {
        let orange = try #require(IconTint.dictating.shades)
        let blue = try #require(IconTint.agent.shades)
        #expect(orange == (0xAC4A00, 0xFF9230))
        #expect(blue == (0x0056BE, 0x33A1FF))
        #expect(IconTint.template.shades == nil)
        for voice in Self.voices {
            let silent = iconShape(voice(0))
            #expect(min(silent.driverOpacity, silent.rings[0].opacity) >= 0.75)
        }
        for shades in [orange, blue] {
            for (shade, bar) in [(shades.light, 0xF2F2F2), (shades.dark, 0x1F1F1F)] {
                #expect(contrast(over(shade, bar, 0.75), rgb(bar)) >= 3.26)
            }
        }
        // And from each other by lightness, for eyes that miss the hue.
        #expect(contrast(rgb(orange.light), rgb(blue.light)) >= 1.2)
        #expect(contrast(rgb(orange.dark), rgb(blue.dark)) >= 1.2)
    }

    // MARK: The sheet

    /// `--icon` draws every state, a voice silent, halfway and at its
    /// peak.
    @Test func theSheetShowsEveryState() {
        let states = iconSheet.map(\.state)
        #expect(states == [
            .atRest,
            .dictating(level: 0), .dictating(level: 0.5), .dictating(level: 1),
            .agentSpeaking(level: 0), .agentSpeaking(level: 0.5), .agentSpeaking(level: 1),
            .paused, .muted, .needsPermissions,
        ])
        #expect(Set(iconSheet.map(\.label)).count == iconSheet.count)
    }
}
