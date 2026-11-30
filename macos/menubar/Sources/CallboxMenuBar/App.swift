import SwiftUI

/// The menu bar: an item in the menu bar, its dropdown, and a Settings
/// window. The item and the dropdown are AppKit's, made by `AppDelegate`,
/// so the dropdown can refresh as it opens; the window is SwiftUI's
/// `Settings` scene, so it gets the system's own tabs.
@main
struct CallboxMenuBarApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

    var body: some Scene {
        Settings {
            SettingsView(model: delegate.settings)
        }
        .windowResizability(.contentSize)
    }
}
