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

/// The woofer at a voice's peak: silent, it is the woofer at rest, so it
/// thumps out from there, a clear gap between each part even at the peak.
private let peak = (
    driver: 4.6,
    flare: IconRing(radius: 6.9, width: 0.9, opacity: 1),
    bezel: IconRing(radius: 9.2, width: 1.3, opacity: 1)
)
/// How lit the woofer is in silence: a voice brings it to full, so each
/// hit flashes as well as thumps. A dark menu bar dims it less, so the
/// colours hold 4.3:1 against it; on either the peak is about 1.4 times
/// the contrast of silence.
private let dim = (light: 0.7, dark: 0.8)

/// How far a peak goes from rest toward the full one, each way weighed,
/// and the one drawn.
public let peakStrengths = [1.0 / 3, 0.5, 2.0 / 3]
public let peakStrength = 0.5

/// The shape for `state`, its peak `strength` of the way from rest to the
/// full one.
public func iconShape(_ state: CallboxIconState, strength: Double = peakStrength) -> IconShape {
    let rest = [flare, bezel]
    switch state {
    case .atRest:
        return IconShape(tint: .template, opacity: 0.75, driver: driver, pause: nil, rings: rest, slash: 0)
    case .dictating(let level):
        return woofer(.dictating, level: level, strength: strength)
    case .agentSpeaking(let level):
        return woofer(.agent, level: level, strength: strength)
    case .paused:
        return IconShape(tint: .template, opacity: 1, driver: 0, pause: pause, rings: rest, slash: 0)
    case .muted:
        return IconShape(tint: .template, opacity: 0.4, driver: driver, pause: nil, rings: rest, slash: 1.5)
    }
}

/// The woofer for a voice at `level`: at rest, dimmed, while silent,
/// thumping out toward a peak `strength` of the way to the full one and
/// lighting up as the level rises.
private func woofer(_ tint: IconTint, level: Double, strength: Double) -> IconShape {
    let level = min(max(level, 0), 1)
    let top = (
        driver: mix(driver, peak.driver, strength),
        flare: mix(flare, peak.flare, strength),
        bezel: mix(bezel, peak.bezel, strength)
    )
    let rings = [mix(flare, top.flare, level), mix(bezel, top.bezel, level)]
    return IconShape(tint: tint, opacity: mix(dim.light, 1, level), darkOpacity: mix(dim.dark, 1, level), driver: mix(driver, top.driver, level), pause: nil, rings: rings, slash: 0)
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

/// What `--icon` draws below that: a voice silent and at its peak at
/// each strength weighed.
public let peakSheet: [(label: String, state: CallboxIconState, strength: Double)] = peakStrengths.flatMap { strength in
    let percent = "\(Int((strength * 100).rounded()))%"
    return [
        ("Dict \(percent) silent", CallboxIconState.dictating(level: 0), strength),
        ("Dict \(percent) peak", .dictating(level: 1), strength),
        ("Agent \(percent) silent", .agentSpeaking(level: 0), strength),
        ("Agent \(percent) peak", .agentSpeaking(level: 1), strength),
    ]
}
