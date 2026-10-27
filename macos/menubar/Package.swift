// swift-tools-version: 5.9
// The menu bar: a small app beside Voice.app that runs `voice` commands.
// Two targets: VoiceMenuBarKit, the logic with no AppKit in it, which
// `swift test` checks, and VoiceMenuBar, the app, which scripts/bundle.sh
// wraps in "Voice Menu Bar.app".
import PackageDescription

let package = Package(
    name: "VoiceMenuBar",
    platforms: [.macOS(.v14)],
    targets: [
        .target(name: "VoiceMenuBarKit"),
        .executableTarget(
            name: "VoiceMenuBar",
            dependencies: ["VoiceMenuBarKit"]
        ),
        .testTarget(
            name: "VoiceMenuBarKitTests",
            dependencies: ["VoiceMenuBarKit"]
        ),
    ]
)
