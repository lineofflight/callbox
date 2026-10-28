import Foundation
import Testing
@testable import VoiceMenuBarKit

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
        #expect(about.links.map(\.title) == ["Project Page", "Acknowledgements"])
        #expect(about.links.map(\.url.absoluteString) == [
            "https://github.com/lineofflight/voice",
            "https://github.com/lineofflight/voice/blob/main/THIRD_PARTY_NOTICES.md",
        ])
    }

    /// Report an Issue… opens a new GitHub issue, as Tailscale's opens its
    /// form.
    @Test func anIssueIsReportedOnGitHub() {
        #expect(About.reportIssue.absoluteString == "https://github.com/lineofflight/voice/issues/new")
    }

    /// The license is linked where the footer names it, not among the
    /// links.
    @Test func theFooterSaysWhoseItIsAndLinksItsLicense() {
        let footer = About.footer
        #expect(String(footer.characters) == "© 2026 Line of Flight B.V.\nVoice is open source, under the MIT License.")
        let links = footer.runs.compactMap { run in run.link.map { (String(footer[run.range].characters), $0.absoluteString) } }
        #expect(links.map(\.0) == ["MIT License"])
        #expect(links.map(\.1) == ["https://github.com/lineofflight/voice/blob/main/LICENSE"])
    }

    @Test func theSummaryIsTheReadmes() {
        #expect(About.summary == "Talk with your agents: say lets them speak, and listen lets you speak to them. Both run on this Mac, and nothing said either way leaves it.")
    }
}
