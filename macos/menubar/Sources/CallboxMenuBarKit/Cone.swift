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

/// A meter's needle: up quickly as a voice comes, about a third of the
/// way in a 60th of a second, and back slowly as it goes, so the woofer
/// pumps with each word and ease off in the pauses. Each is an
/// exponential with its own time constant.
public struct Ballistics: Equatable {
    static let attack: TimeInterval = 0.05
    static let decay: TimeInterval = 0.15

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
/// at `opacity`; and a slash from top left to bottom right `slash` wide,
/// none for 0.
public struct IconShape: Equatable {
    public let tint: IconTint
    public let opacity: Double
    public let driver: Double
    public let pause: IconPause?
    public let rings: [IconRing]
    public let slash: Double
}

/// The woofer's parts at rest, breathed in and out, and at full voice.
/// Three bold parts read at 20 points where thin rings blur.
private let driver = (rest: 2.9, low: 2.75, high: 3.05, peak: 4.05)
private let flare = (
    rest: IconRing(radius: 5.6, width: 1.15, opacity: 0.85),
    low: (radius: 5.45, opacity: 0.72),
    high: (radius: 5.8, opacity: 0.92),
    peak: IconRing(radius: 6.65, width: 1.45, opacity: 1)
)
private let bezel = IconRing(radius: 8.8, width: 1.6, opacity: 1)
/// The bezel's width at full voice: it swells in place.
private let bezelPeak = 1.9
private let pause = IconPause(width: 1.6, height: 5.6, gap: 2)

/// The shape for `state`, `breath` into a breath while a dictation hears
/// nothing.
public func iconShape(_ state: CallboxIconState, breath: Double = 0) -> IconShape {
    let rest = [flare.rest, bezel]
    switch state {
    case .atRest:
        return IconShape(tint: .template, opacity: 0.75, driver: driver.rest, pause: nil, rings: rest, slash: 0)
    case .dictating(let level):
        return woofer(.dictating, level: level, breath: breath)
    case .agentSpeaking(let level):
        return woofer(.agent, level: level, breath: 0.5)
    case .paused:
        return IconShape(tint: .template, opacity: 1, driver: 0, pause: pause, rings: rest, slash: 0)
    case .muted:
        return IconShape(tint: .template, opacity: 0.4, driver: driver.rest, pause: nil, rings: rest, slash: 1.5)
    }
}

/// The woofer while a voice may be heard: `breath` into a breath when
/// silent, as at rest halfway, pumping out toward its peak as `level`
/// rises, whatever the breath.
private func woofer(_ tint: IconTint, level: Double, breath: Double) -> IconShape {
    let level = min(max(level, 0), 1)
    let core = swing(breath, driver.low, driver.rest, driver.high)
    let radius = swing(breath, flare.low.radius, flare.rest.radius, flare.high.radius)
    let opacity = swing(breath, flare.low.opacity, flare.rest.opacity, flare.high.opacity)
    let ring = IconRing(
        radius: mix(radius, flare.peak.radius, level),
        width: mix(flare.rest.width, flare.peak.width, level),
        opacity: mix(opacity, flare.peak.opacity, level)
    )
    let edge = IconRing(radius: bezel.radius, width: mix(bezel.width, bezelPeak, level), opacity: bezel.opacity)
    return IconShape(tint: tint, opacity: 1, driver: mix(core, driver.peak, level), pause: nil, rings: [ring, edge], slash: 0)
}

/// `rest` halfway into a breath, `low` at its bottom, `high` at its top.
private func swing(_ breath: Double, _ low: Double, _ rest: Double, _ high: Double) -> Double {
    breath < 0.5 ? mix(low, rest, breath * 2) : mix(rest, high, (breath - 0.5) * 2)
}

private func mix(_ from: Double, _ to: Double, _ amount: Double) -> Double {
    from + (to - from) * amount
}

/// What `--icon` draws: every state, a dictation silent, then a voice
/// low, mid and at its peak.
public let iconSheet: [(label: String, state: CallboxIconState)] = [
    ("At rest", .atRest),
    ("Dictating, silent", .dictating(level: 0)),
    ("Dictating, low", .dictating(level: 0.25)),
    ("Dictating, mid", .dictating(level: 0.55)),
    ("Dictating, peak", .dictating(level: 0.95)),
    ("Agent, low", .agentSpeaking(level: 0.25)),
    ("Agent, mid", .agentSpeaking(level: 0.55)),
    ("Agent, peak", .agentSpeaking(level: 0.95)),
    ("Paused", .paused),
    ("Muted", .muted),
]
