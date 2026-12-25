import AppKit
import WooferMenuBarKit

/// Offers to move the app to an Applications folder when it is opened
/// where it was downloaded: only from there does it start at login, and a
/// translocated app's path, new each time, can be neither a login item nor
/// launchd's job.
enum MoveToApplications {
    /// Set once the offer is declined, so it is never made again.
    private static let declined = "declinedMoveToApplications"

    /// Makes the offer, where `moveTarget` says to. True when the app has
    /// moved: this one quits once the copy has opened, and must start
    /// nothing meanwhile.
    static func offer() -> Bool {
        let bundle = Bundle.main.bundlePath
        let original = originalPath(of: bundle)
        let files = FileManager.default
        guard let target = moveTarget(
            bundle: bundle, original: original, home: NSHomeDirectory(), arguments: CommandLine.arguments,
            declined: UserDefaults.standard.bool(forKey: declined),
            exists: files.fileExists(atPath:), writable: files.isWritableFile(atPath:)
        ) else { return false }
        guard agreed() else {
            UserDefaults.standard.set(true, forKey: declined)
            log("not moving to Applications, and not asking again")
            return false
        }
        let destination = URL(fileURLWithPath: target)
        do {
            // The copy is of the app that runs, not of what may be at its
            // original path by now.
            let requirement = try ownRequirement()
            try installCopy(
                of: URL(fileURLWithPath: bundle), at: destination,
                check: { try checkSignature(of: $0, meets: requirement) }, trash: trash
            )
        } catch {
            log("could not move to \(target): \(error.localizedDescription)")
            tell("Could not move Woofer to Applications", error.localizedDescription)
            return false
        }
        log("copied to \(target)")
        let download = downloadToTrash(bundle: bundle, original: original, readOnly: isOnReadOnlyVolume)
        DispatchQueue.global().async {
            endOthers(with: destination)
            open(destination, trashing: download)
        }
        return true
    }

    private static func agreed() -> Bool {
        let alert = NSAlert()
        alert.messageText = "Move to Applications folder?"
        alert.informativeText = "Woofer works best from your Applications folder: it can open at login, keep its macOS permissions and update reliably."
        alert.addButton(withTitle: "Move to Applications")
        alert.addButton(withTitle: "Do Not Move").keyEquivalent = "\u{1b}"
        NSApp.activate(ignoringOtherApps: true)
        return alert.runModal() == .alertFirstButtonReturn
    }

    /// Ends the Woofer already running, if any: its menu bar, and woofer
    /// itself, taken out of launchd too, so the copy starts its own rather
    /// than leave an older one running from the Trash. The `woofer` run is
    /// the copy's, whose signature was checked, never the older one's.
    private static func endOthers(with app: URL) {
        let others = NSRunningApplication.runningApplications(withBundleIdentifier: Bundle.main.bundleIdentifier ?? "")
            .filter { $0 != .current }
        others.forEach { $0.terminate() }
        let deadline = Date().addingTimeInterval(5)
        while others.contains(where: { !$0.isTerminated }), Date() < deadline {
            Thread.sleep(forTimeInterval: 0.1)
        }
        others.filter { !$0.isTerminated }.forEach { $0.forceTerminate() }
        let stopped = Shell(path: "\(app.path)/Contents/MacOS/woofer").run(["stop"])
        if stopped.status != 0 {
            log("could not stop woofer: \(stopped.stderr)")
        }
    }

    /// Opens the copy, puts the `download` in the Trash, and quits. A
    /// second instance outright, as macOS may otherwise bring this one
    /// forward: they share an identifier.
    private static func open(_ app: URL, trashing download: String?) {
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.createsNewApplicationInstance = true
        NSWorkspace.shared.openApplication(at: app, configuration: configuration) { _, error in
            DispatchQueue.main.async {
                if let error {
                    log("could not open \(app.path): \(error.localizedDescription)")
                    tell("Woofer is in Applications, but could not be opened", "Open it from there. \(error.localizedDescription)")
                } else if let download {
                    do {
                        _ = try trash(URL(fileURLWithPath: download))
                    } catch {
                        log("could not put \(download) in the Trash: \(error.localizedDescription)")
                    }
                }
                NSApp.terminate(nil)
            }
        }
    }

    private static func trash(_ url: URL) throws -> URL? {
        var trashed: NSURL?
        try FileManager.default.trashItem(at: url, resultingItemURL: &trashed)
        return trashed as URL?
    }

    private static func tell(_ what: String, _ why: String) {
        let alert = NSAlert()
        alert.messageText = what
        alert.informativeText = why
        NSApp.activate(ignoringOtherApps: true)
        alert.runModal()
    }

    private static func isOnReadOnlyVolume(_ path: String) -> Bool {
        let values = try? URL(fileURLWithPath: path).resourceValues(forKeys: [.volumeIsReadOnlyKey])
        return values?.volumeIsReadOnly ?? false
    }

    /// Where the app at `path` really is when macOS has translocated it,
    /// `path` itself when not, nil when it cannot be told. Security
    /// exports the call but no header declares it, so it is looked up.
    private static func originalPath(of path: String) -> String? {
        typealias Original = @convention(c) (CFURL, UnsafeMutablePointer<Unmanaged<CFError>?>?) -> Unmanaged<CFURL>?
        guard let security = dlopen("/System/Library/Frameworks/Security.framework/Security", RTLD_LAZY),
              let symbol = dlsym(security, "SecTranslocateCreateOriginalPathForURL")
        else { return nil }
        let original = unsafeBitCast(symbol, to: Original.self)
        let url = original(URL(fileURLWithPath: path) as CFURL, nil)?.takeRetainedValue()
        return (url as URL?)?.path
    }
}
