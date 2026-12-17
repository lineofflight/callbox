import AppKit
import CallboxMenuBarKit

/// `--icon-demo`: the icon in the menu bar, alone, its menu picking what
/// callbox would be doing, with a voice made up, 20 levels a second as
/// `/level` sends them, for the states that hear one. Asks nothing of
/// callbox.
final class IconDemo: NSObject {
    private struct Choice {
        let title: String
        let dictating: Bool
        let speaking: Bool
        let muted: Bool
        let voice: Bool
    }

    private static let choices = [
        Choice(title: "At Rest", dictating: false, speaking: false, muted: false, voice: false),
        Choice(title: "Dictating, Silent", dictating: true, speaking: false, muted: false, voice: false),
        Choice(title: "Dictating", dictating: true, speaking: false, muted: false, voice: true),
        Choice(title: "Agent Speaking", dictating: false, speaking: true, muted: false, voice: true),
        Choice(title: "Paused", dictating: false, speaking: true, muted: false, voice: false),
        Choice(title: "Muted", dictating: false, speaking: false, muted: true, voice: false),
    ]

    private let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
    private let menu = NSMenu()
    private var icon: StatusIcon?
    private var voice: Timer?
    private var started: TimeInterval = 0
    /// How far a peak goes, picked from the menu.
    private var strength = peakStrength

    override init() {
        super.init()
        menu.autoenablesItems = false
        for (index, choice) in Self.choices.enumerated() {
            let entry = NSMenuItem(title: choice.title, action: #selector(pick(_:)), keyEquivalent: "")
            entry.target = self
            entry.tag = index
            menu.addItem(entry)
        }
        menu.addItem(.separator())
        for (index, strength) in peakStrengths.enumerated() {
            let entry = NSMenuItem(title: "Peak \(Int((strength * 100).rounded()))%", action: #selector(weigh(_:)), keyEquivalent: "")
            entry.target = self
            entry.tag = index
            entry.state = strength == self.strength ? .on : .off
            menu.addItem(entry)
        }
        menu.addItem(.separator())
        menu.addItem(NSMenuItem(title: "Quit", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q"))
        item.button?.toolTip = "Callbox icon demo"
        item.menu = menu
        show(0)
    }

    @objc private func pick(_ sender: NSMenuItem) {
        show(sender.tag)
    }

    /// Takes the peak's strength from the menu, for the icon shown and
    /// those after.
    @objc private func weigh(_ sender: NSMenuItem) {
        strength = peakStrengths[sender.tag]
        for entry in menu.items where entry.action == #selector(weigh(_:)) {
            entry.state = entry.tag == sender.tag ? .on : .off
        }
        icon?.strength = strength
    }

    /// Shows choice `index` afresh, as from rest, so a hand-off pauses
    /// before an agent speaks.
    private func show(_ index: Int) {
        let choice = Self.choices[index]
        for entry in menu.items where entry.action == #selector(pick(_:)) {
            entry.state = entry.tag == index ? .on : .off
        }
        voice?.invalidate()
        voice = nil
        guard let button = item.button else { return }
        let icon = StatusIcon(button: button)
        icon.strength = strength
        icon.show(dictating: choice.dictating, speaking: choice.speaking, muted: choice.muted)
        self.icon = icon
        guard choice.voice else { return }
        started = CACurrentMediaTime()
        let timer = Timer(timeInterval: 0.05, repeats: true) { [weak self] _ in
            guard let self else { return }
            self.icon?.heard(MadeUpVoice.level(at: CACurrentMediaTime() - self.started))
        }
        RunLoop.main.add(timer, forMode: .common)
        voice = timer
    }
}
