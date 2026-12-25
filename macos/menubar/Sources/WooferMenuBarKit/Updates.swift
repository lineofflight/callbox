import Foundation

/// Whether the app updates itself: installed, so a run from a build
/// directory never replaces itself, opened with none of `soleFlags`,
/// and with a key in `info`, its Info.plist, to check an update against.
/// Sparkle shows an alert when started with one it cannot read, so the key
/// must be 32 bytes in base64, as an Ed25519 public key is.
public func updatesItself(installed: Bool, arguments: [String], info: [String: Any]) -> Bool {
    guard installed, !arguments.contains(where: soleFlags.contains) else { return false }
    return (info["SUPublicEDKey"] as? String).flatMap { Data(base64Encoded: $0) }?.count == 32
}

/// When woofer ends as the app quits to be replaced, and which processes
/// of its that is.
public enum WooferEnd: Equatable {
    case beforeApp([Int32])
    case afterApp([Int32])
}

/// Sparkle's installer replaces the app once one running process of its
/// bundle has quit, the first macOS lists, then opens the new app. macOS
/// counts woofer, run by launchd from the same bundle, as one. Whichever
/// the installer waits for must quit last: the new app would find the old
/// woofer still ending, or the old app, still quitting, be brought forward
/// in place of the new. `running` is those processes in
/// macOS's order, `app` this one; nil when no woofer is among them.
public func wooferEnd(running: [Int32], app: Int32) -> WooferEnd? {
    let woofer = running.filter { $0 != app }
    guard !woofer.isEmpty else { return nil }
    return running.first == app ? .beforeApp(woofer) : .afterApp(woofer)
}
