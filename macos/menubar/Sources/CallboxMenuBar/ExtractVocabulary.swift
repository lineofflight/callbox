import AppKit
import CallboxMenuBarKit
#if canImport(FoundationModels)
import FoundationModels
#endif

/// `CallboxMenuBar --extract-vocab FILE...`, as callbox runs it: the terms
/// a project's people say, learned from its docs by Apple's on-device
/// model, printed a line each. Exits 0 with them, 1 where the model is
/// not there, as before macOS 26, or could read none of the docs. Never
/// logs the docs or the terms.
enum ExtractVocabulary {
    static func run(files: [String]) async -> Never {
        let documents = files.compactMap { try? String(contentsOfFile: $0, encoding: .utf8) }
        guard let terms = await extract(documents) else { exit(1) }
        for term in terms {
            print(term)
        }
        fflush(stdout)
        exit(0)
    }

    private static func extract(_ documents: [String]) async -> [String]? {
        #if canImport(FoundationModels)
        if #available(macOS 26.0, *) {
            return await OnDevice.extract(documents)
        }
        #endif
        log("learning a vocabulary needs macOS 26 or later")
        return nil
    }
}

#if canImport(FoundationModels)
@available(macOS 26.0, *)
private enum OnDevice {
    static func extract(_ documents: [String]) async -> [String]? {
        guard case .available = SystemLanguageModel.default.availability else {
            log("Apple's on-device model is not available: \(SystemLanguageModel.default.availability)")
            return nil
        }
        let chunks = vocabularyChunks(documents)
        var found: [[String]] = []
        for chunk in chunks {
            if let terms = await ask(chunk) {
                found.append(terms)
            }
        }
        if !chunks.isEmpty && found.isEmpty {
            return nil
        }
        let words = Set(found.joined().flatMap { $0.lowercased().split(separator: " ").map(String.init) })
        let known = await MainActor.run { words.filter(english) }
        return vocabularyTerms(found, ordinary: known.contains)
    }

    /// Whether the system's English dictionary knows `word`, the user's
    /// own words in it included. On the main thread, as the spell checker
    /// must be.
    @MainActor private static func english(_ word: String) -> Bool {
        let checker = NSSpellChecker.shared
        let miss = checker.checkSpelling(
            of: word, startingAt: 0, language: "en", wrap: false, inSpellDocumentWithTag: 0, wordCount: nil)
        return miss.location == NSNotFound
    }

    /// The terms in `chunk`; where the model cannot, as it is too long for
    /// it, in its first half; else nil.
    private static func ask(_ chunk: String) async -> [String]? {
        do {
            return try await respond(chunk)
        } catch {
            log("the on-device model could not read a chunk of the docs, \(chunk.count) characters: \(error)")
            return try? await respond(String(chunk.prefix(chunk.count / 2)))
        }
    }

    private static func respond(_ chunk: String) async throws -> [String] {
        let session = LanguageModelSession(instructions: vocabularyInstructions)
        let response = try await session.respond(
            to: vocabularyPrompt(chunk),
            schema: schema,
            options: GenerationOptions(temperature: 0)
        )
        return try response.content.value([String].self, forProperty: "terms")
    }

    /// A list of 25 strings at most, as the model must answer.
    private static let schema: GenerationSchema = {
        let terms = DynamicGenerationSchema(
            arrayOf: DynamicGenerationSchema(type: String.self),
            minimumElements: 0,
            maximumElements: 25
        )
        let root = DynamicGenerationSchema(
            name: "Vocabulary",
            description: "The terms a project's people say aloud",
            properties: [
                .init(name: "terms", description: "Each term, as the documentation spells it", schema: terms)
            ]
        )
        // Fixed, so it is always well formed.
        return try! GenerationSchema(root: root, dependencies: [])
    }()
}
#endif
