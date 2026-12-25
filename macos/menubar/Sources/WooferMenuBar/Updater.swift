import AppKit
import Sparkle
import WooferMenuBarKit

/// Updates the app with Sparkle, from the appcast each GitHub release
/// carries: once a day, unless that is turned off in Settings' General
/// tab, and on Check for Updates….
///
/// woofer, which launchd runs from the same bundle, ends as the app quits
/// for an update (`wooferEnd` says why, and when), and the new app starts
/// the new one as it opens (`Autostart`). Info.plist turns off installing
/// updates unasked for the same reason: with one waiting, woofer ending for
/// any other would have the installer quit the app.
final class Updater: NSObject, SPUUpdaterDelegate {
    private var controller: SPUStandardUpdaterController?
    /// Whether the app quits next to be replaced.
    private var relaunching = false

    /// Nil when the app does not update itself, as `updatesItself` has it.
    init?(installed: Bool) {
        guard updatesItself(installed: installed, arguments: CommandLine.arguments, info: Bundle.main.infoDictionary ?? [:]) else {
            log("not looking for updates")
            return nil
        }
        super.init()
        controller = SPUStandardUpdaterController(startingUpdater: true, updaterDelegate: self, userDriverDelegate: nil)
    }

    /// Whether Check for Updates… does anything now: not while an update
    /// downloads.
    var canCheck: Bool { controller?.updater.canCheckForUpdates ?? false }

    /// Whether it looks for updates once a day.
    var checksDaily: Bool {
        get { controller?.updater.automaticallyChecksForUpdates ?? false }
        set { controller?.updater.automaticallyChecksForUpdates = newValue }
    }

    func check() {
        controller?.checkForUpdates(nil)
    }

    func updaterWillRelaunchApplication(_ updater: SPUUpdater) {
        relaunching = true
    }

    /// As the app quits: for an update, has woofer end too. It ends
    /// cleanly on a SIGTERM, so launchd leaves it down.
    func quitting() {
        guard relaunching else { return }
        let running = NSRunningApplication.runningApplications(withBundleIdentifier: Bundle.main.bundleIdentifier ?? "")
            .filter { $0.bundleURL?.standardizedFileURL == Bundle.main.bundleURL.standardizedFileURL }
            .map(\.processIdentifier)
            .filter { $0 > 0 }
        switch wooferEnd(running: running, app: getpid()) {
        case .beforeApp(let woofer):
            log("quitting for an update, once woofer has ended")
            woofer.forEach { kill($0, SIGTERM) }
            // As long as `woofer stop` waits.
            let deadline = Date(timeIntervalSinceNow: 20)
            while woofer.contains(where: { kill($0, 0) == 0 }), Date() < deadline {
                usleep(10_000)
            }
        case .afterApp(let woofer):
            log("quitting for an update, and woofer after")
            let shell = Process()
            shell.executableURL = URL(fileURLWithPath: "/bin/sh")
            shell.arguments = ["-c", "app=$1; shift; while kill -0 $app 2>/dev/null; do sleep 0.1; done; kill -TERM \"$@\"", "sh"]
                + ([getpid()] + woofer).map(String.init)
            do {
                try shell.run()
            } catch {
                log("could not have woofer end: \(error.localizedDescription)")
            }
        case nil:
            log("quitting for an update")
        }
    }
}
