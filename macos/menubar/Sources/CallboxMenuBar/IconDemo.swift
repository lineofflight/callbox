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
        menu.addItem(NSMenuItem(title: "Quit", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q"))
        item.button?.toolTip = "Callbox icon demo"
        item.menu = menu
        show(0)
    }

    @objc private func pick(_ sender: NSMenuItem) {
        show(sender.tag)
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
        icon.show(dictating: choice.dictating, speaking: choice.speaking, muted: choice.muted)
        self.icon = icon
        guard choice.voice else { return }
        started = CACurrentMediaTime()
        let timer = Timer(timeInterval: 0.05, repeats: true) { [weak self] _ in
            guard let self else { return }
            self.icon?.heard(Self.voice(at: CACurrentMediaTime() - self.started))
        }
        RunLoop.main.add(timer, forMode: .common)
        voice = timer
    }

    /// A voice, made up: about 3 syllables a second, each from a quiet
    /// 0.05 to a strong peak near 0.95, swelling a little over a few
    /// seconds, so the woofer thumps its full range; and quiet for most
    /// of a second every 4.
    private static func voice(at seconds: TimeInterval) -> Double {
        let syllable = 0.5 + 0.5 * sin(2 * .pi * 3.1 * seconds)
        let swell = 0.85 + 0.15 * sin(2 * .pi * 0.15 * seconds)
        let talking = seconds.truncatingRemainder(dividingBy: 4) < 3.2
        return talking ? 0.05 + 0.9 * syllable * swell : 0
    }
}
