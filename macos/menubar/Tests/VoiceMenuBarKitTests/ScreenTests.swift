import CoreGraphics
import Testing
@testable import VoiceMenuBarKit

@Suite struct ScreenTests {
    /// The laptop's screen, and a studio monitor to its right, each less
    /// its menu bar.
    let laptop = CGRect(x: 0, y: 0, width: 1512, height: 982)
    let laptopVisible = CGRect(x: 0, y: 0, width: 1512, height: 944)
    let monitor = CGRect(x: 1512, y: 0, width: 2560, height: 1440)
    let monitorVisible = CGRect(x: 1512, y: 0, width: 2560, height: 1410)

    @Test func aWindowOnTheScreenUsedStaysWhereItIs() {
        let window = CGRect(x: 1700, y: 400, width: 440, height: 520)
        #expect(moved(window, to: monitor, visible: monitorVisible) == nil)
    }

    @Test func aWindowOnAnotherScreenComesToTheMiddleOfTheOneUsed() {
        let window = CGRect(x: 100, y: 200, width: 440, height: 520)
        #expect(moved(window, to: monitor, visible: monitorVisible) == CGRect(x: 2572, y: 445, width: 440, height: 520))
        let back = CGRect(x: 2572, y: 445, width: 440, height: 520)
        #expect(moved(back, to: laptop, visible: laptopVisible) == CGRect(x: 536, y: 212, width: 440, height: 520))
    }

    @Test func aWindowTallerThanTheScreenKeepsItsTitleBarOnIt() {
        let window = CGRect(x: 2000, y: 0, width: 440, height: 1200)
        #expect(moved(window, to: laptop, visible: laptopVisible)?.maxY == laptopVisible.maxY)
    }
}
