import Testing
@testable import CallboxMenuBarKit

@Suite struct HistoryTests {
    @Test func dictationsAreDecodedNewestFirstAsListed() throws {
        let json = #"[{"number": 1, "at": 1761580000, "ago": "4 min ago", "text": "fix the test"}, {"number": 2, "at": 1761570000, "ago": "2 h ago", "text": "run it again"}]"#
        let dictations = try Dictation.decode(json)
        #expect(dictations.map(\.number) == [1, 2])
        #expect(dictations[0].text == "fix the test")
        #expect(dictations[1].ago == "2 h ago")
    }

    @Test func noneIsEmpty() throws {
        #expect(try Dictation.decode("[]").isEmpty)
    }

    // Ported from OpenWhisperer's TranscriptHistoryBuffer.menuLabel.
    @Test func aLabelIsOneLineCutTo50Characters() {
        let fifty = String(repeating: "a", count: 50)
        #expect(menuLabel("hi") == "hi")
        #expect(menuLabel(fifty) == fifty)
        let cut = menuLabel(fifty + "a")
        #expect(cut == String(repeating: "a", count: 49) + "…")
        #expect(cut.count == 50)
        #expect(menuLabel("a\nb\r\nc\r") == "a b c")
        #expect(menuLabel("  padded  ") == "padded")
        let family = String(repeating: "👨‍👩‍👧‍👦", count: 60)
        #expect(menuLabel(family) == String(repeating: "👨‍👩‍👧‍👦", count: 49) + "…")
    }
}
