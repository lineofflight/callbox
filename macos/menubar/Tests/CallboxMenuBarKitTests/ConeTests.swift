import Foundation
import Testing
@testable import CallboxMenuBarKit

/// The menu bar icon, the speaker cone: which state callbox is in, how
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

    /// The icon is 20 points, the bezel near its edge.
    @Test func theIconIsTwentyPoints() {
        #expect(iconSize == 20)
    }

    /// A bold woofer: a driver, its flare and a heavy bezel at the edge,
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
            IconRing(radius: 5.6, width: 1.15, opacity: 0.85),
            IconRing(radius: 8.8, width: 1.6, opacity: 1),
        ])
    }

    /// A silent voice, a dictation listening or an agent between
    /// sentences, draws the woofer in tight and calm, so it has far to
    /// thump; halfway into a breath, as an agent always is.
    @Test func aSilentVoiceIsATightCone() {
        for state in [CallboxIconState.dictating(level: 0), .agentSpeaking(level: 0)] {
            let shape = iconShape(state, breath: 0.5)
            #expect(shape.driver == 2.2, "\(state)")
            #expect(shape.rings == [
                IconRing(radius: 5.1, width: 1.05, opacity: 0.65),
                IconRing(radius: 8.4, width: 1.35, opacity: 0.75),
            ], "\(state)")
        }
    }

    /// A silent dictation breathes its driver and flare softly, the
    /// bezel still.
    @Test func aSilentDictationBreathes() {
        let held = iconShape(.dictating(level: 0), breath: 0.5)
        let out = iconShape(.dictating(level: 0), breath: 1)
        let back = iconShape(.dictating(level: 0), breath: 0)
        #expect(abs(out.rings[0].radius - 5.25) < 1e-9)
        #expect(abs(out.rings[0].opacity - 0.75) < 1e-9)
        #expect(abs(out.driver - 2.35) < 1e-9)
        #expect(abs(back.rings[0].radius - 4.95) < 1e-9)
        #expect(abs(back.rings[0].opacity - 0.55) < 1e-9)
        #expect(abs(back.driver - 2.05) < 1e-9)
        #expect(out.rings[1] == held.rings[1])
        #expect(back.rings[1] == held.rings[1])
    }

    /// At full voice the driver pumps out to twice its size, the flare
    /// surges toward the bezel and the bezel kicks out, whoever speaks
    /// and wherever the breath is.
    @Test func aFullVoiceThumps() {
        for breath in [0, 0.5, 1.0] {
            for state in [CallboxIconState.dictating(level: 1), .agentSpeaking(level: 1)] {
                let shape = iconShape(state, breath: breath)
                #expect(abs(shape.driver - 4.6) < 1e-9, "\(state)")
                #expect(abs(shape.rings[0].radius - 6.65) < 1e-9, "\(state)")
                #expect(abs(shape.rings[0].width - 1.4) < 1e-9, "\(state)")
                #expect(abs(shape.rings[0].opacity - 1) < 1e-9, "\(state)")
                #expect(abs(shape.rings[1].radius - 8.95) < 1e-9, "\(state)")
                #expect(abs(shape.rings[1].width - 1.8) < 1e-9, "\(state)")
                #expect(abs(shape.rings[1].opacity - 1) < 1e-9, "\(state)")
            }
        }
    }

    /// Ordinary talk, not only the peaks, moves it a long way: at 0.3
    /// the driver is well past a third of the way out.
    @Test func ordinaryTalkMovesItFar() {
        let silent = iconShape(.agentSpeaking(level: 0)).driver
        let full = iconShape(.agentSpeaking(level: 1)).driver
        let talk = iconShape(.agentSpeaking(level: 0.3)).driver
        #expect((talk - silent) / (full - silent) > 0.45)
    }

    /// Louder, everything moves outward and thickens, never back in.
    @Test func theWooferGrowsWithTheVoice() {
        for state in [{ CallboxIconState.dictating(level: $0) }, { .agentSpeaking(level: $0) }] {
            var last = iconShape(state(0), breath: 0.5)
            for step in 1...100 {
                let shape = iconShape(state(Double(step) / 100), breath: 0.5)
                #expect(shape.driver >= last.driver)
                for (ring, was) in zip(shape.rings, last.rings) {
                    #expect(ring.radius >= was.radius)
                    #expect(ring.width >= was.width)
                    #expect(ring.opacity >= was.opacity)
                }
                last = shape
            }
        }
    }

    /// Without a voice the bezel holds the bold resting edge.
    @Test func theBezelRestsAtTheEdge() {
        for state: CallboxIconState in [.atRest, .paused, .muted] {
            #expect(iconShape(state).rings[1] == IconRing(radius: 8.8, width: 1.6, opacity: 1), "\(state)")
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

    /// An agent's silences hold still: only a dictation breathes.
    @Test func aSilentAgentHoldsStill() {
        #expect(iconShape(.agentSpeaking(level: 0), breath: 0) == iconShape(.agentSpeaking(level: 0), breath: 1))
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

    /// Whatever the state, level or breath: it fits within 9.85 points of
    /// the centre, no stroke is thinner than a point, and a clear gap
    /// stands between the driver, the flare and the bezel.
    @Test func everyShapeFitsAndStandsApart() {
        var states: [CallboxIconState] = [.atRest, .paused, .muted]
        for step in 0...20 {
            let level = Double(step) / 20
            states += [.dictating(level: level), .agentSpeaking(level: level)]
        }
        for state in states {
            for breath in [0, 0.5, 1] {
                let shape = iconShape(state, breath: breath)
                #expect(shape.rings.count == 2, "\(state)")
                for ring in shape.rings {
                    #expect(ring.radius + ring.width / 2 <= 9.85 + 1e-9, "\(state)")
                    #expect(ring.width >= 1, "\(state)")
                    #expect((0...1).contains(ring.opacity), "\(state)")
                }
                let (flare, bezel) = (shape.rings[0], shape.rings[1])
                #expect(flare.radius - flare.width / 2 >= shape.driver + 1.3, "\(state)")
                #expect((bezel.radius - bezel.width / 2) - (flare.radius + flare.width / 2) >= 0.7 - 1e-9, "\(state)")
            }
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
