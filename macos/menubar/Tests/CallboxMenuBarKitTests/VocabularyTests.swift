import Testing
@testable import CallboxMenuBarKit

@Suite struct VocabularyTests {
    @Test func theFilesAreWhatFollowTheFlag() {
        #expect(extractVocabularyFiles(arguments: ["CallboxMenuBar"]) == nil)
        #expect(extractVocabularyFiles(arguments: ["CallboxMenuBar", "--extract-vocab"]) == [])
        #expect(extractVocabularyFiles(arguments: ["CallboxMenuBar", "--extract-vocab", "/a/AGENTS.md", "/a/README.md"])
            == ["/a/AGENTS.md", "/a/README.md"])
    }

    /// What the model gives is kept only as a term said aloud: no code's
    /// names, paths or flags, nothing a vocabulary line would split.
    @Test func whatTheModelGivesIsFilteredToTerms() {
        let terms = vocabularyTerms([[
            "  ISBN ", "MARC", "is", "ab", "isbn", "snake_case", "src/main.rs", "https://isbn.io",
            "--stage", "Open Library", "a, b", "x: y", "", "DNB", "\tRIS\n", "978-3", "build -trade", "`SRU`",
            "One\u{2028}Two", "Three\u{85}Four", "Five\u{0B}Six",
        ]])
        #expect(terms == ["ISBN", "MARC", "Open Library", "DNB", "RIS", "SRU"])
    }

    /// Words any English speaker uses are no project's: heard as they
    /// are, and each written in capitals, or as a name, would be wrong
    /// everywhere else. Names made of them stay, and acronyms.
    @Test func ordinaryWordsAreLeftOut() {
        let ordinary: Set = ["fallback", "claim", "health", "checks", "open", "library", "ark", "never", "license", "near", "fine"]
        let terms = vocabularyTerms(
            [["fallback", "Claim", "health checks", "Open Library", "ARK", "NEVER", "LICENSE", "Near Fine", "mise", "libris", "Crossref"]],
            ordinary: ordinary.contains
        )
        #expect(terms == ["Open Library", "ARK", "Near Fine", "mise", "libris", "Crossref"])
    }

    /// Several words in lower case are a command, or a phrase: a name of
    /// several words has capitals.
    @Test func severalWordsInLowerCaseAreLeftOut() {
        let terms = vocabularyTerms([["isbnio ingest dnb", "isbnio build", "Streamable HTTP", "ONIX List 17"]])
        #expect(terms == ["Streamable HTTP", "ONIX List 17"])
    }

    /// File names and the like, a dot in lower case, are code's; a
    /// version or a name with capitals is not.
    @Test func fileNamesAreLeftOut() {
        let terms = vocabularyTerms([
            ["dnb.sqlite3", "mise.toml", "isbn.io", "Node.js", "PDL 1.0", "mise", "Cargo.toml", "AGENTS.md"]
        ])
        #expect(terms == ["Node.js", "PDL 1.0", "mise"])
    }

    /// A name is kept as the name, not its possessive, and as written with
    /// capitals where the docs have it so anywhere.
    @Test func aNameIsKeptAsItsNameWithItsCapitals() {
        let terms = vocabularyTerms([
            ["Crossref's", "bnb", "National Diet Library’s", "Kyutai's Pocket TTS"],
            ["Crossref", "BNB", "libris", "LIBRIS", "National Diet Library"],
        ])
        #expect(terms == ["Crossref", "BNB", "National Diet Library", "Kyutai Pocket TTS", "LIBRIS"])
    }

    @Test func atMost25AreKept() {
        let many = (1...40).map { "Term\($0)" }
        let terms = vocabularyTerms([many])
        #expect(terms.count == 25)
        #expect(terms.first == "Term1")
        #expect(terms.last == "Term25")
    }

    /// Across the docs' chunks, a term found in more of them comes first,
    /// spelled as first found.
    @Test func termsFoundMoreOftenComeFirst() {
        let terms = vocabularyTerms([
            ["Kamal", "SQLite", "MARC"],
            ["marc", "Crossref"],
            ["MARC", "SQLite", "OpenAlex"],
        ])
        #expect(terms == ["MARC", "SQLite", "Kamal", "Crossref", "OpenAlex"])
    }

    /// Code blocks are code's names, not what is said: left out, so more
    /// of the prose fits.
    @Test func codeBlocksAreLeftOut() {
        let doc = "# isbn.io\n\nA lookup.\n\n```bash\nmise exec -- go test ./...\n```\n\nThen Kamal.\n"
        let chunks = vocabularyChunks([doc])
        #expect(chunks == ["# isbn.io\n\nA lookup.\n\nThen Kamal."])
    }

    /// Chunks break between paragraphs, a long one cut where it must, and
    /// only so many are read.
    @Test func theDocsAreReadInChunksBetweenParagraphs() {
        let paragraph = String(repeating: "word ", count: 20)  // 100 characters
        let doc = Array(repeating: paragraph, count: 5).joined(separator: "\n\n")
        let chunks = vocabularyChunks([doc, "Second doc."], size: 250, limit: 10)
        #expect(chunks.allSatisfy { $0.count <= 250 })
        #expect(chunks.count == 3)
        #expect(chunks.last == "\(paragraph.trimmingCharacters(in: .whitespacesAndNewlines))\n\nSecond doc.")
        let long = vocabularyChunks([String(repeating: "x", count: 600)], size: 250, limit: 10)
        #expect(long.map(\.count) == [250, 250, 100])
        #expect(vocabularyChunks([doc], size: 250, limit: 2).count == 2)
        #expect(vocabularyChunks(["", "  \n"]).isEmpty)
    }

    @Test func thePromptHoldsTheDocs() {
        #expect(vocabularyPrompt("# isbn.io").hasSuffix("# isbn.io"))
        #expect(vocabularyInstructions.contains("ordinary English words"))
    }
}
