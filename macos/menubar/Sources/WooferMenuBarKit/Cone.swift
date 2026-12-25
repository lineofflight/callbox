import Foundation

/// What the menu bar icon, the speaker cone, shows: woofer at rest, a
/// dictation or live mode listening, silent or hearing your voice, an
/// agent's turn before it sounds or as it does, agents muted, or
/// dictation waiting on permissions. A voiced state carries how loud it
/// is, 0 to 1.
public enum WooferIconState: Equatable {
    case atRest
    case dictating(level: Double)
    case agentSpeaking(level: Double)
    case paused
    case muted
    case needsPermissions

    /// As the icon's accessibility value and the demo's menu say it.
    public var label: String {
        switch self {
        case .atRest: "At rest"
        case .dictating: "Dictating"
        case .agentSpeaking: "Agent speaking"
        case .paused: "Paused"
        case .muted: "Muted"
        case .needsPermissions: "Needs permissions"
        }
    }
}

/// Quieter than this, an agent's turn has yet to sound.
let quiet = 0.02

/// The state for what `woofer now` says and how far the cone has moved,
/// `level`; `heard`, the level as it was heard, `level` itself if not
/// given, tells when an agent first sounds, however quiet; `was`, the state last shown, keeps an agent speaking through the gaps
/// between its sentences. A dictation comes first, as what agents say
/// waits for it, then an agent speaking, then `live`, live mode listening
/// between turns as a dictation does, then a mute, then dictation
/// `waiting` on permissions.
public func iconState(dictating: Bool, speaking: Bool, muted: Bool, live: Bool = false, waiting: Bool = false, level: Double, heard: Double? = nil, was: WooferIconState = .atRest) -> WooferIconState {
    if dictating {
        return .dictating(level: level)
    }
    if speaking {
        let held = if case .agentSpeaking = was { true } else { false }
        return (heard ?? level) > quiet || held ? .agentSpeaking(level: level) : .paused
    }
    if live {
        return .dictating(level: level)
    }
    if muted {
        return .muted
    }
    return waiting ? .needsPermissions : .atRest
}

/// `state` under reduced motion: a voiced state at one size whatever the
/// level, so its colour and its
/// flare's gaps say what it is.
public func steady(_ state: WooferIconState) -> WooferIconState {
    switch state {
    case .dictating: .dictating(level: 0.5)
    case .agentSpeaking: .agentSpeaking(level: 0.5)
    default: state
    }
}

/// How far, 0 to 1, a voice heard at `level` moves the cone. Speech an
/// agent says stays within some 12 dB of its peaks, so it travels over
/// -28 to -16 dBFS alone, and every syllable shows; `/level` reads -60 to
/// -15. The window is fixed, so the cone never drifts as a voice goes on.
/// The microphone, which hears any voice at any distance, uses it all.
public func travel(_ level: Double, agent: Bool) -> Double {
    agent ? min(max((45 * level - 32) / 12, 0), 1) : level
}

/// The level in a message of `/level`, `{"level":0.42}`, held to 0 to 1;
/// nil for anything else.
public func level(_ message: String) -> Double? {
    (try? JSONDecoder().decode(LevelMessage.self, from: Data(message.utf8))).map { min(max($0.level, 0), 1) }
}

private struct LevelMessage: Decodable {
    let level: Double
}

/// A meter's needle: up fast as a voice comes and back a little slower as
/// it goes, with no hold, so the cone follows each syllable out and in.
/// Each way is an exponential with its own time constant.
public struct Ballistics: Equatable {
    static let attack: TimeInterval = 0.025
    static let release: TimeInterval = 0.055

    public private(set) var value: Double

    public init(value: Double = 0) {
        self.value = value
    }

    /// Moves `seconds` toward `target`, landing on it once within a
    /// thousandth.
    public mutating func step(toward target: Double, over seconds: TimeInterval) {
        guard seconds > 0 else { return }
        let constant = target > value ? Self.attack : Self.release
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

/// The icon's side, in points: the bezel's outer edge comes within half
/// a point of it.
public let iconSize: Double = 20

/// The colour a shape is drawn in. `template` is the menu bar's own,
/// black or white as macOS draws a template image; the others are the
/// app's, a shade for light menu bars and one for dark.
public enum IconTint: Equatable {
    case template, dictating, agent

    /// The app's colours, as sRGB hex, for a light menu bar and a dark;
    /// none for `template`. Warm orange, your voice; calm blue, an
    /// agent's. Each is dark enough on a light bar, and light enough on a
    /// dark one, to stand out at 0.75, the faintest a part is drawn.
    public var shades: (light: Int, dark: Int)? {
        switch self {
        case .template: nil
        case .dictating: (0xAC4A00, 0xFF9230)
        case .agent: (0x0056BE, 0x33A1FF)
        }
    }
}

/// Where a ring is cut, each cut 36 degrees wide: nowhere, at 12 and 6
/// o'clock, or at 3 and 9.
public enum IconGaps: Equatable {
    case none, topAndBottom, sides

    /// What the cuts leave, in degrees anticlockwise from 3 o'clock; none
    /// for a whole ring.
    public var arcs: [ClosedRange<Double>] {
        switch self {
        case .none: []
        case .topAndBottom: [108...252, 288...432]
        case .sides: [18...162, 198...342]
        }
    }
}

/// A circle stroked about the icon's centre, in points, whole or cut.
public struct IconRing: Equatable {
    public let radius: Double
    public let width: Double
    public let opacity: Double
    public let gaps: IconGaps

    public init(radius: Double, width: Double, opacity: Double, gaps: IconGaps = .none) {
        self.radius = radius
        self.width = width
        self.opacity = opacity
        self.gaps = gaps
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

/// A dot at the bottom right, centred `offset` right of the icon's centre
/// and as far below it, in points, in a colour of its own, `margin` clear
/// around it.
public struct IconBadge: Equatable {
    public let tint: IconTint
    public let radius: Double
    public let offset: Double
    public let margin: Double
}

/// What to draw for a state, in the icon's 20 points about its centre:
/// a woofer. The driver, a disc of radius `driver`, none for 0, at
/// `driverOpacity`, or a pause sign in its place; its rings, the flare and
/// the bezel at the edge; all at `opacity`; a slash from top
/// left to bottom right `slash` wide, none for 0; and `badge`, if any,
/// whole over it all.
public struct IconShape: Equatable {
    public let tint: IconTint
    public let opacity: Double
    public let driver: Double
    public let driverOpacity: Double
    public let pause: IconPause?
    public let rings: [IconRing]
    public let slash: Double
    public let badge: IconBadge?

    init(tint: IconTint, opacity: Double, driver: Double, driverOpacity: Double = 1, pause: IconPause?, rings: [IconRing], slash: Double, badge: IconBadge? = nil) {
        self.tint = tint
        self.opacity = opacity
        self.driver = driver
        self.driverOpacity = driverOpacity
        self.pause = pause
        self.rings = rings
        self.slash = slash
        self.badge = badge
    }
}

/// The woofer at rest, paused and muted: three parts, which read at 20
/// points where many thin rings blur.
private let driver = 2.9
private let flare = IconRing(radius: 5.85, width: 0.65, opacity: 0.85)
private let bezel = IconRing(radius: 9.05, width: 1.1, opacity: 1)
private let pause = IconPause(width: 1.6, height: 5.6, gap: 2)
private let badge = IconBadge(tint: .dictating, radius: 2.8, offset: 6.9, margin: 1.2)

/// The woofer in a voice, silent and at its peak: the driver and the flare
/// pump and brighten between the two, a clear gap between each part even
/// at the peak, inside the bezel, which holds still so the movement shows.
private let silent = (driver: 2.2, driverOpacity: 0.8, flare: IconRing(radius: 5.25, width: 0.9, opacity: 0.75))
private let peak = (driver: 4.45, driverOpacity: 1.0, flare: IconRing(radius: 6.75, width: 1, opacity: 1))

/// The shape for `state`.
public func iconShape(_ state: WooferIconState) -> IconShape {
    let rest = [flare, bezel]
    switch state {
    case .atRest:
        return IconShape(tint: .template, opacity: 0.75, driver: driver, pause: nil, rings: rest, slash: 0)
    case .dictating(let level):
        return woofer(.dictating, gaps: .topAndBottom, level: level)
    case .agentSpeaking(let level):
        return woofer(.agent, gaps: .sides, level: level)
    case .paused:
        return IconShape(tint: .template, opacity: 1, driver: 0, pause: pause, rings: rest, slash: 0)
    case .muted:
        return IconShape(tint: .template, opacity: 0.4, driver: driver, pause: nil, rings: rest, slash: 1.5)
    case .needsPermissions:
        return IconShape(tint: .template, opacity: 0.75, driver: driver, pause: nil, rings: rest, slash: 0, badge: badge)
    }
}

/// The woofer for a voice at `level`, pumping out evenly toward its peak
/// as the level rises, its flare cut at `gaps`: whose voice it is, without
/// the colour.
private func woofer(_ tint: IconTint, gaps: IconGaps, level: Double) -> IconShape {
    let level = min(max(level, 0), 1)
    let flare = IconRing(
        radius: mix(silent.flare.radius, peak.flare.radius, level),
        width: mix(silent.flare.width, peak.flare.width, level),
        opacity: mix(silent.flare.opacity, peak.flare.opacity, level),
        gaps: gaps
    )
    return IconShape(
        tint: tint, opacity: 1,
        driver: mix(silent.driver, peak.driver, level), driverOpacity: mix(silent.driverOpacity, peak.driverOpacity, level),
        pause: nil, rings: [flare, bezel], slash: 0
    )
}

private func mix(_ from: Double, _ to: Double, _ amount: Double) -> Double {
    from + (to - from) * amount
}

/// What `--icon` draws: every state, a voice silent, halfway and at
/// its peak.
public let iconSheet: [(label: String, state: WooferIconState)] = [
    ("At rest", .atRest),
    ("Dictating, silent", .dictating(level: 0)),
    ("Dictating, half", .dictating(level: 0.5)),
    ("Dictating, peak", .dictating(level: 1)),
    ("Agent, silent", .agentSpeaking(level: 0)),
    ("Agent, half", .agentSpeaking(level: 0.5)),
    ("Agent, peak", .agentSpeaking(level: 1)),
    ("Paused", .paused),
    ("Muted", .muted),
    ("Needs permissions", .needsPermissions),
]
