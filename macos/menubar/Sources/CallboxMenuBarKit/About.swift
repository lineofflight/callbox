import Foundation

/// What the About tab says: the version, what callbox is, and where to read
/// more, as Tailscale's does: whose work callbox uses is acknowledged on the
/// project's site, in THIRD_PARTY_NOTICES.md, not in the window.
public struct About {
    /// "Version 0.1.0", from the bundle's Info.plist; nil without one.
    public let version: String?
    public let links: [AboutLink]

    /// The tagline, as the README opens.
    public static let summary = "Voice in, voice out, for your agents. It all runs on this computer."

    /// The models that speak and hear, named here rather than in the
    /// settings.
    public static let models = "Speech by Kyutai's Pocket TTS, dictation by NVIDIA's Parakeet."

    static let project = URL(string: "https://github.com/lineofflight/callbox")!

    /// Where Report an Issue… goes: a new issue on GitHub.
    public static let reportIssue = project.appendingPathComponent("issues/new")

    /// The footer: whose Callbox is, and its license, linked where it is
    /// named.
    public static let footer = (try? AttributedString(
        markdown: "© 2026 Line of Flight B.V. · [MIT License](\(project.appendingPathComponent("blob/main/LICENSE")))",
        options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    )) ?? AttributedString("© 2026 Line of Flight B.V.")

    /// `info` is the bundle's Info.plist.
    public init(info: [String: Any]) {
        version = (info["CFBundleShortVersionString"] as? String).map { "Version \($0)" }
        links = [
            AboutLink(title: "Source Code", url: About.project),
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
