import Foundation

/// The settings as `voice config get --json` prints them: say's two and
/// listen's six, each with its value, its help line and its choices or
/// range, so the Settings window offers what `voice config` does. The
/// character agents speak in, which only `voice config set` changes, is
/// left out.
public struct Config: Decodable, Equatable {
    public let file: String
    public let say: Say
    public let listen: Listen

    public struct Say: Decodable, Equatable {
        public let voice: VoiceSetting
        public let volume: VolumeSetting
    }

    public struct Listen: Decodable, Equatable {
        public let key: ChoiceSetting
        public let language: ChoiceSetting
        public let sounds: BoolSetting
        public let volume: LevelSetting
        /// Whether a dictation is heard again as it ends and fixed.
        public let fix: BoolSetting
        public let history: BoolSetting
    }

    /// `{"daemon": ..., "say": ...}` as the command prints it.
    public static func decode(_ json: String) throws -> Config {
        try JSONDecoder().decode(Config.self, from: Data(json.utf8))
    }
}

/// One of say's voices, under the language its source gives it; the
/// user's own have none.
public struct VoiceChoice: Decodable, Equatable, Identifiable {
    public let id: String
    public let name: String
    public let language: String?
    public let gender: String?

    public init(id: String, name: String, language: String?, gender: String?) {
        self.id = id
        self.name = name
        self.language = language
        self.gender = gender
    }
}

public struct VoiceSetting: Decodable, Equatable {
    public let value: String
    public let help: String
    public let choices: [VoiceChoice]
}

public struct VolumeSetting: Decodable, Equatable {
    public let value: Double
    public let help: String
    public let min: Double
    public let max: Double
    public let step: Double
}

/// A setting chosen from a list, each choice by its id and its label.
public struct ChoiceSetting: Decodable, Equatable {
    public let value: String
    public let help: String
    public let choices: [Choice]

    public struct Choice: Decodable, Equatable, Identifiable {
        public let id: String
        public let label: String
    }
}

public struct BoolSetting: Decodable, Equatable {
    public let value: Bool
    public let help: String
}

/// listen's volume: a whole percentage from `min` to `max`, which the
/// slider moves by `step`.
public struct LevelSetting: Decodable, Equatable {
    public let value: Int
    public let help: String
    public let min: Int
    public let max: Int
    public let step: Int

    /// What the slider spans.
    public var range: ClosedRange<Double> {
        Double(min)...Double(max)
    }

    /// The percentage the slider at `slid` stands for, at its nearest
    /// step, as it is saved and shown.
    public func stepped(_ slid: Double) -> Int {
        Int(snapped(slid, step: Double(step), in: range).rounded())
    }
}

/// The voice picker's sections: each language's voices in the order
/// given, then the user's own under "Your voices".
public struct VoiceSection: Equatable {
    public let title: String
    public let voices: [VoiceChoice]
}

public func voiceSections(_ voices: [VoiceChoice]) -> [VoiceSection] {
    var sections: [VoiceSection] = []
    for voice in voices {
        let title = voice.language ?? "Your voices"
        if let last = sections.indices.last, sections[last].title == title {
            sections[last] = VoiceSection(title: title, voices: sections[last].voices + [voice])
        } else {
            sections.append(VoiceSection(title: title, voices: [voice]))
        }
    }
    return sections
}

/// A change to one setting, as `voice config set` takes it.
public enum Change: Equatable {
    case voice(String)
    case volume(Double)
    case listenKey(String)
    case listenLanguage(String)
    case listenSounds(Bool)
    case listenVolume(Int)
    case listenFix(Bool)
    case listenHistory(Bool)

    /// The arguments to `voice`.
    public var arguments: [String] {
        let (key, value): (String, String) = switch self {
        case .voice(let id): ("voice", id)
        case .volume(let level): ("volume", Change.number(level))
        case .listenKey(let key): ("listen.key", key)
        case .listenLanguage(let language): ("listen.language", language)
        case .listenSounds(let on): ("listen.sounds", String(on))
        case .listenVolume(let percent): ("listen.volume", String(percent))
        case .listenFix(let on): ("listen.fix", String(on))
        case .listenHistory(let on): ("listen.history", String(on))
        }
        return ["config", "set", key, value]
    }

    /// A volume to 2 places, as the file writes it, with one trailing
    /// zero dropped: `0.75`, `0.8`, `1.0`.
    static func number(_ level: Double) -> String {
        var text = String(format: "%.2f", level)
        if text.hasSuffix("0") {
            text.removeLast()
        }
        return text
    }
}
