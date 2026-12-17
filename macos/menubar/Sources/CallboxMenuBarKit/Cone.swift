import Foundation

/// What the menu bar icon, the speaker cone, shows: callbox at rest, a
/// dictation or live mode listening, silent or hearing your voice, an
/// agent's turn before it sounds or as it does, or agents muted. A voiced state carries how loud
/// it is, 0 to 1.
public enum CallboxIconState: Equatable {
    case atRest
    case dictating(level: Double)
    case agentSpeaking(level: Double)
    case paused
    case muted

    /// As the icon's accessibility value and the demo's menu say it.
    public var label: String {
        switch self {
        case .atRest: "At rest"
        case .dictating: "Dictating"
        case .agentSpeaking: "Agent speaking"
        case .paused: "Paused"
        case .muted: "Muted"
        }
    }

    /// Whether it changes with time alone: a dictation, or live mode
    /// listening, breathes while it hears nothing. The rest move with the level or not at all, so an
    /// idle icon draws nothing.
    public var breathes: Bool {
        if case .dictating = self { true } else { false }
    }
}

/// Quieter than this, an agent's turn has yet to sound.
let quiet = 0.02

/// The state for what `callbox now` says and the level heard, smoothed;
/// `was`, the state last shown, keeps an agent speaking through the gaps
/// between its sentences. A dictation comes first, as what agents say
/// waits for it, then an agent speaking, then `live`, live mode listening
/// between turns as a dictation does, then a mute.
public func iconState(dictating: Bool, speaking: Bool, muted: Bool, live: Bool = false, level: Double, was: CallboxIconState = .atRest) -> CallboxIconState {
    if dictating {
        return .dictating(level: level)
    }
    if speaking {
        let held = if case .agentSpeaking = was { true } else { false }
        return level > quiet || held ? .agentSpeaking(level: level) : .paused
    }
    if live {
        return .dictating(level: level)
    }
    return muted ? .muted : .atRest
}

/// `state` under reduced motion: a voiced state at one size whatever the
/// level, so only its colour says what it is.
public func steady(_ state: CallboxIconState) -> CallboxIconState {
    switch state {
    case .dictating: .dictating(level: 0.5)
    case .agentSpeaking: .agentSpeaking(level: 0.5)
    default: state
    }
}

/// The level in a message of `/level`, `{"level":0.42}`, held to 0 to 1;
/// nil for anything else.
public func level(_ message: String) -> Double? {
    (try? JSONDecoder().decode(LevelMessage.self, from: Data(message.utf8))).map { min(max($0.level, 0), 1) }
}

private struct LevelMessage: Decodable {
    let level: Double
}

/// A meter's needle: up at once as a voice comes, nearly all the way in
/// a frame, and back fast as it goes, in before the next syllable, so the
/// woofer thumps with each. Each is an exponential with its own time
/// constant.
public struct Ballistics: Equatable {
    static let attack: TimeInterval = 0.015
    static let decay: TimeInterval = 0.08

    public private(set) var value: Double

    public init(value: Double = 0) {
        self.value = value
    }

    /// Moves `seconds` toward `target`, landing on it once within a
    /// thousandth.
    public mutating func step(toward target: Double, over seconds: TimeInterval) {
        guard seconds > 0 else { return }
        let constant = target > value ? Self.attack : Self.decay
        value += (target - value) * (1 - exp(-seconds / constant))
        if abs(target - value) < 0.001 {
            value = target
        }
    }

    /// Whether it has landed on `target`, so frames can stop.
    public func settled(at target: Double) -> Bool {
        value == target
    }
}

/// Whether a voice is loud, from the needle's level: loud once it
/// reaches `on`, and until it falls under `off`, so a level held near
/// the line doesn't flicker.
public struct Loudness: Equatable {
    static let on = 0.35
    static let off = 0.25

    public private(set) var loud = false

    public init() {}

    public mutating func hear(_ level: Double) {
        loud = loud ? level >= Self.off : level >= Self.on
    }

    /// `state` as the menu bar shows it: a voice in one of two poses,
    /// silent or at its peak, nothing between, so each syllable thumps.
    public func pose(_ state: CallboxIconState) -> CallboxIconState {
        let level = loud ? 1.0 : 0
        return switch state {
        case .dictating: .dictating(level: level)
        case .agentSpeaking: .agentSpeaking(level: level)
        default: state
        }
    }
}

/// How long a breath takes while a dictation hears nothing.
public let breathPeriod: TimeInterval = 2.4

/// How far into a breath a dictation is, `seconds` after it began, 0 to
/// 1: halfway at first, as at rest, then out, then in.
public func breath(at seconds: TimeInterval) -> Double {
    0.5 + 0.5 * sin(2 * .pi * seconds / breathPeriod)
}

/// The icon's side, in points: the bezel's outer edge comes within half
/// a point of it.
public let iconSize: Double = 20

/// The colour a shape is drawn in. `template` is the menu bar's own,
/// black or white as macOS draws a template image; the others are the
/// app's, a shade for light menu bars and one for dark.
public enum IconTint: Equatable {
    case template, dictating, agent
}

/// A circle stroked about the icon's centre, in points.
public struct IconRing: Equatable {
    public let radius: Double
    public let width: Double
    public let opacity: Double

    public init(radius: Double, width: Double, opacity: Double) {
        self.radius = radius
        self.width = width
        self.opacity = opacity
    }
}

/// A pause sign: two upright bars, their ends round, `gap` apart, about
/// the icon's centre, in points.
public struct IconPause: Equatable {
    public let width: Double
    public let height: Double
    public let gap: Double

    public init(width: Double, height: Double, gap: Double) {
        self.width = width
        self.height = height
        self.gap = gap
    }
}

/// What to draw for a state, in the icon's 20 points about its centre:
/// a woofer. The driver, a disc of radius `driver`, none for 0, or a pause
/// sign in its place; its rings, the flare and the bezel at the edge; all
/// at `opacity`, `darkOpacity` on a dark menu bar; and a slash from top
/// left to bottom right `slash` wide, none for 0.
public struct IconShape: Equatable {
    public let tint: IconTint
    public let opacity: Double
    public let darkOpacity: Double
    public let driver: Double
    public let pause: IconPause?
    public let rings: [IconRing]
    public let slash: Double

    init(tint: IconTint, opacity: Double, darkOpacity: Double? = nil, driver: Double, pause: IconPause?, rings: [IconRing], slash: Double) {
        self.tint = tint
        self.opacity = opacity
        self.darkOpacity = darkOpacity ?? opacity
        self.driver = driver
        self.pause = pause
        self.rings = rings
        self.slash = slash
    }
}

/// The woofer at rest, paused and muted: three parts, which read at 20
/// points where many thin rings blur.
private let driver = 2.9
private let flare = IconRing(radius: 5.85, width: 0.65, opacity: 0.85)
private let bezel = IconRing(radius: 9.05, width: 1.1, opacity: 1)
private let pause = IconPause(width: 1.6, height: 5.6, gap: 2)

/// The woofer while a voice may be heard: drawn in tight while silent,
/// breathing from `low` to `high` while a dictation is, so it has far to
/// thump out to `peak`, a clear gap between each part even there.
private let silent = (
    driver: (low: 2.05, rest: 2.2, high: 2.35),
    flare: (low: (radius: 5.2, opacity: 0.8), rest: IconRing(radius: 5.35, width: 0.55, opacity: 0.9), high: (radius: 5.5, opacity: 1.0)),
    bezel: IconRing(radius: 8.65, width: 0.85, opacity: 1)
)
private let peak = (
    driver: 4.6,
    flare: IconRing(radius: 6.9, width: 0.9, opacity: 1),
    bezel: IconRing(radius: 9.2, width: 1.3, opacity: 1)
)
/// How lit the woofer is in silence: a voice brings it to full, so each
/// hit flashes as well as thumps. Its rings stay near full in silence, so
/// this alone dims them and they still show on a light menu bar. A dark
/// menu bar dims them less: at 0.5 the colours sink to 2.5:1 against it,
/// at 0.7 they hold 3.6:1 or more, and the peak is 6:1.
private let dim = (light: 0.5, dark: 0.7)

/// The shape for `state`, `breath` into a breath while a dictation hears
/// nothing.
public func iconShape(_ state: CallboxIconState, breath: Double = 0) -> IconShape {
    let rest = [flare, bezel]
    switch state {
    case .atRest:
        return IconShape(tint: .template, opacity: 0.75, driver: driver, pause: nil, rings: rest, slash: 0)
    case .dictating(let level):
        return woofer(.dictating, level: level, breath: breath)
    case .agentSpeaking(let level):
        return woofer(.agent, level: level, breath: 0.5)
    case .paused:
        return IconShape(tint: .template, opacity: 1, driver: 0, pause: pause, rings: rest, slash: 0)
    case .muted:
        return IconShape(tint: .template, opacity: 0.4, driver: driver, pause: nil, rings: rest, slash: 1.5)
    }
}

/// The woofer for a voice at `level`, `breath` into a breath, as silent
/// halfway, thumping out toward its peak and lighting up as the level
/// rises, whatever the breath.
private func woofer(_ tint: IconTint, level: Double, breath: Double) -> IconShape {
    let level = min(max(level, 0), 1)
    let core = swing(breath, silent.driver.low, silent.driver.rest, silent.driver.high)
    let quiet = IconRing(
        radius: swing(breath, silent.flare.low.radius, silent.flare.rest.radius, silent.flare.high.radius),
        width: silent.flare.rest.width,
        opacity: swing(breath, silent.flare.low.opacity, silent.flare.rest.opacity, silent.flare.high.opacity)
    )
    let rings = [mix(quiet, peak.flare, level), mix(silent.bezel, peak.bezel, level)]
    return IconShape(tint: tint, opacity: mix(dim.light, 1, level), darkOpacity: mix(dim.dark, 1, level), driver: mix(core, peak.driver, level), pause: nil, rings: rings, slash: 0)
}

/// `rest` halfway into a breath, `low` at its bottom, `high` at its top.
private func swing(_ breath: Double, _ low: Double, _ rest: Double, _ high: Double) -> Double {
    breath < 0.5 ? mix(low, rest, breath * 2) : mix(rest, high, (breath - 0.5) * 2)
}

private func mix(_ from: Double, _ to: Double, _ amount: Double) -> Double {
    from + (to - from) * amount
}

private func mix(_ from: IconRing, _ to: IconRing, _ amount: Double) -> IconRing {
    IconRing(radius: mix(from.radius, to.radius, amount), width: mix(from.width, to.width, amount), opacity: mix(from.opacity, to.opacity, amount))
}

/// What `--icon` draws: every state, a voice in both its poses, silent
/// and at its peak, as the menu bar shows it.
public let iconSheet: [(label: String, state: CallboxIconState)] = [
    ("At rest", .atRest),
    ("Dictating, silent", .dictating(level: 0)),
    ("Dictating, peak", .dictating(level: 1)),
    ("Agent, silent", .agentSpeaking(level: 0)),
    ("Agent, peak", .agentSpeaking(level: 1)),
    ("Paused", .paused),
    ("Muted", .muted),
]
