import AppKit
import WooferMenuBarKit

/// The status item's icon as woofer is: told what `woofer now` says and
/// each level `/level` sends, it eases the cone's travel as a meter's
/// needle would and draws the woofer for it. Frames run, 30 a second, only
/// while the needle is on its way to where the last level puts it: at
/// rest, paused, muted, or a voice gone quiet, no timer runs. Under
/// reduced motion it holds one size.
final class StatusIcon {
    private static let frame: TimeInterval = 1.0 / 30

    private weak var button: NSStatusBarButton?
    private var dictating = false
    private var speaking = false
    private var muted = false
    private var live = false
    private var waiting = false
    /// The last level heard.
    private var level = 0.0
    private var needle = Ballistics()
    private var state = WooferIconState.atRest
    private var drawn: IconShape?
    private var timer: Timer?
    private var last: TimeInterval = 0

    init(button: NSStatusBarButton) {
        self.button = button
        advance(by: 0)
    }

    deinit {
        timer?.invalidate()
    }

    /// What `woofer now` said, nil when woofer does not answer.
    func show(_ now: Now?) {
        show(dictating: now?.dictating ?? false, speaking: now?.speaking ?? false, muted: now?.muted ?? false, live: now?.live ?? false)
    }

    func show(dictating: Bool, speaking: Bool, muted: Bool, live: Bool = false) {
        // An agent's turn starts from nothing: what the microphone heard
        // until then, as live mode does between turns, is not its voice.
        if speaking && !dictating && !agent {
            needle = Ballistics()
            level = 0
        }
        self.dictating = dictating
        self.speaking = speaking
        self.muted = muted
        self.live = live
        // Nothing is heard between turns, whatever came last, unless live
        // mode listens.
        if !dictating && !speaking && !live { level = 0 }
        update()
    }

    /// Whether dictation waits on permissions, which `woofer now` does not
    /// say.
    func show(waiting: Bool) {
        self.waiting = waiting
        update()
    }

    /// A level from `/level`, 0 to 1; 0 as the feed goes.
    func heard(_ level: Double) {
        self.level = level
        update()
    }

    /// Draws what changed at once, then runs frames while it moves.
    private func update() {
        advance(by: 0)
        guard moving, timer == nil else { return }
        last = CACurrentMediaTime()
        let timer = Timer(timeInterval: Self.frame, repeats: true) { [weak self] _ in self?.tick() }
        // In the common modes, so it moves while the dropdown is open too.
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    private func tick() {
        let now = CACurrentMediaTime()
        advance(by: now - last)
        last = now
        if !moving {
            timer?.invalidate()
            timer = nil
        }
    }

    private var still: Bool {
        NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    }

    /// Whether an agent's voice is the one heard, not the microphone's.
    private var agent: Bool {
        speaking && !dictating
    }

    /// How far the last level moves the cone, which the needle eases
    /// toward.
    private var target: Double {
        travel(level, agent: agent)
    }

    private var moving: Bool {
        !needle.settled(at: target)
    }

    /// Moves the needle `seconds` on, and draws the state it comes to if
    /// it looks any different.
    private func advance(by seconds: TimeInterval) {
        needle.step(toward: target, over: seconds)
        let was = state
        state = iconState(dictating: dictating, speaking: speaking, muted: muted, live: live, waiting: waiting, level: needle.value, heard: level, was: was)
        let shape = iconShape(still ? steady(state) : state)
        guard shape != drawn, let button else { return }
        drawn = shape
        button.image = Icon.image(shape)
        if state.label != was.label || button.accessibilityValue() == nil {
            button.setAccessibilityValue(state.label)
        }
    }
}
