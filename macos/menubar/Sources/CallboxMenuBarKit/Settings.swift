import Foundation

/// The settings as `callbox config get --json` prints them: speech's three
/// and dictation's, each with its value, its help line and its choices
/// or range, so the Settings window offers what `callbox config` does. The
/// character agents speak in, which only `callbox config set` changes, is
/// left out. There is no language to pick: on a Mac one model hears
/// every language.
public struct Config: Decodable, Equatable {
    public let file: String
    public let speech: Speech
    public let dictation: Dictation

    public struct Speech: Decodable, Equatable {
        public let voice: VoiceSetting
        public let volume: VolumeSetting
        /// Nil from a callbox older than quiet hours.
        public let quietHours: HoursSetting?

        private enum CodingKeys: String, CodingKey {
            case voice, volume
            case quietHours = "quiet_hours"
        }
    }

    public struct Dictation: Decodable, Equatable {
        public let key: ChoiceSetting
        public let sounds: BoolSetting
        public let background: Background
        public let history: BoolSetting
        /// Hearing the names callbox knows: none from a callbox before it
        /// knew any.
        public let builtinVocabulary: BoolSetting?
        /// Learning a project's vocabulary from its docs: none from a
        /// callbox before it could.
        public let learnVocabulary: BoolSetting?
        /// The apps dictation types into, any when empty: none from a
        /// callbox before the command offered them.
        public let apps: StringListSetting?

        /// What plays under your dictation: more settings may follow.
        public struct Background: Decodable, Equatable {
            public let volume: LevelSetting
        }

        private enum CodingKeys: String, CodingKey {
            case key, sounds, background, history
            case builtinVocabulary = "builtin_vocabulary"
            case learnVocabulary = "learn_vocabulary"
            case apps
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

/// The hours of every day agents are muted in, as the file writes them:
/// `22:00-07:00`, or `off`.
public struct HoursSetting: Decodable, Equatable {
    public let value: String
    public let help: String

    /// The hours, or nil when off.
    public var hours: QuietHours? {
        QuietHours(written: value)
    }
}

/// Quiet hours: from `start` until `end`, each in minutes into the day,
/// over midnight when `end` is the earlier.
public struct QuietHours: Equatable {
    public var start: Int
    public var end: Int

    /// What the window offers before any are set: 22:00 to 07:00.
    public static let night = QuietHours(start: 22 * 60, end: 7 * 60)

    public init(start: Int, end: Int) {
        self.start = start
        self.end = end
    }

    /// The hours `written` as the file writes them; nil for `off`, or
    /// anything else.
    public init?(written: String) {
        let ends = written.split(separator: "-", omittingEmptySubsequences: false).map { end -> Int? in
            let parts = end.split(separator: ":", omittingEmptySubsequences: false)
            guard parts.count == 2, let hour = Int(parts[0]), let minute = Int(parts[1]),
                  (0..<24).contains(hour), (0..<60).contains(minute) else { return nil }
            return hour * 60 + minute
        }
        guard ends.count == 2, let start = ends[0], let end = ends[1] else { return nil }
        self.init(start: start, end: end)
    }

    /// As the file writes them: `22:00-07:00`.
    public var written: String {
        String(format: "%02d:%02d-%02d:%02d", start / 60, start % 60, end / 60, end % 60)
    }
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

/// A setting that is a list of names.
public struct StringListSetting: Decodable, Equatable {
    public let value: [String]
    public let help: String
}

/// `apps` with each of `names` after them, trimmed, unless it is there
/// already however it is cased, as callbox compares them; and never
/// Callbox, which dictation passes over.
public func adding(_ names: [String], to apps: [String]) -> [String] {
    names.reduce(into: apps) { apps, name in
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, !same(name, "Callbox"), !apps.contains(where: { same($0, name) }) else { return }
        apps.append(name)
    }
}

/// `apps` without `app`, however it is cased.
public func removing(_ app: String, from apps: [String]) -> [String] {
    apps.filter { !same($0, app) }
}

private func same(_ one: String, _ other: String) -> Bool {
    one.lowercased() == other.lowercased()
}

/// The name callbox knows the app at `url` by, its bundle's without
/// `.app`; nil for anything else.
public func appName(_ url: URL) -> String? {
    guard url.pathExtension.lowercased() == "app" else { return nil }
    return url.deletingPathExtension().lastPathComponent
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

/// The note under Vocabulary.
public let learnVocabularyNote = "macOS 26 or higher"

/// Whether Vocabulary can be switched: with dictation on, on a Mac
/// `supported`, with the model that learns, which macOS 26 brought.
public func learnVocabularyEnabled(dictationOn: Bool, supported: Bool) -> Bool {
    dictationOn && supported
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

/// A change to one setting, as `callbox config set` takes it.
public enum Change: Equatable {
    case speechVoice(String)
    case speechVolume(Double)
    /// Nil turns them off.
    case speechQuietHours(QuietHours?)
    case dictationKey(String)
    case dictationSounds(Bool)
    case dictationBackgroundVolume(Int)
    case dictationHistory(Bool)
    case dictationBuiltinVocabulary(Bool)
    case dictationLearnVocabulary(Bool)
    /// None for any app.
    case dictationApps([String])

    /// The arguments to `callbox`.
    public var arguments: [String] {
        let (key, value): (String, String) = switch self {
        case .speechVoice(let id): ("speech.voice", id)
        case .speechVolume(let level): ("speech.volume", Change.number(level))
        case .speechQuietHours(let hours): ("speech.quiet_hours", hours?.written ?? "off")
        case .dictationKey(let key): ("dictation.key", key)
        case .dictationSounds(let on): ("dictation.sounds", String(on))
        case .dictationBackgroundVolume(let percent): ("dictation.background.volume", String(percent))
        case .dictationHistory(let on): ("dictation.history", String(on))
        case .dictationBuiltinVocabulary(let on): ("dictation.builtin_vocabulary", String(on))
        case .dictationLearnVocabulary(let on): ("dictation.learn_vocabulary", String(on))
        case .dictationApps(let apps): ("dictation.apps", Change.list(apps))
        }
        return ["config", "set", key, value]
    }

    /// Names as a JSON array, as a name may have a comma in it.
    static func list(_ names: [String]) -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .withoutEscapingSlashes
        // Strings always encode.
        return (try? encoder.encode(names)).map { String(decoding: $0, as: UTF8.self) } ?? "[]"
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
