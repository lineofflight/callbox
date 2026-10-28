import Foundation

/// What the About tab says: the version, what voice is, and where to read
/// more, as Tailscale's does: whose work voice uses is acknowledged on the
/// project's site, in THIRD_PARTY_NOTICES.md, not in the window.
public struct About {
    /// "Version 0.1.0", from the bundle's Info.plist; nil without one.
    public let version: String?
    public let links: [AboutLink]

    /// In the README's words.
    public static let summary = "Talk with your agents: say lets them speak, and listen lets you speak to them. Both run on this Mac, and nothing said either way leaves it."

    static let project = URL(string: "https://github.com/lineofflight/voice")!

    /// Where Report an Issue… goes: a new issue on GitHub.
    public static let reportIssue = project.appendingPathComponent("issues/new")

    /// The footer: whose Voice is, and its license, linked where it is
    /// named.
    public static let footer = (try? AttributedString(
        markdown: "© 2026 Line of Flight B.V.\nVoice is open source, under the [MIT License](\(project.appendingPathComponent("blob/main/LICENSE"))).",
        options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    )) ?? AttributedString("© 2026 Line of Flight B.V.")

    /// `info` is the bundle's Info.plist.
    public init(info: [String: Any]) {
        version = (info["CFBundleShortVersionString"] as? String).map { "Version \($0)" }
        links = [
            AboutLink(title: "Project Page", url: About.project),
            AboutLink(title: "Acknowledgements", url: About.project.appendingPathComponent("blob/main/THIRD_PARTY_NOTICES.md")),
        ]
    }
}

/// A page on the project's site.
public struct AboutLink: Identifiable {
    public let title: String
    public let url: URL
    public var id: String { title }
}
