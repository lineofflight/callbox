import Foundation

/// The flag callbox runs the menu bar with to learn a project's
/// vocabulary from its docs, the files named after it: the terms are
/// printed a line each, and the app quits.
public let extractVocabularyFlag = "--extract-vocab"

/// The files to learn a vocabulary from, as `arguments` name them after
/// `extractVocabularyFlag`; nil without the flag.
public func extractVocabularyFiles(arguments: [String]) -> [String]? {
    guard let at = arguments.firstIndex(of: extractVocabularyFlag) else { return nil }
    return Array(arguments[(at + 1)...])
}

/// What the model is told it does.
public let vocabularyInstructions = """
    You pick out the words a software project's people say aloud that speech recognition would not know. \
    From the documentation given, list 10 to 25 terms: the project's own name; the names of products, \
    libraries, frameworks, services, datasets, standards and tools it uses; acronyms said aloud; and \
    unusual jargon or proper nouns. Leave out ordinary English words; the project's own commands, \
    functions, types and settings; snake_case and camelCase names; file names, URLs, paths, numbers and \
    command-line flags. Write each term once, as the documentation spells it.
    """

/// What the model is asked of one chunk of the docs.
public func vocabularyPrompt(_ chunk: String) -> String {
    "List the terms in this documentation.\n\n\(chunk)"
}

/// The docs, as chunks the on-device model reads one at a time: without
/// their code blocks, broken between paragraphs, a paragraph longer than
/// `size` characters cut where it must, `limit` chunks at most.
public func vocabularyChunks(_ documents: [String], size: Int = 6000, limit: Int = 5) -> [String] {
    var chunks: [String] = []
    var chunk = ""
    for paragraph in documents.flatMap(paragraphs) {
        for piece in cut(paragraph, size) {
            if chunk.isEmpty {
                chunk = piece
            } else if chunk.count + 2 + piece.count <= size {
                chunk += "\n\n" + piece
            } else {
                chunks.append(chunk)
                chunk = piece
            }
        }
    }
    if !chunk.isEmpty { chunks.append(chunk) }
    return Array(chunks.prefix(limit))
}

/// `document`'s paragraphs, its fenced code blocks left out.
private func paragraphs(_ document: String) -> [String] {
    var prose: [Substring] = []
    var fenced = false
    for line in document.split(separator: "\n", omittingEmptySubsequences: false) {
        let trimmed = line.drop { $0 == " " }
        if trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") {
            fenced.toggle()
        } else if !fenced {
            prose.append(line)
        }
    }
    return prose.joined(separator: "\n")
        .components(separatedBy: "\n\n")
        .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        .filter { !$0.isEmpty }
}

/// `text` in pieces of `size` characters at most.
private func cut(_ text: String, _ size: Int) -> [String] {
    var pieces: [String] = []
    var rest = Substring(text)
    while !rest.isEmpty {
        pieces.append(String(rest.prefix(size)))
        rest = rest.dropFirst(size)
    }
    return pieces
}

/// The terms the model found in each chunk, as kept: those said aloud,
/// not code's names, files, paths, links, flags or numbers, nor what would
/// split a line of a vocabulary file, nor words any English speaker uses,
/// as `ordinary` says a word in lower case is; a name, not its
/// possessive; each once in any case, as first spelled with capitals,
/// else as first spelled; those found in more chunks first, `most` at
/// most.
public func vocabularyTerms(
    _ found: [[String]],
    most: Int = 25,
    ordinary: (String) -> Bool = { _ in false }
) -> [String] {
    var spelled: [String: String] = [:]
    var chunks: [String: Int] = [:]
    var order: [String] = []
    for terms in found {
        var seen = Set<String>()
        for term in terms.compactMap(said) where !common(term, ordinary) {
            let key = term.lowercased()
            if spelled[key] == nil {
                order.append(key)
            }
            if spelled[key].map(lowercase) ?? true {
                spelled[key] = term
            }
            if seen.insert(key).inserted {
                chunks[key, default: 0] += 1
            }
        }
    }
    let ranked = order.enumerated()
        .sorted { (chunks[$0.element]!, -$0.offset) > (chunks[$1.element]!, -$1.offset) }
        .map { spelled[$0.element]! }
    return Array(ranked.prefix(most))
}

/// What a file's name ends in, as docs name them. Not `.js`, as in
/// Node.js.
private let extensions = [
    "md", "txt", "toml", "json", "yaml", "yml", "xml", "plist", "csv", "lock", "env", "log", "sh", "rs",
    "swift", "go", "py", "rb", "html", "db", "sqlite", "sqlite3",
]

/// `term` trimmed, a name for its possessive, if it is one said aloud.
private func said(_ term: String) -> String? {
    let trimmed = term.trimmingCharacters(in: CharacterSet.whitespacesAndNewlines.union(["`", "\"", "'", "*"]))
    let term = trimmed.split(separator: " ")
        .map { word in ["'s", "’s"].first(where: word.hasSuffix).map { word.dropLast($0.count) } ?? word }
        .joined(separator: " ")
    let file = term.split(separator: ".").last.map { extensions.contains($0.lowercased()) } ?? false
    if term.contains(".") && (lowercase(term) || file) {
        return nil
    }
    // Broken across lines, as a vocabulary file reads it, it is several.
    let broken = term.unicodeScalars.contains {
        CharacterSet.newlines.contains($0) || CharacterSet.controlCharacters.contains($0)
    }
    if broken {
        return nil
    }
    let code = ["_", "/", "--", ",", ":"]
    let words = term.split(separator: " ")
    guard term.count >= 3, !code.contains(where: term.contains), !term.hasPrefix("#"), !term.hasPrefix("~"),
        term.contains(where: \.isLetter), !words.contains(where: { $0.hasPrefix("-") })
    else {
        return nil
    }
    return term
}

/// Whether `text` has no capitals.
private func lowercase(_ text: String) -> Bool {
    text == text.lowercased()
}

/// Whether `term` is no name: an ordinary word, in lower case,
/// capitalised, as at the start of a sentence, or in capitals longer than
/// an acronym, as a warning is; or several words in lower case, a command
/// or a phrase. A name made of words has capitals, as an acronym is.
private func common(_ term: String, _ ordinary: (String) -> Bool) -> Bool {
    if term.contains(" ") {
        return lowercase(term)
    }
    let capitalised = term == term.prefix(1).uppercased() + term.dropFirst().lowercased()
    let shouted = term == term.uppercased() && term.count > 4
    return (lowercase(term) || capitalised || shouted) && ordinary(term.lowercased())
}
