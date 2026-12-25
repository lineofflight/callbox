/// The Settings window's tabs, named for the two sides of the
/// conversation: what your agents sound like, and how you talk to them.
public enum SettingsTab: String, CaseIterable {
    case general, agents, you, about

    /// Its name on the tab bar.
    public var title: String {
        switch self {
        case .general: "General"
        case .agents: "Agents"
        case .you: "You"
        case .about: "About"
        }
    }

    /// Its icon on the tab bar, an SF Symbol.
    public var symbol: String {
        switch self {
        case .general: "gearshape"
        case .agents: "sparkles"
        case .you: "person.crop.circle"
        case .about: "info.circle"
        }
    }
}

/// The tab a flag opens the window on, for a look from a build
/// directory: `--settings` on General, `--agents`, `--you` and `--about`
/// on theirs; nil without one.
public func settingsTab(arguments: [String]) -> SettingsTab? {
    if arguments.contains("--settings") {
        return .general
    }
    return SettingsTab.allCases.first { arguments.contains("--\($0.rawValue)") }
}
