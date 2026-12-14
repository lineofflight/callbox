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
/// way in a 60th of a second, and back slowly as it goes, so the rings
/// swell with each word and ease off in the pauses. Each is an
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

/// The icon's side, in points.
public let iconSize: Double = 18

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

/// What to draw for a state, in the icon's 18 points about its centre:
/// the driver, a disc of radius `driver`, none for 0, or a pause sign in
/// its place; the cone's rings, the flare and, while no voice is out, a
/// bold outer ring past it; a voice's waves, inner first; all at `opacity`;
/// and a slash from top left to bottom right `slash` wide, none for 0.
public struct IconShape: Equatable {
    public let tint: IconTint
    public let opacity: Double
    public let driver: Double
    public let pause: IconPause?
    public let rings: [IconRing]
    public let waves: [IconRing]
    public let slash: Double
}

private let driver = 2.5
private let pause = IconPause(width: 1.5, height: 5.25, gap: 1.5)
private let flare = IconRing(radius: 5, width: 0.9, opacity: 0.8)
private let outer = IconRing(radius: 7.55, width: 1.25, opacity: 1)

/// The waves a voice sends out: where each ends up, how strong it is
/// there, and how loud it takes to start it. Each comes out from behind
/// the one inside it as the voice rises, the first from the flare.
private let waves: [(radius: Double, opacity: Double, from: Double)] = [
    (6.45, 0.9, 0.08),
    (7.55, 0.65, 0.35),
    (8.6, 0.4, 0.62),
]
private let waveWidth = 0.6
/// How much louder it takes to bring a wave all the way out.
private let waveSpan = 0.18

/// The shape for `state`, `breath` into a breath while a dictation hears
/// nothing.
public func iconShape(_ state: CallboxIconState, breath: Double = 0) -> IconShape {
    let rest = [flare, outer]
    switch state {
    case .atRest:
        return IconShape(tint: .template, opacity: 0.75, driver: driver, pause: nil, rings: rest, waves: [], slash: 0)
    case .dictating(let level):
        return IconShape(tint: .dictating, opacity: 1, driver: driver, pause: nil, rings: cone(level, breath: breath), waves: voice(level), slash: 0)
    case .agentSpeaking(let level):
        return IconShape(tint: .agent, opacity: 1, driver: driver, pause: nil, rings: cone(level, breath: 0.5), waves: voice(level), slash: 0)
    case .paused:
        return IconShape(tint: .template, opacity: 1, driver: 0, pause: pause, rings: rest, waves: [], slash: 0)
    case .muted:
        return IconShape(tint: .template, opacity: 0.4, driver: driver, pause: nil, rings: rest, waves: [], slash: 1.2)
    }
}

/// The cone's rings while a voice may be heard: the flare, and the outer
/// ring, `breath` into a breath, dimming as it draws in, fading as the
/// first wave comes out and gone once it is.
private func cone(_ level: Double, breath: Double) -> [IconRing] {
    let fade = 1 - out(waves[0].from, level)
    guard fade > 0 else { return [flare] }
    let swing = breath - 0.5
    let ring = IconRing(radius: outer.radius + 0.5 * swing, width: outer.width, opacity: (outer.opacity + 0.6 * min(swing, 0)) * fade)
    return [flare, ring]
}

/// The waves out for `level`: one for a soft voice, two for a normal
/// one, three at the peak.
private func voice(_ level: Double) -> [IconRing] {
    var inner = flare.radius + flare.width / 2
    var rings: [IconRing] = []
    for wave in waves {
        let out = out(wave.from, level)
        if out > 0 {
            rings.append(IconRing(radius: inner + (wave.radius - inner) * out, width: waveWidth, opacity: wave.opacity * out))
        }
        inner = wave.radius
    }
    return rings
}

/// How far out a wave that starts at `from` is at `level`, 0 to 1.
private func out(_ from: Double, _ level: Double) -> Double {
    smoothstep((level - from) / waveSpan)
}

/// 0 to 1 as `x` goes 0 to 1, easing in and out.
private func smoothstep(_ x: Double) -> Double {
    let x = min(max(x, 0), 1)
    return x * x * (3 - 2 * x)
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
