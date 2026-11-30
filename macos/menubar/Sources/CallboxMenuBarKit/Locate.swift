import Foundation

/// Where `callbox` may be, in the order tried: the Callbox.app beside this
/// app, then the ones in /Applications and ~/Applications, then the
/// command `install.sh` links and Homebrew's.
public func callboxCandidates(appDirectory: String, home: String) -> [String] {
    let inBundle = "Callbox.app/Contents/MacOS/callbox"
    return [
        "\(appDirectory)/\(inBundle)",
        "/Applications/\(inBundle)",
        "\(home)/Applications/\(inBundle)",
        "\(home)/.local/bin/callbox",
        "/opt/homebrew/bin/callbox",
    ]
}

/// The first candidate `exists` says is there.
public func locateCallbox(appDirectory: String, home: String, exists: (String) -> Bool) -> String? {
    callboxCandidates(appDirectory: appDirectory, home: home).first(where: exists)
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
