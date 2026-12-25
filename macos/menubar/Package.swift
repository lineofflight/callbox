// swift-tools-version: 5.9
// The menu bar: a small app that runs `woofer` commands. Two targets:
// WooferMenuBarKit, the logic with no AppKit in it, which `swift test`
// checks, and WooferMenuBar, the app, which scripts/bundle.sh makes
// Woofer.app's executable, beside woofer.
import PackageDescription

let package = Package(
    name: "WooferMenuBar",
    platforms: [.macOS(.v14)],
    targets: [
        .target(name: "WooferMenuBarKit"),
        .executableTarget(
            name: "WooferMenuBar",
            dependencies: ["WooferMenuBarKit"]
        ),
        .testTarget(
            name: "WooferMenuBarKitTests",
            dependencies: ["WooferMenuBarKit"]
        ),
    ]
)
