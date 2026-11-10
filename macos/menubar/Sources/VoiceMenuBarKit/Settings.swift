import Foundation

/// The settings as `voice config get --json` prints them: speech's two and
/// dictation's six, each with its value, its help line and its choices or
/// range, so the Settings window offers what `voice config` does. The
/// character agents speak in, which only `voice config set` changes, is
/// left out.
public struct Config: Decodable, Equatable {
    public let file: String
    public let speech: Speech
    public let dictation: Dictation

    public struct Speech: Decodable, Equatable {
        public let voice: VoiceSetting
        public let volume: VolumeSetting
    }

    public struct Dictation: Decodable, Equatable {
        public let key: ChoiceSetting
        public let language: ChoiceSetting
        public let sounds: BoolSetting
        public let background: Background
        /// Whether a dictation is heard again as it ends and fixed.
        public let fix: BoolSetting
        public let history: BoolSetting

        /// What plays under your dictation: more settings may follow.
        public struct Background: Decodable, Equatable {
            public let volume: LevelSetting
        }
    }

    /// `{"file": ..., "speech": ..., "dictation": ...}` as the command prints it.
    public static func decode(_ json: String) throws -> Config {
        try JSONDecoder().decode(Config.self, from: Data(json.utf8))
    }
}

/// One of speech's voices, under the language its source gives it; the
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

/// How loud the Mac's other sound plays while you dictate, as a whole
/// percentage of your volume from `min` to `max`, which the slider moves
/// by `step`. It is not the microphone.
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
    case speechVoice(String)
    case speechVolume(Double)
    case dictationKey(String)
    case dictationLanguage(String)
    case dictationSounds(Bool)
    case dictationBackgroundVolume(Int)
    case dictationFix(Bool)
    case dictationHistory(Bool)

    /// The arguments to `voice`.
    public var arguments: [String] {
        let (key, value): (String, String) = switch self {
        case .speechVoice(let id): ("speech.voice", id)
        case .speechVolume(let level): ("speech.volume", Change.number(level))
        case .dictationKey(let key): ("dictation.key", key)
        case .dictationLanguage(let language): ("dictation.language", language)
        case .dictationSounds(let on): ("dictation.sounds", String(on))
        case .dictationBackgroundVolume(let percent): ("dictation.background.volume", String(percent))
        case .dictationFix(let on): ("dictation.fix", String(on))
        case .dictationHistory(let on): ("dictation.history", String(on))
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
