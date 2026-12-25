import Foundation

/// One line of the dropdown, as the app draws it.
public enum MenuEntry: Equatable {
    /// Live Mode, a title over a line saying how it is, beside a switch
    /// that runs `woofer live on` or `off`.
    case live(LiveSwitch)
    /// What dictation waits for; clicking it opens Settings' You tab, where
    /// it is granted.
    case permissions(title: String)
    /// A dictation; clicking it copies it, as `woofer history copy <number>`.
    case dictation(number: Int, label: String)
    /// Forget every dictation kept, as `woofer history clear`.
    case deleteHistory
    case separator
    /// A line that says something and does nothing.
    case disabled(String)
    /// The Mute submenu.
    case mute(items: [MuteItem], enabled: Bool)
    case unmute
    case settings
    /// Check for Updates…, which Sparkle answers.
    case checkForUpdates(enabled: Bool)
    case quit
}

/// One way to mute for a while: its title, and what `woofer mute` takes
/// for it.
public struct MuteChoice: Equatable {
    public let title: String
    public let argument: String

    public init(title: String, argument: String) {
        self.title = title
        self.argument = argument
    }

    /// What the submenu offers before any mute is remembered: until
    /// morning only from 18:00 to 05:00, when that is a night away.
    static func usual(now: Date, calendar: Calendar) -> [MuteChoice] {
        var choices = [
            MuteChoice(title: "5 minutes", argument: "5m"),
            MuteChoice(title: "1 hour", argument: "1h"),
        ]
        let hour = calendar.component(.hour, from: now)
        if hour >= 18 || hour < 5 {
            choices.append(MuteChoice(title: "Until morning", argument: "08:00"))
        }
        return choices
    }
}

/// One line of the Mute submenu.
public enum MuteItem: Equatable {
    case choice(MuteChoice)
    /// Until…, which asks for a time.
    case untilTime
    case separator
    case untilUnmuted
}

/// The Mute submenu: the last mutes asked for, `recent`, newest first,
/// then the usual ones, each once, 5 in all; Until…; and, under a
/// separator, Until unmuted.
public func muteItems(recent: [MuteChoice], now: Date = Date(), calendar: Calendar = .current) -> [MuteItem] {
    var choices: [MuteChoice] = []
    for choice in recent + MuteChoice.usual(now: now, calendar: calendar) where !choices.contains(where: { $0.argument == choice.argument }) {
        choices.append(choice)
    }
    return choices.prefix(5).map(MuteItem.choice) + [.untilTime, .separator, .untilUnmuted]
}

/// What the You tab's Dictation switch shows: whether it is on, whether
/// it can be flipped, and a line under it when there is more to say.
/// The rest of the tab is grayed out while it is off.
public struct DictationSwitch: Equatable {
    public let on: Bool
    public let enabled: Bool
    public let note: String?

    public init(on: Bool, enabled: Bool, note: String?) {
        self.on = on
        self.enabled = enabled
        self.note = note
    }
}

/// The switch for `status`, nil when `woofer status` did not answer, while
/// `turning` it on or off, or nil when nothing is: on while dictation is on
/// or on its way, held while `woofer dictation on` or `off` runs. What
/// dictation waits for is left to the Permissions under it, when they say.
public func dictationSwitch(status: Status?, turning: Bool?) -> DictationSwitch {
    guard let status, status.running else {
        return DictationSwitch(on: false, enabled: false, note: "Woofer is not running.")
    }
    if let turning {
        return DictationSwitch(on: turning, enabled: false, note: turning ? "Turning on…" : "Turning off…")
    }
    let note: String? = switch status.dictation {
    case .starting: "Starting…"
    case .waiting: waitingNote(status.grants)
    case .failed: "It could not start; woofer status says why."
    case .on, .off: nil
    }
    return DictationSwitch(on: status.dictation.isOn, enabled: true, note: note)
}

/// Why dictation waits, when the Permissions do not say: the grants not
/// known, or all there, which the daemon cannot see until it starts again.
private func waitingNote(_ grants: Grants?) -> String? {
    guard let grants else { return "Waiting for macOS's permission." }
    return grants.missing ? nil : "Start Woofer again to use its new permissions."
}

/// The Live Mode switch at the top of the dropdown: whether it is on,
/// whether it can be flipped, and the line under its title, which says
/// why when dictation is what holds it.
public struct LiveSwitch: Equatable {
    public let on: Bool
    public let enabled: Bool
    public let subtitle: String

    public init(on: Bool, enabled: Bool, subtitle: String) {
        self.on = on
        self.enabled = enabled
        self.subtitle = subtitle
    }
}

/// The switch for `status`, nil when `woofer status` did not answer, while
/// `turning` it on or off, or nil when nothing is: on while dictation is
/// in live mode, held while `woofer live on` or `off` runs, and flipped
/// only while dictation is on. Woofer not running or not answering is
/// said once, further down the dropdown, not here.
public func liveSwitch(status: Status?, turning: Bool?) -> LiveSwitch {
    guard let status, status.running else {
        return LiveSwitch(on: false, enabled: false, subtitle: "Off")
    }
    if let turning {
        return LiveSwitch(on: turning, enabled: false, subtitle: turning ? "Turning on…" : "Turning off…")
    }
    switch status.dictation {
    case .on:
        return LiveSwitch(on: status.live, enabled: true, subtitle: status.live ? "Listening" : "Off")
    case .starting:
        return LiveSwitch(on: false, enabled: false, subtitle: "Dictation is starting")
    case .waiting:
        return LiveSwitch(on: false, enabled: false, subtitle: "Needs permissions")
    case .off, .failed:
        return LiveSwitch(on: false, enabled: false, subtitle: "Dictation is off")
    }
}

/// What the dropdown shows for `status`, nil when `woofer status` did not
/// answer, and `history`: Live Mode's switch, held while `turningLive` it
/// on or off; what to grant, while dictation waits for it, named as
/// `macOS27` does or as before; a line saying what clicking one does, the
/// dictations, newest first, and Delete All History; `pending`, what an
/// action still running is doing, such as `muting agents…`; then mute or unmute, under
/// a line saying it is muted, and until when, disabled, under a line
/// saying why, when woofer is not running or `woofer status` did not
/// answer, then Settings, Check for Updates…, disabled unless the app
/// can now, `updates`, and Quit. Dictation's switch is on Settings' You
/// tab.
public func menuEntries(status: Status?, history: [Dictation], pending: String? = nil, turningLive: Bool? = nil, updates: Bool = false, macOS27: Bool = false, now: Date = Date(), calendar: Calendar = .current) -> [MenuEntry] {
    var entries: [MenuEntry] = [.live(liveSwitch(status: status, turning: turningLive)), .separator]
    if let status, status.dictation == .waiting {
        entries.append(contentsOf: [.permissions(title: permissionsTitle(status.grants, macOS27: macOS27)), .separator])
    }
    if !history.isEmpty {
        entries.append(contentsOf: [.disabled("Add to clipboard"), .separator])
        entries.append(contentsOf: history.map { .dictation(number: $0.number, label: menuLabel($0.text)) })
        entries.append(contentsOf: [.separator, .deleteHistory, .separator])
    }
    if let pending {
        entries.append(.disabled(pending))
    }
    let running = status?.running ?? false
    if !running {
        entries.append(.disabled(status == nil ? "Can't reach Woofer" : "Woofer is not running"))
    }
    if running, status?.muted == true {
        if let until = status?.quietUntil {
            entries.append(.disabled("Quiet hours until \(until)"))
        } else if let until = status?.mutedUntil {
            entries.append(.disabled("Muted until \(until)"))
        } else {
            entries.append(.disabled("Muted"))
        }
        entries.append(.unmute)
    } else {
        entries.append(.mute(items: muteItems(recent: status?.recentMutes ?? [], now: now, calendar: calendar), enabled: running))
    }
    entries.append(contentsOf: [.separator, .settings, .checkForUpdates(enabled: updates), .quit])
    return entries
}

/// Whether the dropdown went from `before` to `after` in Live Mode's line
/// alone, which is then drawn again in place, so its switch slides, and
/// the open menu is left as it is.
public func onlyLiveChanged(_ before: [MenuEntry], _ after: [MenuEntry]) -> Bool {
    guard before != after, before.count == after.count else { return false }
    return zip(before, after).allSatisfy { was, now in
        switch (was, now) {
        case (.live, .live): true
        default: was == now
        }
    }
}

/// The status once `woofer live` has answered the switch flipped `live`:
/// turned so, unless it `failed`, so the switch is free again at once,
/// not after the next read of the status.
public func answered(_ status: Status?, live: Bool, failed: Bool) -> Status? {
    failed ? status : status?.with(live: live)
}
