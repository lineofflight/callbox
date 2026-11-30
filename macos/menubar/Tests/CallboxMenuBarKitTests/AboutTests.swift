import Foundation
import Testing
@testable import CallboxMenuBarKit

@Suite struct AboutTests {
    @Test func theVersionIsTheBundles() {
        #expect(About(info: ["CFBundleShortVersionString": "0.1.0"]).version == "Version 0.1.0")
    }

    @Test func noVersionWithoutOne() {
        #expect(About(info: [:]).version == nil)
    }

    /// As Tailscale's About does: the acknowledgements and the license on
    /// the project's site, not credits in the window.
    @Test func theLinksAreTheProjectsPages() {
        let about = About(info: [:])
        #expect(about.links.map(\.title) == ["Source Code", "Acknowledgements"])
        #expect(about.links.map(\.url.absoluteString) == [
            "https://github.com/lineofflight/callbox",
            "https://github.com/lineofflight/callbox/blob/main/THIRD_PARTY_NOTICES.md",
        ])
    }

    /// Report an Issue… opens a new GitHub issue, as Tailscale's opens its
    /// form.
    @Test func anIssueIsReportedOnGitHub() {
        #expect(About.reportIssue.absoluteString == "https://github.com/lineofflight/callbox/issues/new")
    }

    /// The license is linked where the footer names it, not among the
    /// links.
    @Test func theFooterSaysWhoseItIsAndLinksItsLicense() {
        let footer = About.footer
        #expect(String(footer.characters) == "© 2026 Line of Flight B.V. · MIT License")
        let links = footer.runs.compactMap { run in run.link.map { (String(footer[run.range].characters), $0.absoluteString) } }
        #expect(links.map(\.0) == ["MIT License"])
        #expect(links.map(\.1) == ["https://github.com/lineofflight/callbox/blob/main/LICENSE"])
    }

    /// The models, named where the settings no longer do.
    @Test func itNamesTheModelsThatSpeakAndHear() {
        #expect(About.models == "Speech by Kyutai's Pocket TTS, dictation by NVIDIA's Parakeet.")
    }

    @Test func theSummaryIsTheTagline() {
        #expect(About.summary == "Voice in, voice out, for your agents. It all runs on this computer.")
    }
}
