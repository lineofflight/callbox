import Testing
@testable import WooferMenuBarKit

@Suite struct SettingsTabTests {
    @Test func theTabsAreGeneralAgentsYouAndAbout() {
        #expect(SettingsTab.allCases.map(\.title) == ["General", "Agents", "You", "About"])
    }

    /// `--settings` opens the window on General, the others on their tab.
    @Test func eachFlagOpensItsTab() {
        #expect(settingsTab(arguments: ["WooferMenuBar", "--settings"]) == .general)
        #expect(settingsTab(arguments: ["WooferMenuBar", "--agents"]) == .agents)
        #expect(settingsTab(arguments: ["WooferMenuBar", "--you"]) == .you)
        #expect(settingsTab(arguments: ["WooferMenuBar", "--about"]) == .about)
    }

    @Test func noFlagOpensNothing() {
        #expect(settingsTab(arguments: ["WooferMenuBar"]) == nil)
    }
}
