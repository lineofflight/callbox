import Foundation

/// The Microphone's grant, as the daemon words it in `woofer status
/// --json`.
public enum MicrophoneGrant: String, Equatable {
    case granted
    /// macOS has not asked yet: the first ask shows its dialog.
    case notAsked = "not-asked"
    /// Refused: only System Settings turns it on now.
    case denied
    /// Kept from this user, as by a profile: dictation cannot run.
    case restricted
}

/// What macOS has granted the daemon, which dictation needs both of.
public struct Grants: Equatable {
    public let accessibility: Bool
    public let microphone: MicrophoneGrant

    public init(accessibility: Bool, microphone: MicrophoneGrant) {
        self.accessibility = accessibility
        self.microphone = microphone
    }

    var missing: Bool { !accessibility || microphone != .granted }
}

/// A permission dictation needs, by the name `woofer grant` takes.
public enum Permission: String, Equatable {
    case microphone, accessibility

    /// As System Settings names it: Accessibility anew since `macOS27`.
    public func title(macOS27: Bool) -> String {
        switch self {
        case .microphone: "Microphone"
        case .accessibility: macOS27 ? "Device Control & Data Access" : "Accessibility"
        }
    }

    /// Its pane in System Settings' Privacy & Security, whose address is
    /// the same whatever macOS names it.
    var pane: URL? {
        let anchor = switch self {
        case .microphone: "Privacy_Microphone"
        case .accessibility: "Privacy_Accessibility"
        }
        return URL(string: "x-apple.systempreferences:com.apple.preference.security?\(anchor)")
    }
}

/// The help under You's Permissions: what each is for.
public func permissionsHelp(macOS27: Bool) -> String {
    "The Microphone to hear you, \(Permission.accessibility.title(macOS27: macOS27)) to watch the key and type."
}

/// The dropdown's line while dictation waits for `grants`, nil when not
/// known: the one missing by name. With none missing the daemon has yet to
/// see them, and You says what to do.
func permissionsTitle(_ grants: Grants?, macOS27: Bool) -> String {
    guard let grants else { return "Grant dictation permissions…" }
    switch (grants.microphone == .granted, grants.accessibility) {
    case (false, false): return "Grant dictation permissions…"
    case (false, true): return "Grant Microphone permission…"
    case (true, false):
        let title = Permission.accessibility.title(macOS27: macOS27)
        return macOS27 ? "Grant \(title)…" : "Grant \(title) permission…"
    case (true, true): return "Check dictation permissions…"
    }
}

/// What gives a permission that is missing.
public struct PermissionButton: Equatable {
    public let title: String
    /// What macOS is asked for, showing its prompt, if anything.
    public let asks: Permission?
    /// The pane of System Settings it then opens, if any.
    public let opens: URL?
}

/// One line of You's Permissions: how it is, in `words`, and the button
/// that gives it when it is missing, unless nothing can.
public struct PermissionRow: Equatable, Identifiable {
    public let permission: Permission
    public let granted: Bool
    public let words: String
    public let button: PermissionButton?

    public var id: Permission { permission }

    init(permission: Permission, granted: Bool, words: String, button: PermissionButton?) {
        self.permission = permission
        self.granted = granted
        self.words = words
        self.button = button
    }

    init(granted permission: Permission) {
        self.init(permission: permission, granted: true, words: "Granted", button: nil)
    }

    init(missing permission: Permission, _ button: PermissionButton) {
        self.init(permission: permission, granted: false, words: "Not granted", button: button)
    }
}

/// You's Permissions, both of them, so what is done shows beside what is
/// left: while dictation waits, or is on or starting with one missing;
/// else none.
public func permissionRows(status: Status?) -> [PermissionRow] {
    guard let status, let grants = status.grants, status.dictation.isOn,
          status.dictation == .waiting || grants.missing else { return [] }
    let microphone = switch grants.microphone {
    case .granted:
        PermissionRow(granted: .microphone)
    case .notAsked:
        PermissionRow(missing: .microphone, PermissionButton(title: "Allow", asks: .microphone, opens: nil))
    case .denied:
        PermissionRow(missing: .microphone, PermissionButton(title: "Open Settings", asks: nil, opens: Permission.microphone.pane))
    case .restricted:
        PermissionRow(permission: .microphone, granted: false, words: "Restricted on this Mac", button: nil)
    }
    // Asked for too, as macOS then lists Woofer in the pane.
    let accessibility = grants.accessibility
        ? PermissionRow(granted: .accessibility)
        : PermissionRow(missing: .accessibility, PermissionButton(title: "Open Settings", asks: .accessibility, opens: Permission.accessibility.pane))
    return [microphone, accessibility]
}

/// Why turning dictation on or off `failed`, but for its waiting for a
/// grant, which the rows show for the `status` it ended in.
public func dictationError(_ failed: String?, status: Status?) -> String? {
    status?.dictation == .waiting && !permissionRows(status: status).isEmpty ? nil : failed
}
