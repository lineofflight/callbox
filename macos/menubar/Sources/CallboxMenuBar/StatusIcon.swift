import AppKit
import CallboxMenuBarKit

/// The status item's icon as callbox is: told what `callbox now` says and
/// each level `/level` sends, it eases the level as a meter's needle
/// would and draws the cone for it. Frames run, 30 a second, only while
/// something moves: listening's breath, or the needle on its way to the
/// last level. At rest, paused, muted, or a voice gone quiet, no timer
/// runs. Under reduced motion it neither breathes nor swells.
final class StatusIcon {
    private static let frame: TimeInterval = 1.0 / 30

    private weak var button: NSStatusBarButton?
    private var dictating = false
    private var speaking = false
    private var muted = false
    /// The last level heard, which the needle eases toward.
    private var target = 0.0
    private var needle = Ballistics()
    private var state = CallboxIconState.atRest
    private var drawn: IconShape?
    /// When listening began, for where its breath is.
    private var listening: TimeInterval = 0
    private var timer: Timer?
    private var last: TimeInterval = 0

    init(button: NSStatusBarButton) {
        self.button = button
        advance(by: 0)
    }

    deinit {
        timer?.invalidate()
    }

    /// What `callbox now` said, nil when callbox does not answer.
    func show(_ now: Now?) {
        show(dictating: now?.dictating ?? false, speaking: now?.speaking ?? false, muted: now?.muted ?? false)
    }

    func show(dictating: Bool, speaking: Bool, muted: Bool) {
        self.dictating = dictating
        self.speaking = speaking
        self.muted = muted
        // Nothing is heard between turns, whatever came last.
        if !dictating && !speaking { target = 0 }
        update()
    }

    /// A level from `/level`, 0 to 1; 0 as the feed goes.
    func heard(_ level: Double) {
        target = level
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

    private var moving: Bool {
        (state.breathes && !still) || !needle.settled(at: target)
    }

    /// Moves the needle `seconds` on, and draws the state it comes to if
    /// it looks any different.
    private func advance(by seconds: TimeInterval) {
        needle.step(toward: target, over: seconds)
        let was = state
        state = iconState(dictating: dictating, speaking: speaking, muted: muted, level: needle.value, was: was)
        let now = CACurrentMediaTime()
        if state == .listening && was != .listening { listening = now }
        let shape = still
            ? iconShape(steady(state), breath: 1)
            : iconShape(state, breath: breath(at: now - listening))
        guard shape != drawn, let button else { return }
        drawn = shape
        button.image = Icon.image(shape)
        if state.label != was.label || button.accessibilityValue() == nil {
            button.setAccessibilityValue(state.label)
        }
    }
}
