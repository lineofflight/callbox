import Foundation

/// What the About tab says: the version, what voice is, where to read
/// more, and whose work you hear and see.
public struct About {
    /// "Version 0.1.0", from the bundle's Info.plist; nil without one.
    public let version: String?
    public let links: [AboutLink]

    /// In the README's words.
    public static let summary = "Talk with your agents: say lets them speak, and listen lets you speak to them. Both run on this Mac, and nothing said either way leaves it."

    /// What speaks, what hears and the icon, as THIRD_PARTY_NOTICES.md
    /// credits them; it lists the rest.
    public static let credits = [
        Credit(part: "Speech", markdown: "Kyutai's [Pocket TTS](https://huggingface.co/kyutai/pocket-tts-without-voice-cloning), under CC BY 4.0"),
        Credit(part: "Dictation", markdown: "NVIDIA's [Parakeet Unified](https://huggingface.co/nvidia/parakeet-unified-en-0.6b), under the NVIDIA Open Model License, and [Parakeet TDT v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3), under CC BY 4.0"),
        Credit(part: "App icon", markdown: "Made from [“Shure mikrofon 55S.jpg”](https://commons.wikimedia.org/wiki/File:Shure_mikrofon_55S.jpg) by Holger Ellgaard, under [CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/)"),
    ]

    static let project = URL(string: "https://github.com/lineofflight/voice")!

    /// `info` is the bundle's Info.plist and `resources` its Resources
    /// directory, if it has one. The license and the notices are the
    /// copies in it, which `exists` says are there, else the project's:
    /// only a release writes the notices into the bundle.
    public init(info: [String: Any], resources: URL?, exists: (String) -> Bool) {
        version = (info["CFBundleShortVersionString"] as? String).map { "Version \($0)" }
        func file(_ name: String) -> URL {
            if let bundled = resources?.appendingPathComponent(name), exists(bundled.path) {
                return bundled
            }
            return About.project.appendingPathComponent("blob/main/\(name)")
        }
        links = [
            AboutLink(title: "Project Page", url: About.project),
            AboutLink(title: "MIT License", url: file("LICENSE")),
            AboutLink(title: "Third-Party Notices", url: file("THIRD_PARTY_NOTICES.md")),
        ]
    }
}

/// A page, or a file the bundle carries.
public struct AboutLink: Identifiable {
    public let title: String
    public let url: URL
    public var id: String { title }
}

/// Whose work one part is, and under which license, with links.
public struct Credit: Identifiable {
    public let part: String
    let markdown: String
    public var id: String { part }

    public var text: AttributedString {
        (try? AttributedString(markdown: markdown)) ?? AttributedString(markdown)
    }
}
