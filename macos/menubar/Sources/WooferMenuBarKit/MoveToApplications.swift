import Foundation
import Security

/// Where to offer to move the app at `bundle` to, or nil to offer
/// nothing: Woofer.app in /Applications when that is `writable`, else in
/// ~/Applications. Offered only where a download is opened from: Downloads,
/// Desktop, a mounted disk, or anywhere at all once macOS has translocated
/// it, run it from a read-only copy, which it does only to a download.
/// `original` is where a translocated app really is, nil when unknown.
/// Never offered from a build or temporary directory or a git checkout,
/// with a flag, or once `declined`.
public func moveTarget(
    bundle: String, original: String?, home: String, arguments: [String], declined: Bool,
    exists: (String) -> Bool, writable: (String) -> Bool
) -> String? {
    let path = original ?? bundle
    guard path.hasSuffix(".app"), !declined,
          !arguments.contains(where: soleFlags.contains), settingsTab(arguments: arguments) == nil,
          !installedInApplications(path, home: home)
    else { return nil }
    // Before the temporary directories: a translocated app is in one.
    if !isTranslocated(path) {
        let places = ["\(home)/Downloads/", "\(home)/Desktop/", "/Volumes/"]
        guard isTranslocated(bundle) || places.contains(where: path.hasPrefix),
              !isForDevelopment(path, home: home, exists: exists)
        else { return nil }
    }
    return "\(writable("/Applications") ? "" : home)/Applications/Woofer.app"
}

/// The downloaded app to put in the Trash once it is copied: the
/// original of a translocated one, or nil when that is unknown or on a
/// disk that is `readOnly`, as a disk image is.
public func downloadToTrash(bundle: String, original: String?, readOnly: (String) -> Bool) -> String? {
    let path = original ?? bundle
    return isTranslocated(path) || readOnly(path) ? nil : path
}

/// Copies the app at `source` to `destination`, making its folder, and
/// takes the quarantine off the copy, so macOS does not translocate it
/// too, once `check` has not thrown: a download can be changed while the
/// app runs from it, and macOS no longer looks at one not quarantined. The copy is made beside `destination` first, so an older app there
/// goes to the `trash`, which answers where it put it, only once there is
/// one to take its place, and comes back if that fails.
public func installCopy(of source: URL, at destination: URL, check: (URL) throws -> Void, trash: (URL) throws -> URL?) throws {
    let files = FileManager.default
    let folder = destination.deletingLastPathComponent()
    try files.createDirectory(at: folder, withIntermediateDirectories: true)
    let staged = folder.appendingPathComponent(".Woofer-\(UUID().uuidString)")
    defer { try? files.removeItem(at: staged) }
    try files.copyItem(at: source, to: staged)
    try check(staged)
    unquarantine(staged)
    let older = files.fileExists(atPath: destination.path) ? try trash(destination) : nil
    do {
        try files.moveItem(at: staged, to: destination)
    } catch {
        if let older {
            try? files.moveItem(at: older, to: destination)
        }
        throw error
    }
}

/// Whether macOS runs the app from a read-only copy at a made-up path, as
/// it does a download opened where it was unpacked.
private func isTranslocated(_ path: String) -> Bool {
    path.contains("/AppTranslocation/")
}

/// Whether the app is in a temporary directory, a build directory or a
/// git checkout. Home itself does not count, nor what is above it: it may
/// be a checkout of dotfiles.
private func isForDevelopment(_ path: String, home: String, exists: (String) -> Bool) -> Bool {
    let temporary = ["/tmp/", "/private/tmp/", "/var/folders/", "/private/var/folders/"]
    if temporary.contains(where: path.hasPrefix) { return true }
    var folder = path.hasPrefix("\(home)/") ? home : ""
    for name in path.dropFirst(folder.count).split(separator: "/").dropLast() {
        folder += "/\(name)"
        if ["target", "dist", ".build"].contains(name) || exists("\(folder)/.git") { return true }
    }
    return false
}

/// Takes the quarantine off `app` and everything in it.
private func unquarantine(_ app: URL) {
    let inside = FileManager.default.enumerator(at: app, includingPropertiesForKeys: nil)?.compactMap { $0 as? URL } ?? []
    for url in [app] + inside {
        removexattr(url.path, "com.apple.quarantine", XATTR_NOFOLLOW)
    }
}

/// Throws unless the app at `app` is whole, as it was signed, every
/// architecture and the code inside it too, and meets `requirement`.
public func checkSignature(of app: URL, meets requirement: SecRequirement) throws {
    var code: SecStaticCode?
    try succeed(SecStaticCodeCreateWithPath(app as CFURL, [], &code))
    guard let code else { return try succeed(errSecInternalError) }
    let flags = SecCSFlags(rawValue: kSecCSCheckAllArchitectures | kSecCSCheckNestedCode | kSecCSStrictValidate)
    try succeed(SecStaticCodeCheckValidity(code, flags, requirement))
}

/// What a copy of this app must meet to be signed as it is; throws when
/// its file is no longer the one that runs.
public func ownRequirement() throws -> SecRequirement {
    var running: SecCode?
    try succeed(SecCodeCopySelf([], &running))
    var onDisk: SecStaticCode?
    var requirement: SecRequirement?
    if let running {
        try succeed(SecCodeCheckValidity(running, [], nil))
        try succeed(SecCodeCopyStaticCode(running, [], &onDisk))
    }
    if let onDisk {
        try succeed(SecCodeCopyDesignatedRequirement(onDisk, [], &requirement))
    }
    guard let requirement else { throw NSError(domain: NSOSStatusErrorDomain, code: Int(errSecInternalError)) }
    return requirement
}

private func succeed(_ status: OSStatus) throws {
    if status != errSecSuccess {
        throw NSError(domain: NSOSStatusErrorDomain, code: Int(status))
    }
}
