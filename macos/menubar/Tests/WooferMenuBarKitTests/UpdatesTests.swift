import Foundation
import Testing
@testable import WooferMenuBarKit

@Suite struct UpdatesTests {
    let app = ["/Applications/Woofer.app/Contents/MacOS/WooferMenuBar"]
    /// 32 bytes, as an Ed25519 public key is.
    let key = Data(repeating: 7, count: 32).base64EncodedString()

    @Test func anInstalledAppWithAKeyUpdates() {
        #expect(updatesItself(installed: true, arguments: app, info: ["SUPublicEDKey": key]))
        #expect(updatesItself(installed: true, arguments: app + ["--about"], info: ["SUPublicEDKey": key]))
    }

    /// Sparkle shows an alert when it starts with a key it cannot read.
    @Test(arguments: ["", "TODO", "c2hvcnQ="])
    func neverWithoutAKeySparkleTakes(key: String) {
        #expect(!updatesItself(installed: true, arguments: app, info: ["SUPublicEDKey": key]))
        #expect(!updatesItself(installed: true, arguments: app, info: [:]))
    }

    @Test func neverFromABuildDirectory() {
        #expect(!updatesItself(installed: false, arguments: app, info: ["SUPublicEDKey": key]))
    }

    @Test(arguments: ["--icon", "--icon-demo", "--hud-preview", "--hud-notice", "--unregister", "--extract-vocab"])
    func neverForAPreviewFlag(flag: String) {
        #expect(!updatesItself(installed: true, arguments: app + [flag], info: ["SUPublicEDKey": key]))
    }
}

/// Which of the app, 10, and woofer, 20, quits first for an update.
@Suite struct WooferEndTests {
    /// The installer waits for the app: the new one then finds no old
    /// woofer still ending.
    @Test func wooferEndsBeforeTheAppTheInstallerWaitsFor() {
        #expect(wooferEnd(running: [10, 20], app: 10) == .beforeApp([20]))
    }

    /// The installer waits for woofer, and opens the new app at once when
    /// it ends: the old one must be gone by then.
    @Test func wooferTheInstallerWaitsForEndsAfterTheApp() {
        #expect(wooferEnd(running: [20, 10], app: 10) == .afterApp([20]))
    }

    @Test func nothingElseRunningNothingEnds() {
        #expect(wooferEnd(running: [10], app: 10) == nil)
        #expect(wooferEnd(running: [], app: 10) == nil)
    }
}

/// What a release ships for Sparkle: the bundle's Info.plist, and the
/// appcast `scripts/appcast.sh` renders.
@Suite struct AppcastTests {
    let root = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent()

    @Test func theAppReadsTheLatestReleasesAppcast() throws {
        let info = try #require(NSDictionary(contentsOf: root.appendingPathComponent("macos/Info.plist")))
        #expect(info["SUFeedURL"] as? String == "https://github.com/lineofflight/woofer/releases/latest/download/appcast.xml")
        // On from the start, so Sparkle does not ask; and never installed
        // unasked, as `Updater` says.
        #expect(info["SUEnableAutomaticChecks"] as? Bool == true)
        #expect(info["SUAllowsAutomaticUpdates"] as? Bool == false)
        // Empty until there is a key, and then one Sparkle takes.
        let key = try #require(info["SUPublicEDKey"] as? String)
        #expect(key.isEmpty || Data(base64Encoded: key)?.count == 32)
    }

    @Test func theAppcastOffersTheRelease() throws {
        let item = try appcast(notes: "Faster & better.\n\n- `a < b`")
        #expect(item.text("sparkle:version") == "1.2.3")
        #expect(item.text("sparkle:shortVersionString") == "1.2.3")
        #expect(item.text("sparkle:minimumSystemVersion") == "14.0")
        #expect(item.text("description") == "Faster & better.\n\n- `a < b`")
        #expect(item.elements(forName: "description").first?.attribute(forName: "sparkle:format")?.stringValue == "markdown")
        let enclosure = try #require(item.elements(forName: "enclosure").first)
        #expect(enclosure.attribute(forName: "url")?.stringValue == "https://github.com/lineofflight/woofer/releases/download/v1.2.3/Woofer-1.2.3-macos-arm64.zip")
        #expect(enclosure.attribute(forName: "length")?.stringValue == "5")
        #expect(enclosure.attribute(forName: "sparkle:edSignature")?.stringValue == "c2ln+/==")
    }

    /// Notes may hold what ends a CDATA section.
    @Test func theNotesCannotEndTheirSection() throws {
        #expect(try appcast(notes: "a ]]> b <c>").text("description") == "a ]]> b <c>")
    }

    /// The item of the appcast for a 5-byte zip of 1.2.3.
    private func appcast(notes: String) throws -> XMLElement {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let zip = directory.appendingPathComponent("Woofer-1.2.3-macos-arm64.zip")
        try Data("12345".utf8).write(to: zip)
        let file = directory.appendingPathComponent("notes.md")
        try Data(notes.utf8).write(to: file)
        let shell = Shell(path: root.appendingPathComponent("scripts/appcast.sh").path)
        let outcome = shell.run(["1.2.3", zip.path, "c2ln+/==", file.path])
        #expect(outcome.status == 0, "\(outcome.stderr)")
        let document = try XMLDocument(xmlString: outcome.stdout)
        return try #require(try document.nodes(forXPath: "/rss/channel/item").first as? XMLElement)
    }
}

private extension XMLElement {
    func text(_ name: String) -> String? { elements(forName: name).first?.stringValue }
}
