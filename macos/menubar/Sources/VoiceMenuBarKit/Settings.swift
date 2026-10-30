import Foundation

/// The settings as `voice config get --json` prints them: say's three and
/// listen's six, each with its value, its help line and its choices,
/// so the Settings window offers what `voice config` does.
public struct Config: Decodable, Equatable {
    public let file: String
    public let say: Say
    public let listen: Listen

    public struct Say: Decodable, Equatable {
        public let voice: VoiceSetting
        public let volume: VolumeSetting
        public let character: CharacterSetting
    }

    public struct Listen: Decodable, Equatable {
        public let key: ChoiceSetting
        public let language: ChoiceSetting
        public let sounds: BoolSetting
        public let volume: LevelSetting
        public let onStart: TextSetting
        public let history: BoolSetting

        enum CodingKeys: String, CodingKey {
            case key, language, sounds, volume, history
            case onStart = "on_start"
        }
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

/// listen's volume: a percentage, from the levels offered.
public struct LevelSetting: Decodable, Equatable {
    public let value: Int
    public let help: String
    public let choices: [Int]
}

/// The character agents speak in: the user's, else the default, and the
/// most characters it may have.
public struct CharacterSetting: Decodable, Equatable {
    public let value: String
    public let help: String
    public let `default`: String
    public let max: Int

    /// Whether it is the default, so there is nothing to reset.
    public var isDefault: Bool { value == self.default }
}

/// A line of text, or none.
public struct TextSetting: Decodable, Equatable {
    public let value: String?
    public let help: String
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
    /// Empty, or the default, removes it.
    case character(String)
    case listenKey(String)
    case listenLanguage(String)
    case listenSounds(Bool)
    case listenVolume(Int)
    /// Empty removes the command.
    case listenOnStart(String)
    case listenHistory(Bool)

    /// The arguments to `voice`.
    public var arguments: [String] {
        let (key, value): (String, String) = switch self {
        case .voice(let id): ("voice", id)
        case .volume(let level): ("volume", Change.number(level))
        case .character(let text): ("character", text)
        case .listenKey(let key): ("listen.key", key)
        case .listenLanguage(let language): ("listen.language", language)
        case .listenSounds(let on): ("listen.sounds", String(on))
        case .listenVolume(let percent): ("listen.volume", String(percent))
        case .listenOnStart(let command): ("listen.on_start", command)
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
