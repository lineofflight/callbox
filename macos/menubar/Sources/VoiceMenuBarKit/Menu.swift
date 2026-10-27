import Foundation

/// One line of the dropdown, as the app draws it.
public enum MenuEntry: Equatable {
    /// A dictation; clicking it copies it, as `voice copy <number>`.
    case dictation(number: Int, label: String)
    case separator
    /// A line that says something and does nothing.
    case disabled(String)
    /// The Mute submenu.
    case mute(choices: [MuteChoice], enabled: Bool)
    case unmute
    /// Turn listen on, or off.
    case listen(turnOn: Bool, enabled: Bool)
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

/// What the dropdown shows for `status`, nil when `voice status` did not
/// answer, and `history`: the dictations, newest first; `pending`, what
/// an action still running is doing, such as `turning listen on…`; then
/// mute or unmute and listen's switch, disabled when voice is not
/// running, then Settings and Quit. The icon never changes; the menu
/// says the rest.
public func menuEntries(
    status: Status?, history: [Dictation], untilTime: String?, pending: String? = nil
) -> [MenuEntry] {
    var entries: [MenuEntry] = history.map { .dictation(number: $0.number, label: menuLabel($0.text)) }
    if !history.isEmpty {
        entries.append(.separator)
    }
    if let pending {
        entries.append(.disabled(pending))
    }
    let running = status?.running ?? false
    if !running {
        entries.append(.disabled("voice is not running"))
    }
    if running, status?.muted == true {
        entries.append(.unmute)
    } else {
        entries.append(.mute(choices: MuteChoice.choices(untilTime: untilTime), enabled: running))
    }
    let listenOn = running && (status?.listen.isOn ?? false)
    entries.append(.listen(turnOn: !listenOn, enabled: running))
    entries.append(contentsOf: [.separator, .settings, .quit])
    return entries
}
