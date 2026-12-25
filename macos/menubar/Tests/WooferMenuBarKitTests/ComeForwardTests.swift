import Foundation
import Testing
@testable import WooferMenuBarKit

@Suite struct ComeForwardTests {
    let opened = Date(timeIntervalSince1970: 1000)

    func after(_ seconds: TimeInterval) -> Date { opened.addingTimeInterval(seconds) }

    @Test func aSwitchOutOfFullScreenBringsTheWindowForwardOnce() {
        var forward = ComeForward()
        forward.opened(at: opened)
        let first = forward.switched(at: after(0.7), toWindow: true)
        #expect(first)
        let second = forward.switched(at: after(0.8), toWindow: true)
        #expect(!second)
    }

    @Test func theAppThatWasThereComingForwardAfterIsOvertakenOnce() {
        var forward = ComeForward()
        forward.opened(at: opened)
        let first = forward.switched(at: after(0.7), toWindow: true)
        #expect(first)
        let second = forward.overtaken(at: after(0.8))
        #expect(second)
        let third = forward.overtaken(at: after(0.9))
        #expect(!third)
    }

    @Test func anAppPickedOnceTheSwitchHasSettledStaysInFront() {
        var forward = ComeForward()
        forward.opened(at: opened)
        let first = forward.switched(at: after(0.7), toWindow: true)
        #expect(first)
        let second = forward.overtaken(at: after(1.5))
        #expect(!second)
    }

    @Test func anAppPickedWithNoSwitchStaysInFront() {
        var forward = ComeForward()
        forward.opened(at: opened)
        let first = forward.overtaken(at: after(0.3))
        #expect(!first)
    }

    @Test func aSwitchLongAfterIsYours() {
        var forward = ComeForward()
        forward.opened(at: opened)
        let first = forward.switched(at: after(5), toWindow: true)
        #expect(!first)
    }

    /// Another Space, as on another screen, says nothing of the window's.
    @Test func aSwitchToASpaceWithoutTheWindowLeavesItAndWaitsOn() {
        var forward = ComeForward()
        forward.opened(at: opened)
        let first = forward.switched(at: after(0.2), toWindow: false)
        #expect(!first)
        let second = forward.overtaken(at: after(0.3))
        #expect(!second)
        let third = forward.switched(at: after(0.7), toWindow: true)
        #expect(third)
    }

    @Test func neverOpenedItNeverComesForward() {
        var forward = ComeForward()
        let first = forward.switched(at: opened, toWindow: true)
        #expect(!first)
        let second = forward.overtaken(at: opened)
        #expect(!second)
    }

    @Test func openedAgainItComesForwardAgain() {
        var forward = ComeForward()
        forward.opened(at: opened)
        let first = forward.switched(at: after(0.7), toWindow: true)
        #expect(first)
        forward.opened(at: after(10))
        let second = forward.switched(at: after(10.7), toWindow: true)
        #expect(second)
    }
}
