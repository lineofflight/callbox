import Testing
@testable import VoiceMenuBarKit

@Suite struct SettingsTabTests {
    @Test func theTabsAreGeneralAgentsYouAndAbout() {
        #expect(SettingsTab.allCases.map(\.title) == ["General", "Agents", "You", "About"])
    }

    /// `--settings` opens the window on General, the others on their tab.
    @Test func eachFlagOpensItsTab() {
        #expect(settingsTab(arguments: ["VoiceMenuBar", "--settings"]) == .general)
        #expect(settingsTab(arguments: ["VoiceMenuBar", "--agents"]) == .agents)
        #expect(settingsTab(arguments: ["VoiceMenuBar", "--you"]) == .you)
        #expect(settingsTab(arguments: ["VoiceMenuBar", "--about"]) == .about)
    }

    @Test func noFlagOpensNothing() {
        #expect(settingsTab(arguments: ["VoiceMenuBar"]) == nil)
    }
}
