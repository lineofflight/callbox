import Foundation

/// Where `voice` may be, in the order tried: the Voice.app beside this
/// app, then the ones in /Applications and ~/Applications, then the
/// command `install.sh` links and Homebrew's.
public func voiceCandidates(appDirectory: String, home: String) -> [String] {
    let inBundle = "Voice.app/Contents/MacOS/voice"
    return [
        "\(appDirectory)/\(inBundle)",
        "/Applications/\(inBundle)",
        "\(home)/Applications/\(inBundle)",
        "\(home)/.local/bin/voice",
        "/opt/homebrew/bin/voice",
    ]
}

/// The first candidate `exists` says is there.
public func locateVoice(appDirectory: String, home: String, exists: (String) -> Bool) -> String? {
    voiceCandidates(appDirectory: appDirectory, home: home).first(where: exists)
}

/// Whether the app at `bundlePath` is installed, in /Applications or
/// ~/Applications: only then does it register itself to start at login,
/// so a run from a build directory changes nothing.
public func installedInApplications(_ bundlePath: String, home: String) -> Bool {
    ["/Applications/", "\(home)/Applications/"].contains { bundlePath.hasPrefix($0) }
}
