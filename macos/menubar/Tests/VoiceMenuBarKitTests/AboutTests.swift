import Foundation
import Testing
@testable import VoiceMenuBarKit

@Suite struct AboutTests {
    let resources = URL(fileURLWithPath: "/Users/me/Applications/Voice Menu Bar.app/Contents/Resources")

    @Test func theVersionIsTheBundles() {
        let about = About(info: ["CFBundleShortVersionString": "0.1.0"], resources: resources) { _ in true }
        #expect(about.version == "Version 0.1.0")
    }

    @Test func noVersionWithoutOne() {
        #expect(About(info: [:], resources: nil) { _ in true }.version == nil)
    }

    @Test func theLicenseAndNoticesAreTheBundlesWhenItCarriesThem() {
        let about = About(info: [:], resources: resources) { _ in true }
        #expect(about.links.map(\.title) == ["Project Page", "MIT License", "Third-Party Notices"])
        #expect(about.links.map(\.url) == [
            URL(string: "https://github.com/lineofflight/voice")!,
            resources.appendingPathComponent("LICENSE"),
            resources.appendingPathComponent("THIRD_PARTY_NOTICES.md"),
        ])
    }

    @Test func elseTheProjectsCopies() {
        let about = About(info: [:], resources: resources) { $0.hasSuffix("/LICENSE") }
        #expect(about.links.map(\.url.absoluteString) == [
            "https://github.com/lineofflight/voice",
            resources.appendingPathComponent("LICENSE").absoluteString,
            "https://github.com/lineofflight/voice/blob/main/THIRD_PARTY_NOTICES.md",
        ])
        let bare = About(info: [:], resources: nil) { _ in true }
        #expect(bare.links.map(\.url.absoluteString) == [
            "https://github.com/lineofflight/voice",
            "https://github.com/lineofflight/voice/blob/main/LICENSE",
            "https://github.com/lineofflight/voice/blob/main/THIRD_PARTY_NOTICES.md",
        ])
    }

    @Test func theSummaryIsTheReadmes() {
        #expect(About.summary == "Talk with your agents: say lets them speak, and listen lets you speak to them. Both run on this Mac, and nothing said either way leaves it.")
    }

    @Test func theCreditsNameWhatYouHearAndSee() {
        #expect(About.credits.map(\.part) == ["Speech", "Dictation", "App icon"])
        #expect(About.credits.map { String($0.text.characters) } == [
            "Kyutai's Pocket TTS, under CC BY 4.0",
            "NVIDIA's Parakeet Unified, under the NVIDIA Open Model License, and Parakeet TDT v3, under CC BY 4.0",
            "Made from “Shure mikrofon 55S.jpg” by Holger Ellgaard, under CC BY-SA 3.0",
        ])
    }

    @Test func theIconsCreditLinksItsSourceAndLicense() {
        let icon = About.credits[2].text
        let links = icon.runs.compactMap { run in run.link.map { (String(icon[run.range].characters), $0.absoluteString) } }
        #expect(links.map(\.0) == ["“Shure mikrofon 55S.jpg”", "CC BY-SA 3.0"])
        #expect(links.map(\.1) == [
            "https://commons.wikimedia.org/wiki/File:Shure_mikrofon_55S.jpg",
            "https://creativecommons.org/licenses/by-sa/3.0/",
        ])
    }
}
