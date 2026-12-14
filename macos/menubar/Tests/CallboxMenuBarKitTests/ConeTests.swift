import Foundation
import Testing
@testable import CallboxMenuBarKit

/// The menu bar icon, the speaker cone: which state callbox is in, how
/// loud, and the rings drawn for it.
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
        let was = CallboxIconState.dictating(level: 0.3)
        #expect(iconState(dictating: true, speaking: false, muted: false, level: 0, was: was) == .dictating(level: 0))
    }

    /// An agent's turn before anything sounds is the hand-off, paused;
    /// once it sounds it speaks, and stays speaking through the gaps
    /// between its sentences.
    @Test func anAgentPausesThenSpeaks() {
        #expect(iconState(dictating: false, speaking: true, muted: false, level: 0) == .paused)
        #expect(iconState(dictating: false, speaking: true, muted: false, level: 0.4) == .agentSpeaking(level: 0.4))
        let was = CallboxIconState.agentSpeaking(level: 0.4)
        #expect(iconState(dictating: false, speaking: true, muted: false, level: 0, was: was) == .agentSpeaking(level: 0))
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
        let was = CallboxIconState.agentSpeaking(level: 0.4)
        #expect(iconState(dictating: false, speaking: true, muted: false, live: true, level: 0, was: was) == .agentSpeaking(level: 0))
        #expect(iconState(dictating: true, speaking: true, muted: false, live: true, level: 0.4, was: was) == .dictating(level: 0.4))
    }

    /// Only a dictation changes with time alone; the rest move with the
    /// level or not at all, so an idle icon needs no frames.
    @Test func onlyADictationBreathes() {
        #expect(CallboxIconState.dictating(level: 0).breathes)
        #expect(CallboxIconState.dictating(level: 0.5).breathes)
        for state: CallboxIconState in [.atRest, .paused, .muted, .agentSpeaking(level: 0), .agentSpeaking(level: 0.5)] {
            #expect(!state.breathes, "\(state)")
        }
    }

    /// Under reduced motion a voiced state holds one size whatever the
    /// level; the others are as they are.
    @Test func aSteadyIconHoldsOneLevel() {
        #expect(steady(.dictating(level: 0)) == steady(.dictating(level: 0.9)))
        #expect(steady(.agentSpeaking(level: 0)) == steady(.agentSpeaking(level: 1)))
        #expect(steady(.paused) == .paused)
        #expect(steady(.muted) == .muted)
    }

    // MARK: The ballistics

    /// A 60th of a second takes the level about a third of the way up.
    @Test func theAttackIsQuick() {
        var ballistics = Ballistics()
        ballistics.step(toward: 1, over: 1.0 / 60)
        #expect((0.25...0.35).contains(ballistics.value))
    }

    /// It falls back over 0.15 s, a time constant: a third of the way
    /// left after that long.
    @Test func theDecayIsSmooth() {
        var ballistics = Ballistics(value: 1)
        ballistics.step(toward: 0, over: 0.15)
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

    // MARK: Breathing

    /// From the rest's own ring, out first, then in, every 2.4 s.
    @Test func breathingStartsHalfwayAndSwings() {
        #expect(breath(at: 0) == 0.5)
        #expect(abs(breath(at: breathPeriod / 4) - 1) < 1e-9)
        #expect(abs(breath(at: breathPeriod * 3 / 4)) < 1e-9)
        for step in 0...48 {
            #expect((0...1).contains(breath(at: Double(step) * 0.05)))
        }
    }

    // MARK: The shape

    /// A driver, its flare ring and a bold outer ring, heavier than the
    /// flare so it reads in a real menu bar, in the menu bar's own colour,
    /// eased back so it doesn't blaze on a dark one.
    @Test func atRestIsTheCalmCone() {
        let shape = iconShape(.atRest)
        #expect(shape.tint == .template)
        #expect(shape.opacity == 0.75)
        #expect(shape.driver == 2.5)
        #expect(shape.pause == nil)
        #expect(shape.slash == 0)
        #expect(shape.rings == [
            IconRing(radius: 5, width: 0.9, opacity: 0.8),
            IconRing(radius: 7.55, width: 1.25, opacity: 1),
        ])
        #expect(shape.waves == [])
    }

    /// A silent dictation is the cone in orange, its outer ring
    /// breathing.
    @Test func aSilentDictationIsTheConeBreathing() {
        let held = iconShape(.dictating(level: 0), breath: 0.5)
        #expect(held.tint == .dictating)
        #expect(held.rings == iconShape(.atRest).rings)
        #expect(held.waves == [])
        let out = iconShape(.dictating(level: 0), breath: 1)
        let back = iconShape(.dictating(level: 0), breath: 0)
        #expect(out.rings[1].radius > back.rings[1].radius)
        #expect(out.rings[1].opacity == 1)
        #expect(abs(back.rings[1].opacity - 0.7) < 1e-9)
        #expect(out.rings[0] == back.rings[0])
    }

    /// The outer ring fades as the first wave comes out, gone once it is.
    @Test func theOuterRingGivesWayToTheWaves() {
        let rising = iconShape(.dictating(level: 0.15), breath: 0.5)
        #expect(rising.rings.count == 2)
        #expect(rising.rings[1].opacity < iconShape(.atRest).rings[1].opacity)
        #expect(rising.waves.count == 1)
        #expect(iconShape(.dictating(level: 0.5), breath: 0.5).rings == [iconShape(.atRest).rings[0]])
    }

    /// Louder, more rings: 1 for a soft voice, 2 for a normal one, 3 at
    /// the peak.
    @Test(arguments: [(0.2, 1), (0.5, 2), (0.95, 3)])
    func aLouderVoiceShowsMoreRings(level: Double, rings: Int) {
        for state in [CallboxIconState.dictating(level: level), .agentSpeaking(level: level)] {
            #expect(iconShape(state).waves.filter { $0.opacity >= 0.25 }.count == rings, "\(state)")
        }
    }

    /// Each ring grows outward with the voice, never back in as it rises.
    @Test func theRingsExpandWithTheVoice() {
        var last: [Double] = []
        for step in 0...100 {
            let radii = iconShape(.dictating(level: Double(step) / 100)).waves.map(\.radius)
            for (ring, radius) in radii.enumerated() where ring < last.count {
                #expect(radius >= last[ring])
            }
            last = radii
        }
    }

    @Test func dictatingIsOrangeAndWhole() {
        let shape = iconShape(.dictating(level: 0.5))
        #expect(shape.tint == .dictating)
        #expect(shape.driver == 2.5)
        #expect(shape.pause == nil)
    }

    /// An agent's driver stays whole: the pause is for paused alone.
    @Test func anAgentSpeakingIsWhole() {
        let shape = iconShape(.agentSpeaking(level: 0.5))
        #expect(shape.tint == .agent)
        #expect(shape.driver == 2.5)
        #expect(shape.pause == nil)
        #expect(iconShape(.agentSpeaking(level: 0)).pause == nil)
    }

    /// An agent's silences hold still: only a dictation breathes.
    @Test func aSilentAgentHoldsStill() {
        #expect(iconShape(.agentSpeaking(level: 0), breath: 0) == iconShape(.agentSpeaking(level: 0), breath: 1))
        #expect(iconShape(.agentSpeaking(level: 0)).rings == iconShape(.atRest).rings)
    }

    /// Paused swaps the driver for a pause sign, two rounded bars.
    @Test func pausedIsAPauseSignInTheCone() {
        let shape = iconShape(.paused)
        #expect(shape.tint == .template)
        #expect(shape.driver == 0)
        #expect(shape.pause == IconPause(width: 1.5, height: 5.25, gap: 1.5))
        #expect(shape.rings == iconShape(.atRest).rings)
        #expect(shape.waves == [])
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

    @Test func mutedIsTheConeFadedAndSlashed() {
        let shape = iconShape(.muted)
        #expect(shape.tint == .template)
        #expect(shape.opacity == 0.4)
        #expect(shape.slash == 1.2)
        #expect(shape.pause == nil)
        #expect(shape.rings == iconShape(.atRest).rings)
    }

    /// Whatever the state, level or breath, it all fits in 18 points, the
    /// flare clear of the driver.
    @Test func everyShapeFits() {
        var states: [CallboxIconState] = [.atRest, .paused, .muted]
        for step in 0...20 {
            let level = Double(step) / 20
            states += [.dictating(level: level), .agentSpeaking(level: level)]
        }
        for state in states {
            for breath in [0, 0.5, 1] {
                let shape = iconShape(state, breath: breath)
                for ring in shape.rings + shape.waves {
                    #expect(ring.radius + ring.width / 2 <= iconSize / 2, "\(state)")
                    #expect((0...1).contains(ring.opacity), "\(state)")
                }
                let flare = shape.rings[0]
                #expect(flare.radius - flare.width / 2 >= shape.driver + 1.5, "\(state)")
            }
        }
    }

    /// At the peak the rings stand apart, a clear gap between each.
    @Test func theRingsStandApartAtThePeak() {
        let shape = iconShape(.dictating(level: 1))
        let rings = shape.rings + shape.waves
        #expect(rings.count == 4)
        for (inner, outer) in zip(rings, rings.dropFirst()) {
            #expect((outer.radius - outer.width / 2) - (inner.radius + inner.width / 2) >= 0.4)
        }
    }

    // MARK: The sheet

    /// `--icon` draws every state: a dictation silent, then a voice low,
    /// mid and at its peak, and an agent's.
    @Test func theSheetShowsEveryState() {
        let states = iconSheet.map(\.state)
        #expect(states.contains(.atRest))
        #expect(states.contains(.dictating(level: 0)))
        #expect(states.contains(.paused))
        #expect(states.contains(.muted))
        #expect(states.filter { if case .dictating = $0 { true } else { false } }.count == 4)
        #expect(states.filter { if case .agentSpeaking = $0 { true } else { false } }.count == 3)
        #expect(Set(iconSheet.map(\.label)).count == iconSheet.count)
    }
}
