import Testing
@testable import CallboxMenuBarKit

@Suite struct SettingsTabTests {
    @Test func theTabsAreGeneralAgentsYouAndAbout() {
        #expect(SettingsTab.allCases.map(\.title) == ["General", "Agents", "You", "About"])
    }

    /// `--settings` opens the window on General, the others on their tab.
    @Test func eachFlagOpensItsTab() {
        #expect(settingsTab(arguments: ["CallboxMenuBar", "--settings"]) == .general)
        #expect(settingsTab(arguments: ["CallboxMenuBar", "--agents"]) == .agents)
        #expect(settingsTab(arguments: ["CallboxMenuBar", "--you"]) == .you)
        #expect(settingsTab(arguments: ["CallboxMenuBar", "--about"]) == .about)
    }

    @Test func noFlagOpensNothing() {
        #expect(settingsTab(arguments: ["CallboxMenuBar"]) == nil)
    }
}
