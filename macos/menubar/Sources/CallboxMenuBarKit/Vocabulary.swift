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
    lines(document, fenced: false)
        .components(separatedBy: "\n\n")
        .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        .filter { !$0.isEmpty }
}

/// `document`'s lines in its fenced code blocks, or those out of them.
private func lines(_ document: String, fenced wanted: Bool) -> String {
    var kept: [Substring] = []
    var fenced = false
    for line in document.split(separator: "\n", omittingEmptySubsequences: false) {
        let trimmed = line.drop { $0 == " " }
        if trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") {
            fenced.toggle()
        } else if fenced == wanted {
            kept.append(line)
        }
    }
    return kept.joined(separator: "\n")
}

/// What `documents` say in prose, and what they write as code, in blocks
/// and spans. A span left open ends with its paragraph; a backtick stays
/// in its place, so the words around it are not read as one phrase.
private func proseAndCode(_ documents: [String]) -> (prose: String, code: String) {
    let span = try! NSRegularExpression(pattern: "(?<!`)(`+)(?!`)[\\s\\S]*?(?<!`)\\1(?!`)")
    var prose: [String] = []
    var code = documents.map { lines($0, fenced: true) }
    for paragraph in documents.flatMap(paragraphs) {
        let all = NSRange(paragraph.startIndex..., in: paragraph)
        code += span.matches(in: paragraph, range: all).map { String(paragraph[Range($0.range, in: paragraph)!]) }
        prose.append(span.stringByReplacingMatches(in: paragraph, range: all, withTemplate: "`"))
    }
    return (prose.joined(separator: "\n\n"), code.joined(separator: "\n\n"))
}

/// The acronyms `documents` use in prose `least` times or more, which the
/// model is apt to miss: 2 to 6 capitals, a plural counted as the one, the
/// most used first, `most` at most. Not numerals, nor words, as `ordinary`
/// says one in lower case is: a term is typed as written wherever it is
/// heard.
public func vocabularyAcronyms(
    _ documents: [String],
    least: Int = 3,
    most: Int = 10,
    ordinary: (String) -> Bool = { _ in false }
) -> [String] {
    let prose = proseAndCode(documents).prose
    // Not part of a longer name, a variable or a file's name.
    let acronym = try! NSRegularExpression(pattern: "(?<![\\w$])([A-Z]{2,6})s?(?!\\w|\\.\\w)")
    var counts: [String: Int] = [:]
    var order: [String] = []
    for match in acronym.matches(in: prose, range: NSRange(prose.startIndex..., in: prose)) {
        let found = String(prose[Range(match.range(at: 1), in: prose)!])
        if counts[found] == nil { order.append(found) }
        counts[found, default: 0] += 1
    }
    let ranked = order.enumerated()
        .filter { counts[$0.element]! >= least && !numeral($0.element) && !ordinary($0.element.lowercased()) }
        .sorted { (counts[$0.element]!, -$0.offset) > (counts[$1.element]!, -$1.offset) }
        .map(\.element)
    return Array(ranked.prefix(most))
}

/// Whether `text` is a Roman numeral below 90, as docs number things: CC,
/// CD and CI are names.
private func numeral(_ text: String) -> Bool {
    text.range(of: "^(XL|L?X{0,3})(IX|IV|V?I{0,3})$", options: .regularExpression) != nil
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
/// else as first spelled; those found in more chunks first. None that
/// `documents`, which the model read, write only as code. `acronyms`, the
/// docs' own, go before them all, `most` together at most.
public func vocabularyTerms(
    _ found: [[String]],
    documents: [String] = [],
    acronyms: [String] = [],
    most: Int = 25,
    ordinary: (String) -> Bool = { _ in false }
) -> [String] {
    let (prose, code) = proseAndCode(documents)
    let listed = Set(acronyms.flatMap { [$0.lowercased(), $0.lowercased() + "s"] })
    var spelled: [String: String] = [:]
    var chunks: [String: Int] = [:]
    var order: [String] = []
    for terms in found {
        var seen = Set<String>()
        for term in terms.compactMap(said) where !common(term, ordinary) {
            let key = term.lowercased()
            if listed.contains(key) || (has(code, term) && !has(prose, term)) { continue }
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
    return Array((acronyms + ranked).prefix(most))
}

/// Whether `text` has `term`, as words of its own, in any case and broken
/// across lines anywhere.
private func has(_ text: String, _ term: String) -> Bool {
    let words = term.split(separator: " ").map { NSRegularExpression.escapedPattern(for: String($0)) }
    let pattern = "(?<!\\w)" + words.joined(separator: "\\s+") + "(?!\\w)"
    return text.range(of: pattern, options: [.regularExpression, .caseInsensitive]) != nil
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
        term.contains(where: \.isLetter), !words.contains(where: { $0.hasPrefix("-") }),
        !words.contains(where: { identifier(String($0)) })
    else {
        return nil
    }
    return term
}

/// Whether `word` is code's name by its shape: in lowerCamelCase, as
/// selectClaims, or of a package, as keys.Schema. Not iPhone or jQuery, a
/// letter before the capital, nor macOS and its like.
private func identifier(_ word: String) -> Bool {
    word.range(of: "^[a-z]{2,}([A-Z](?!S$)|\\.[A-Za-z])", options: .regularExpression) != nil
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
