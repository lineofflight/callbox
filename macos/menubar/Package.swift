// swift-tools-version: 5.9
// The menu bar: a small app that runs `callbox` commands. Two targets:
// CallboxMenuBarKit, the logic with no AppKit in it, which `swift test`
// checks, and CallboxMenuBar, the app, which scripts/bundle.sh makes
// Callbox.app's executable, beside callbox.
import PackageDescription

let package = Package(
    name: "CallboxMenuBar",
    platforms: [.macOS(.v14)],
    targets: [
        .target(name: "CallboxMenuBarKit"),
        .executableTarget(
            name: "CallboxMenuBar",
            dependencies: ["CallboxMenuBarKit"]
        ),
        .testTarget(
            name: "CallboxMenuBarKitTests",
            dependencies: ["CallboxMenuBarKit"]
        ),
    ]
)
