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
        #expect(about.links.map(\.title) == ["Source Code", "Acknowledgements", "GPLv3 License"])
        #expect(about.links.map(\.url.absoluteString) == [
            "https://github.com/lineofflight/callbox",
            "https://github.com/lineofflight/callbox/blob/main/THIRD_PARTY_NOTICES.md",
            "https://github.com/lineofflight/callbox/blob/main/LICENSE",
        ])
    }

    /// Report an Issue… opens a new GitHub issue, as Tailscale's opens its
    /// form.
    @Test func anIssueIsReportedOnGitHub() {
        #expect(About.reportIssue.absoluteString == "https://github.com/lineofflight/callbox/issues/new")
    }

    @Test func theFooterSaysWhoseItIs() {
        #expect(About.footer == "© 2026 Line of Flight B.V.")
    }

    @Test func theSummaryIsTheTagline() {
        #expect(About.summary == "Voice in, voice out for agents. All runs locally.")
    }
}
