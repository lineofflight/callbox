import Foundation

/// Where `callbox` may be, in the order tried: beside this app's
/// executable, in the Callbox.app they share, then in the Callbox.app in
/// /Applications and ~/Applications, then the command `install.sh` links
/// and Homebrew's.
public func callboxCandidates(executableDirectory: String, home: String) -> [String] {
    let inBundle = "Callbox.app/Contents/MacOS/callbox"
    return [
        "\(executableDirectory)/callbox",
        "/Applications/\(inBundle)",
        "\(home)/Applications/\(inBundle)",
        "\(home)/.local/bin/callbox",
        "/opt/homebrew/bin/callbox",
    ]
}

/// The first candidate `exists` says is there.
public func locateCallbox(executableDirectory: String, home: String, exists: (String) -> Bool) -> String? {
    callboxCandidates(executableDirectory: executableDirectory, home: home).first(where: exists)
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

/// Whether the app runs `callbox start` as it starts: installed, opened
/// with none of the flags that only do or show one thing, and when the
/// first status check finds callbox not running. That check alone
/// decides, so `callbox stop` afterwards stays stopped.
public struct Autostart {
    private var armed: Bool

    public init(installed: Bool, arguments: [String]) {
        let flags = ["--icon", "--icon-demo", "--hud-preview", "--hud-notice", "--unregister", extractVocabularyFlag]
        armed = installed && !arguments.contains(where: flags.contains)
    }

    /// Told each status read, nil when `callbox status` did not answer:
    /// true at most once, and only for the first.
    public mutating func starts(status: Status?) -> Bool {
        defer { armed = false }
        return armed && status?.running == false
    }
}
