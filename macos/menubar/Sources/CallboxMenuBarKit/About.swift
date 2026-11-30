import Foundation

/// What the About tab says: the version, what callbox is, and where to read
/// more, as Tailscale's does: whose work callbox uses is acknowledged on the
/// project's site, in THIRD_PARTY_NOTICES.md, not in the window.
public struct About {
    /// "Version 0.1.0", from the bundle's Info.plist; nil without one.
    public let version: String?
    public let links: [AboutLink]

    /// The tagline.
    public static let summary = "Voice in, voice out for agents. All runs locally."

    static let project = URL(string: "https://github.com/lineofflight/callbox")!

    /// Where Report an Issue… goes: a new issue on GitHub.
    public static let reportIssue = project.appendingPathComponent("issues/new")

    /// The footer: whose Callbox is.
    public static let footer = "© 2026 Line of Flight B.V."

    /// `info` is the bundle's Info.plist.
    public init(info: [String: Any]) {
        version = (info["CFBundleShortVersionString"] as? String).map { "Version \($0)" }
        links = [
            AboutLink(title: "Source Code", url: About.project),
            AboutLink(title: "Acknowledgements", url: About.project.appendingPathComponent("blob/main/THIRD_PARTY_NOTICES.md")),
            AboutLink(title: "GPLv3 License", url: About.project.appendingPathComponent("blob/main/LICENSE")),
        ]
    }
}

/// A page on the project's site.
public struct AboutLink: Identifiable {
    public let title: String
    public let url: URL
    public var id: String { title }
}
