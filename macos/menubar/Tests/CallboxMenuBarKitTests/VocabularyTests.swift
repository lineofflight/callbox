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

    /// What a project's docs write in capitals again and again is said
    /// aloud, whether the model lists it or not: most often first, its
    /// plural the same, the first written where two are as often.
    @Test func acronymsTheDocsUseOftenAreTerms() {
        let doc = """
            MARC and DNB. An ISBN, two ISBNs, the ISBN's digits (ISBN).

            MARC, OAI-PMH, MARC. DNB, DNB: OAI-PMH and OAI-PMH. ONIX twice, ONIX.
            """
        #expect(vocabularyAcronyms([doc]) == ["ISBN", "MARC", "DNB", "OAI", "PMH"])
        #expect(vocabularyAcronyms(["An ISBN.", "ISBN", "One ISBN more."]) == ["ISBN"], "across the docs")
        let many = (0..<12).map { "AB\(Character(UnicodeScalar(65 + $0)!))" }
        let often = many.map { "\($0) \($0) \($0)" }.joined(separator: "\n")
        #expect(vocabularyAcronyms([often]) == Array(many.prefix(10)))
    }

    /// Only prose counts: not code blocks or spans, names with digits,
    /// underscores or a file's ending, nor what is too long for an acronym.
    @Test func acronymsInCodeAreNotCounted() {
        let unsaid = ["`DNB`", "``DNB ` DNB``", "`a DNB\nb`", "DNB_URL", "DNB2", "DNB.md", "$DNB", "xDNB", "DNBx", "DNBDNBD"]
        for code in unsaid {
            #expect(vocabularyAcronyms(["DNB, DNB and \(code)"]) == [], "\(code)")
        }
        #expect(vocabularyAcronyms(["DNB DNB\n\n```\nDNB\n```\n"]) == [])
        // A backtick left open ends with its paragraph.
        #expect(vocabularyAcronyms(["A ` left open.\n\nDNB DNB DNB.\n\nAnother ` here."]) == ["DNB"])
    }

    /// Each term is typed as written wherever it is heard, so a word in
    /// capitals would take over the word; nor is a numeral a name.
    @Test func wordsInCapitalsAndNumeralsAreNoAcronyms() {
        let doc = Array(repeating: "BY NEVER ISBN II IV XIV XL CLI", count: 3).joined(separator: "\n")
        #expect(vocabularyAcronyms([doc], ordinary: ["by", "never"].contains) == ["ISBN", "CLI"])
    }

    /// The docs' acronyms go before what the model gives, each once
    /// whatever its case, or as a plural, within the most kept.
    @Test func acronymsGoBeforeTheModelsTerms() {
        let terms = vocabularyTerms([["Crossref", "Isbn", "ISBNs", "Kamal", "isbnio", "ISBNIO"]], acronyms: ["ISBN", "MARC"])
        #expect(terms == ["ISBN", "MARC", "Crossref", "Kamal", "ISBNIO"])
        let many = (1...40).map { "Term\($0)" }
        let most = vocabularyTerms([many], acronyms: ["ISBN", "MARC"])
        #expect(most.count == 25)
        #expect(most.prefix(3) == ["ISBN", "MARC", "Term1"])
    }

    /// The model lists code's names for all it is told: those in
    /// lowerCamelCase or of a package are dropped by their shape.
    @Test func codesNamesAreLeftOut() {
        let terms = vocabularyTerms([[
            "selectClaims", "parseLatin1", "oaiCatalogues", "parseDBC", "keys.Schema", "store.Schema",
            "SQLite", "PyPI", "NuGet", "ShellCheck", "macOS", "iPhone", "jQuery", "Node.js", "PDL 1.0",
        ]])
        #expect(terms == ["SQLite", "PyPI", "NuGet", "ShellCheck", "macOS", "iPhone", "jQuery", "Node.js", "PDL 1.0"])
    }

    /// What the docs write only as code is code's name; what their prose
    /// has too, or they nowhere have as given, stays.
    @Test func termsOnlyInCodeAreLeftOut() {
        let doc = """
            `ProductCodeParser` reads it, and `TestLiveIsTheBuild` checks. ShellCheck runs, as `ShellCheck`,
            on National Diet
            Library's.

            ```go
            type UserAgent struct{}
            ```

            UserAgents are many.
            """
        let terms = vocabularyTerms(
            [["ProductCodeParser", "TestLiveIsTheBuild", "UserAgent", "ShellCheck", "National Diet Library", "Kamal"]],
            documents: [doc]
        )
        #expect(terms == ["ShellCheck", "National Diet Library", "Kamal"])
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
