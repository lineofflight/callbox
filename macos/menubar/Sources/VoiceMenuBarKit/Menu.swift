import Foundation

/// One line of the dropdown, as the app draws it.
public enum MenuEntry: Equatable {
    /// A dictation; clicking it copies it, as `voice copy <number>`.
    case dictation(number: Int, label: String)
    /// Forget every dictation kept, as `voice history --clear`.
    case deleteHistory
    case separator
    /// A line that says something and does nothing.
    case disabled(String)
    /// The Mute submenu.
    case mute(choices: [MuteChoice], enabled: Bool)
    case unmute
    case settings
    case quit
}

/// One way to mute: its title, and what `voice mute` takes for it, none
/// for a mute that lasts until unmuted.
public struct MuteChoice: Equatable {
    public let title: String
    public let argument: String?

    public init(title: String, argument: String?) {
        self.title = title
        self.argument = argument
    }

    /// The spans, then until unmuted.
    public static let plain = choices(untilTime: nil)

    /// The spans, until `untilTime` when there is one, then until
    /// unmuted.
    public static func choices(untilTime: String?) -> [MuteChoice] {
        var choices = [
            MuteChoice(title: "30 minutes", argument: "30m"),
            MuteChoice(title: "1 hour", argument: "1h"),
        ]
        if let time = untilTime {
            choices.append(MuteChoice(title: "Until \(time)", argument: time))
        }
        choices.append(MuteChoice(title: "Until unmuted", argument: nil))
        return choices
    }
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

/// The switch for `status`, nil when `voice status` did not answer, while
/// `turning` it on or off, or nil when nothing is: on while listen is on
/// or on its way, held while `voice start listen` or `stop listen` runs.
public func dictationSwitch(status: Status?, turning: Bool?) -> DictationSwitch {
    guard let status, status.running else {
        return DictationSwitch(on: false, enabled: false, note: "Voice is not running.")
    }
    if let turning {
        return DictationSwitch(on: turning, enabled: false, note: turning ? "Turning on…" : "Turning off…")
    }
    let note: String? = switch status.listen {
    case .starting: "Starting…"
    case .waiting: "Waiting for macOS's permission; run voice start listen in a terminal to give it."
    case .failed: "It could not start; voice status says why."
    case .on, .off: nil
    }
    return DictationSwitch(on: status.listen.isOn, enabled: true, note: note)
}

/// What the dropdown shows for `status`, nil when `voice status` did not
/// answer, and `history`: a line saying what clicking one does, the
/// dictations, newest first, and Delete All History; `pending`, what
/// an action still running is doing, such as `muting agents…`; then
/// mute or unmute, disabled when voice is not running, then Settings and
/// Quit. Listen's switch is on Settings' You tab. The icon never
/// changes; the menu says the rest.
public func menuEntries(
    status: Status?, history: [Dictation], untilTime: String?, pending: String? = nil
) -> [MenuEntry] {
    var entries: [MenuEntry] = []
    if !history.isEmpty {
        entries.append(contentsOf: [.disabled("Select to add to clipboard"), .separator])
        entries.append(contentsOf: history.map { .dictation(number: $0.number, label: menuLabel($0.text)) })
        entries.append(contentsOf: [.separator, .deleteHistory, .separator])
    }
    if let pending {
        entries.append(.disabled(pending))
    }
    let running = status?.running ?? false
    if !running {
        entries.append(.disabled("Voice is not running"))
    }
    if running, status?.muted == true {
        entries.append(.unmute)
    } else {
        entries.append(.mute(choices: MuteChoice.choices(untilTime: untilTime), enabled: running))
    }
    entries.append(contentsOf: [.separator, .settings, .quit])
    return entries
}
