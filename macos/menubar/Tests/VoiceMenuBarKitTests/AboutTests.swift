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
        #expect(about.links.map(\.title) == ["Project Page", "Acknowledgements", "MIT License"])
        #expect(about.links.map(\.url.absoluteString) == [
            "https://github.com/lineofflight/voice",
            "https://github.com/lineofflight/voice/blob/main/THIRD_PARTY_NOTICES.md",
            "https://github.com/lineofflight/voice/blob/main/LICENSE",
        ])
    }

    /// Report an Issue… opens a new GitHub issue, as Tailscale's opens its
    /// form.
    @Test func anIssueIsReportedOnGitHub() {
        #expect(About.reportIssue.absoluteString == "https://github.com/lineofflight/voice/issues/new")
    }

    @Test func theFooterSaysWhoseItIsAndUnderWhichLicense() {
        #expect(About.copyright == ["© 2026 Line of Flight B.V.", "Voice is open source, under the MIT License."])
    }

    @Test func theSummaryIsTheReadmes() {
        #expect(About.summary == "Talk with your agents: say lets them speak, and listen lets you speak to them. Both run on this Mac, and nothing said either way leaves it.")
    }
}
