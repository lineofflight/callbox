import Foundation
import Security
import Testing
@testable import WooferMenuBarKit

/// As Safari writes it: FileManager copies only a whole one.
private let quarantine = "0081;00000000;Safari;"
private let translocated = "/private/var/folders/x1/abc/X/AppTranslocation/8D3C-11/d/Woofer.app"

@Suite struct MoveTargetTests {
    @Test(arguments: [
        "/Users/me/Downloads/Woofer.app",
        "/Users/me/Downloads/woofer-0.1.0/Woofer.app",
        "/Users/me/Desktop/Woofer.app",
        "/Volumes/Woofer/Woofer.app",
        translocated,
        "/var/folders/x1/abc/X/AppTranslocation/8D3C-11/d/Woofer.app",
    ])
    func offeredFromWhereADownloadIsOpened(bundle: String) {
        #expect(target(bundle) == "/Applications/Woofer.app")
    }

    @Test func yourApplicationsWhenTheMacsIsNotWritable() {
        #expect(target("/Users/me/Downloads/Woofer.app", writable: false) == "/Users/me/Applications/Woofer.app")
    }

    /// Safari and Finder number a second download.
    @Test func aNumberedDownloadIsStillInstalledAsWoofer() {
        #expect(target("/Users/me/Downloads/Woofer 2.app") == "/Applications/Woofer.app")
    }

    @Test(arguments: ["/Applications/Woofer.app", "/Users/me/Applications/Woofer.app"])
    func neverOnceInstalled(bundle: String) {
        #expect(target(bundle) == nil)
        #expect(target(translocated, original: bundle) == nil)
    }

    @Test(arguments: [
        "/tmp/stage/Woofer.app",
        "/private/tmp/stage/Woofer.app",
        "/var/folders/x1/abc/T/tmp.1/Woofer.app",
        "/private/var/folders/x1/abc/T/tmp.1/Woofer.app",
        "/Users/me/code/woofer/target/stage/Woofer.app",
        "/Users/me/Downloads/woofer/target/stage/Woofer.app",
        "/Users/me/Desktop/woofer/dist/Woofer.app",
        "/Volumes/Work/woofer/macos/menubar/.build/release/Woofer.app",
    ])
    func neverFromABuildOrTemporaryDirectory(bundle: String) {
        #expect(target(bundle) == nil)
        #expect(target(translocated, original: bundle) == nil)
    }

    @Test(arguments: ["/Users/me/Desktop/woofer", "/Volumes/Work/woofer"])
    func neverInsideAGitCheckout(checkout: String) {
        #expect(target("\(checkout)/out/Woofer.app", files: ["\(checkout)/.git"]) == nil)
        #expect(target(translocated, original: "\(checkout)/out/Woofer.app", files: ["\(checkout)/.git"]) == nil)
    }

    /// Dotfiles kept in git, or a user named as a build directory is, say
    /// nothing of the download.
    @Test func whatHomeIsDoesNotMatter() {
        #expect(target("/Users/me/Downloads/Woofer.app", files: ["/Users/me/.git"]) == "/Applications/Woofer.app")
        #expect(target("/Users/dist/Downloads/Woofer.app", home: "/Users/dist") == "/Applications/Woofer.app")
    }

    @Test(arguments: ["/Users/me/Documents/Woofer.app", "/opt/Woofer.app", "/Users/me/Downloads Old/Woofer.app"])
    func neverFromAnywhereElse(bundle: String) {
        #expect(target(bundle) == nil)
    }

    /// macOS translocates only a download, wherever it was unpacked.
    @Test func aTranslocatedAppIsADownloadWhereverItIs() {
        #expect(target(translocated, original: "/Users/me/Documents/Woofer.app") == "/Applications/Woofer.app")
    }

    /// `swift run` runs the bare executable: there is no app to move.
    @Test func neverABareExecutable() {
        #expect(target("/Users/me/Downloads") == nil)
        #expect(target("/Users/me/Downloads/menubar") == nil)
    }

    @Test(arguments: [
        "--icon", "--icon-demo", "--hud-preview", "--hud-notice", "--extract-vocab", "--unregister",
        "--settings", "--agents", "--you", "--about",
    ])
    func neverWithAFlag(flag: String) {
        #expect(target("/Users/me/Downloads/Woofer.app", flags: [flag]) == nil)
    }

    @Test func neverAgainOnceDeclined() {
        #expect(target("/Users/me/Downloads/Woofer.app", declined: true) == nil)
    }

    private func target(
        _ bundle: String, original: String? = nil, home: String = "/Users/me", flags: [String] = [],
        declined: Bool = false, files: Set<String> = [], writable: Bool = true
    ) -> String? {
        moveTarget(
            bundle: bundle, original: original, home: home, arguments: ["WooferMenuBar"] + flags,
            declined: declined, exists: files.contains, writable: { _ in writable }
        )
    }
}

@Suite struct DownloadToTrashTests {
    @Test func theDownloadItself() {
        #expect(downloadToTrash(bundle: "/Users/me/Downloads/Woofer.app", original: nil) { _ in false } == "/Users/me/Downloads/Woofer.app")
    }

    @Test func theOriginalOfATranslocatedApp() {
        let found = downloadToTrash(bundle: translocated, original: "/Users/me/Downloads/Woofer.app") {
            $0 == translocated
        }
        #expect(found == "/Users/me/Downloads/Woofer.app")
    }

    @Test func noneWhenTheOriginalIsUnknown() {
        #expect(downloadToTrash(bundle: translocated, original: nil) { _ in false } == nil)
    }

    @Test func noneOnADiskImage() {
        #expect(downloadToTrash(bundle: "/Volumes/Woofer/Woofer.app", original: nil) { _ in true } == nil)
    }
}

/// Apps made and signed ad hoc in a temporary directory, with a second
/// program inside, as Woofer.app has.
@Suite final class SignatureTests {
    let files = FileManager.default
    let root: URL
    let app: URL

    init() throws {
        root = files.temporaryDirectory.appendingPathComponent("woofer-signed-\(UUID().uuidString)")
        app = root.appendingPathComponent("Woofer.app")
        try make(app, identifier: "test.woofer")
    }

    deinit {
        try? files.removeItem(at: root)
    }

    @Test func aCopyMeetsTheRequirementOfTheAppItIsOf() throws {
        let copy = root.appendingPathComponent("Copy.app")
        try files.copyItem(at: app, to: copy)
        setxattr(copy.path, "com.apple.quarantine", quarantine, quarantine.utf8.count, 0, 0)
        try checkSignature(of: copy, meets: requirement(of: app))
    }

    @Test func anotherAppDoesNot() throws {
        let other = root.appendingPathComponent("Other.app")
        try make(other, identifier: "test.other")
        #expect(throws: (any Error).self) { try checkSignature(of: other, meets: requirement(of: app)) }
        #expect(throws: (any Error).self) { try checkSignature(of: other, meets: ownRequirement()) }
    }

    @Test(arguments: ["MacOS/woofer", "MacOS/Main", "Info.plist", "Resources/planted"])
    func norOneChangedSinceItWasSigned(file: String) throws {
        let requirement = try requirement(of: app)
        let changed = app.appendingPathComponent("Contents/\(file)")
        try files.createDirectory(at: changed.deletingLastPathComponent(), withIntermediateDirectories: true)
        let was = (try? Data(contentsOf: changed)) ?? Data()
        try (was + Data("changed".utf8)).write(to: changed)
        #expect(throws: (any Error).self) { try checkSignature(of: app, meets: requirement) }
    }

    private func make(_ app: URL, identifier: String) throws {
        let programs = app.appendingPathComponent("Contents/MacOS")
        try files.createDirectory(at: programs, withIntermediateDirectories: true)
        for name in ["Main", "woofer"] {
            try files.copyItem(at: URL(fileURLWithPath: "/usr/bin/true"), to: programs.appendingPathComponent(name))
        }
        let info = ["CFBundleExecutable": "Main", "CFBundleIdentifier": identifier, "CFBundlePackageType": "APPL"]
        try PropertyListEncoder().encode(info).write(to: app.appendingPathComponent("Contents/Info.plist"))
        for path in [programs.appendingPathComponent("woofer").path, app.path] {
            let signed = Shell(path: "/usr/bin/codesign").run(["--force", "--identifier", identifier, "--sign", "-", path])
            try #require(signed.status == 0, "\(signed.stderr)")
        }
    }

    private func requirement(of app: URL) throws -> SecRequirement {
        var code: SecStaticCode?
        var requirement: SecRequirement?
        #expect(SecStaticCodeCreateWithPath(app as CFURL, [], &code) == errSecSuccess)
        #expect(SecCodeCopyDesignatedRequirement(try #require(code), [], &requirement) == errSecSuccess)
        return try #require(requirement)
    }
}

/// Real files, in a temporary directory, its own Trash included.
@Suite final class InstallCopyTests {
    let files = FileManager.default
    let root: URL
    let source: URL
    let destination: URL
    let trashed: URL

    init() throws {
        root = files.temporaryDirectory.appendingPathComponent("woofer-move-\(UUID().uuidString)")
        source = root.appendingPathComponent("Downloads/Woofer.app")
        destination = root.appendingPathComponent("Applications/Woofer.app")
        trashed = root.appendingPathComponent("Trash/Woofer.app")
        try files.createDirectory(at: root.appendingPathComponent("Trash"), withIntermediateDirectories: true)
        try app(at: source, "new")
    }

    deinit {
        try? files.removeItem(at: root)
    }

    @Test func copiesTheAppMakingTheFolder() throws {
        try installCopy(of: source, at: destination, check: { _ in }, trash: trash)
        #expect(version(destination) == "new")
        #expect(version(source) == "new")
        #expect(try applications() == ["Woofer.app"])
    }

    @Test func theCopyIsNotQuarantined() throws {
        for path in [source.path, executable(source).path] {
            #expect(setxattr(path, "com.apple.quarantine", quarantine, quarantine.utf8.count, 0, 0) == 0)
        }
        try installCopy(of: source, at: destination, check: { _ in }, trash: trash)
        #expect(!quarantined(destination))
        #expect(!quarantined(executable(destination)))
        #expect(quarantined(source))
    }

    /// Checked while still quarantined, and before the older copy goes.
    @Test func aCopyThatFailsItsCheckIsNeverInstalled() throws {
        try app(at: destination, "old")
        setxattr(source.path, "com.apple.quarantine", quarantine, quarantine.utf8.count, 0, 0)
        #expect(throws: CocoaError.self) {
            try installCopy(of: source, at: destination, check: {
                #expect(self.version($0) == "new")
                #expect(self.quarantined($0))
                throw CocoaError(.fileReadCorruptFile)
            }, trash: trash)
        }
        #expect(version(destination) == "old")
        #expect(try applications() == ["Woofer.app"])
    }

    @Test func anOlderCopyGoesToTheTrash() throws {
        try app(at: destination, "old")
        try installCopy(of: source, at: destination, check: { _ in }, trash: trash)
        #expect(version(destination) == "new")
        #expect(version(trashed) == "old")
        #expect(try applications() == ["Woofer.app"])
    }

    @Test func anOlderCopyThatCannotBeTrashedStays() throws {
        try app(at: destination, "old")
        #expect(throws: CocoaError.self) {
            try installCopy(of: source, at: destination, check: { _ in }) { _ in throw CocoaError(.fileWriteNoPermission) }
        }
        #expect(version(destination) == "old")
        #expect(try applications() == ["Woofer.app"])
    }

    /// Something takes the place as the older copy leaves it: it is not
    /// overwritten, and what was staged is gone.
    @Test func neverOverwritesWhatTookItsPlace() throws {
        try app(at: destination, "old")
        #expect(throws: (any Error).self) {
            try installCopy(of: source, at: destination, check: { _ in }) {
                let at = try self.trash($0)
                try self.app(at: self.destination, "another")
                return at
            }
        }
        #expect(version(destination) == "another")
        #expect(version(trashed) == "old")
        #expect(try applications() == ["Woofer.app"])
    }

    /// The staged copy goes as the older one is trashed, so the new one
    /// cannot take its place.
    @Test func theOlderCopyComesBackWhenTheNewOneCannotTakeItsPlace() throws {
        try app(at: destination, "old")
        #expect(throws: (any Error).self) {
            try installCopy(of: source, at: destination, check: { _ in }) {
                let at = try self.trash($0)
                let folder = self.destination.deletingLastPathComponent()
                for staged in try self.applications() {
                    try self.files.removeItem(at: folder.appendingPathComponent(staged))
                }
                return at
            }
        }
        #expect(version(destination) == "old")
        #expect(try applications() == ["Woofer.app"])
    }

    @Test func aCopyThatFailsLeavesTheOlderOne() throws {
        try app(at: destination, "old")
        #expect(throws: (any Error).self) {
            try installCopy(of: root.appendingPathComponent("gone.app"), at: destination, check: { _ in }, trash: trash)
        }
        #expect(version(destination) == "old")
        #expect(try applications() == ["Woofer.app"])
    }

    private func trash(_ url: URL) throws -> URL? {
        try files.moveItem(at: url, to: trashed)
        return trashed
    }

    private func app(at url: URL, _ version: String) throws {
        try files.createDirectory(at: executable(url).deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(version.utf8).write(to: executable(url))
    }

    private func executable(_ app: URL) -> URL {
        app.appendingPathComponent("Contents/MacOS/woofer")
    }

    private func version(_ app: URL) -> String? {
        try? String(contentsOf: executable(app), encoding: .utf8)
    }

    private func applications() throws -> [String] {
        try files.contentsOfDirectory(atPath: destination.deletingLastPathComponent().path)
    }

    private func quarantined(_ url: URL) -> Bool {
        getxattr(url.path, "com.apple.quarantine", nil, 0, 0, 0) >= 0
    }
}
