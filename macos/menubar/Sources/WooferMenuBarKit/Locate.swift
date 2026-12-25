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

/// Whether the app runs `woofer start` as it starts: installed, opened
/// with none of the flags that only do or show one thing, and when the
/// first status check finds woofer not running. That check alone
/// decides, so `woofer stop` afterwards stays stopped.
public struct Autostart {
    private var armed: Bool

    public init(installed: Bool, arguments: [String]) {
        armed = installed && !arguments.contains(where: soleFlags.contains)
    }

    /// Told each status read, nil when `woofer status` did not answer:
    /// true at most once, and only for the first.
    public mutating func starts(status: Status?) -> Bool {
        defer { armed = false }
        return armed && status?.running == false
    }
}
