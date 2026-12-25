import Foundation

/// Where `woofer` may be, in the order tried: beside this app's
/// executable, in the Woofer.app they share, then in the Woofer.app in
/// /Applications and ~/Applications, then the command `install.sh` links
/// and Homebrew's.
public func wooferCandidates(executableDirectory: String, home: String) -> [String] {
    let inBundle = "Woofer.app/Contents/MacOS/woofer"
    return [
        "\(executableDirectory)/woofer",
        "/Applications/\(inBundle)",
        "\(home)/Applications/\(inBundle)",
        "\(home)/.local/bin/woofer",
        "/opt/homebrew/bin/woofer",
    ]
}

/// The first candidate `exists` says is there.
public func locateWoofer(executableDirectory: String, home: String, exists: (String) -> Bool) -> String? {
    wooferCandidates(executableDirectory: executableDirectory, home: home).first(where: exists)
}

/// The app named `name`, for its icon, in the first of the Applications
/// folders `exists` says has it: the Mac's, yours, then the system's.
public func locateApp(_ name: String, home: String, exists: (String) -> Bool) -> String? {
    ["/Applications", "\(home)/Applications", "/Applications/Utilities", "/System/Applications", "/System/Applications/Utilities"]
        .map { "\($0)/\(name).app" }
        .first(where: exists)
}

/// Whether the app at `bundlePath` is installed, in /Applications or
/// ~/Applications: only then does it start at login, so a run from a
/// build directory changes nothing.
public func installedInApplications(_ bundlePath: String, home: String) -> Bool {
    ["/Applications/", "\(home)/Applications/"].contains { bundlePath.hasPrefix($0) }
}

/// Whether the app registers itself to start at login as it starts: the
/// first time it runs installed, unless it already is, and never again
/// once `offered`, so Launch at login turned off stays off.
public func registersAtLogin(installed: Bool, offered: Bool, registered: Bool) -> Bool {
    installed && !offered && !registered
}

/// The flags that only do or show one thing, rather than open the app.
let soleFlags = ["--icon", "--icon-demo", "--hud-preview", "--hud-notice", "--unregister", extractVocabularyFlag]

/// What the app does about woofer as it starts: installed, opened with
/// none of `soleFlags`, it runs `woofer start` when the first status
/// check finds woofer not running, and starts it again when that finds
/// one older than the app, left running as the app was updated under it.
/// That check alone decides, so `woofer stop` afterwards stays stopped.
public struct Autostart {
    public enum Action {
        case start, restart
    }

    private var armed: Bool
    private let version: String?

    /// `version` is the app's own.
    public init(installed: Bool, arguments: [String], version: String?) {
        armed = installed && !arguments.contains(where: soleFlags.contains)
        self.version = version
    }

    /// Told each status read, nil when `woofer status` did not answer:
    /// what to do, at most once, and only for the first. A newer woofer is
    /// left alone: another install's app would only restart it back.
    public mutating func action(status: Status?) -> Action? {
        defer { armed = false }
        guard armed, let status else { return nil }
        guard status.running else { return .start }
        guard let version, let running = status.version else { return nil }
        return running.compare(version, options: .numeric) == .orderedAscending ? .restart : nil
    }
}
