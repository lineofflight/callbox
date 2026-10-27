import AppKit
import ServiceManagement
import VoiceMenuBarKit

/// The item in the menu bar and its dropdown. The dropdown is rebuilt
/// from the last status and history as it opens, and again once `voice
/// status --json` and `voice history --json` have answered, off the main
/// thread; each action runs its `voice` command the same way and
/// refreshes after. The icon never changes.
final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuDelegate {
    /// `voice`, beside this app or wherever it is installed; nil when it
    /// is nowhere.
    let voicePath: String?
    let client: Client?
    let settings: SettingsModel
    private var statusItem: NSStatusItem?
    private let menu = NSMenu()
    private var status: Status?
    private var history: [Dictation] = []
    /// The time of day the Mute submenu offers, as `voice mute` takes it:
    /// the next 7:00, this morning's or tomorrow's.
    private let untilTime = "7:00"
    /// Where `voice` runs: one at a time, never on the main thread.
    private let queue = DispatchQueue(label: "ht.lineofflig.voice.menubar.voice")

    override init() {
        let appDirectory = Bundle.main.bundleURL.deletingLastPathComponent().path
        voicePath = locateVoice(appDirectory: appDirectory, home: NSHomeDirectory()) {
            FileManager.default.isExecutableFile(atPath: $0)
        }
        client = voicePath.map { Client(runner: Shell(path: $0)) }
        settings = SettingsModel(client: client)
        super.init()
    }

    func applicationWillFinishLaunching(_ notification: Notification) {
        let arguments = CommandLine.arguments
        if arguments.contains("--unregister") {
            unregister()
            exit(0)
        }
        if let at = arguments.firstIndex(of: "--icon"), at + 1 < arguments.count {
            writeIcon(to: arguments[at + 1])
            exit(0)
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        log("voice menu bar \(Bundle.main.infoDictionary?["CFBundleShortVersionString"] ?? "") started; voice is \(voicePath ?? "not installed")")
        menu.delegate = self
        menu.autoenablesItems = false
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        item.button?.image = Icon.template()
        item.button?.toolTip = "voice"
        item.menu = menu
        statusItem = item
        rebuild()
        refresh()
        registerAtLogin()
        if CommandLine.arguments.contains("--settings") {
            DispatchQueue.main.async { self.openSettings() }
        }
    }

    // MARK: The dropdown

    func menuWillOpen(_ menu: NSMenu) {
        rebuild()
        refresh()
    }

    /// Asks voice how it is and what was dictated, then draws the
    /// dropdown again.
    private func refresh() {
        guard let client else { return }
        queue.async {
            let status = client.status()
            let history = client.history()
            DispatchQueue.main.async {
                self.status = status
                self.history = history
                self.rebuild()
                let state = status.map { "\($0.running ? "running" : "not running"), \($0.muted ? "muted" : "not muted"), listen \($0.listen.rawValue)" } ?? "no status"
                log("voice \(state); \(history.count) dictations")
            }
        }
    }

    /// The dropdown, from the last status and history.
    private func rebuild() {
        menu.removeAllItems()
        guard client != nil else {
            menu.addItem(disabled("voice is not installed"))
            menu.addItem(.separator())
            menu.addItem(quit())
            return
        }
        for entry in menuEntries(status: status, history: history, untilTime: untilTime) {
            switch entry {
            case .dictation(let number, let label):
                let item = NSMenuItem(title: label, action: #selector(copyDictation(_:)), keyEquivalent: "")
                item.target = self
                item.tag = number
                menu.addItem(item)
            case .separator:
                menu.addItem(.separator())
            case .disabled(let text):
                menu.addItem(disabled(text))
            case .mute(let choices, let enabled):
                let item = NSMenuItem(title: "Mute", action: nil, keyEquivalent: "")
                let submenu = NSMenu(title: "Mute")
                submenu.autoenablesItems = false
                for choice in choices {
                    let span = NSMenuItem(title: choice.title, action: #selector(mute(_:)), keyEquivalent: "")
                    span.target = self
                    span.representedObject = choice.argument
                    submenu.addItem(span)
                }
                item.submenu = submenu
                item.isEnabled = enabled
                menu.addItem(item)
            case .unmute:
                let item = NSMenuItem(title: "Unmute", action: #selector(unmute), keyEquivalent: "")
                item.target = self
                menu.addItem(item)
            case .listen(let turnOn, let enabled):
                let title = turnOn ? "Turn listen on" : "Turn listen off"
                let item = NSMenuItem(title: title, action: #selector(toggleListen(_:)), keyEquivalent: "")
                item.target = self
                item.representedObject = turnOn
                item.isEnabled = enabled
                menu.addItem(item)
            case .settings:
                let item = NSMenuItem(title: "Settings…", action: #selector(openSettings), keyEquivalent: ",")
                item.target = self
                menu.addItem(item)
            case .quit:
                menu.addItem(quit())
            }
        }
    }

    private func disabled(_ text: String) -> NSMenuItem {
        let item = NSMenuItem(title: text, action: nil, keyEquivalent: "")
        item.isEnabled = false
        return item
    }

    private func quit() -> NSMenuItem {
        NSMenuItem(title: "Quit", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
    }

    // MARK: Actions

    @objc private func copyDictation(_ sender: NSMenuItem) {
        let number = sender.tag
        run("copy dictation \(number)") { $0.copy(number) }
    }

    @objc private func mute(_ sender: NSMenuItem) {
        let span = sender.representedObject as? String
        run("mute agents") { $0.mute(span) }
    }

    @objc private func unmute() {
        run("unmute agents") { $0.unmute() }
    }

    @objc private func toggleListen(_ sender: NSMenuItem) {
        let on = sender.representedObject as? Bool ?? true
        run(on ? "turn listen on" : "turn listen off") { $0.listen(on: on) }
    }

    @objc func openSettings() {
        NSApp.activate(ignoringOtherApps: true)
        NSApp.sendAction(Selector(("showSettingsWindow:")), to: nil, from: nil)
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
            let shown = NSApp.windows.filter(\.isVisible).map(\.title)
            log("settings opened; windows showing: \(shown)")
        }
    }

    /// Runs `action`, to `what`, off the main thread; says so if it
    /// failed, and refreshes the dropdown either way.
    private func run(_ what: String, _ action: @escaping (Client) -> String?) {
        guard let client else { return }
        queue.async {
            let failed = action(client)
            DispatchQueue.main.async {
                if let failed {
                    self.report(what, failed)
                } else {
                    log("did \(what)")
                }
                self.refresh()
            }
        }
    }

    /// Says `what` could not be done, and why voice said so.
    private func report(_ what: String, _ why: String) {
        log("could not \(what): \(why)")
        let alert = NSAlert()
        alert.messageText = "Could not \(what)"
        alert.informativeText = why
        NSApp.activate(ignoringOtherApps: true)
        alert.runModal()
    }

    // MARK: Starting at login

    /// Registers the app to start at login, once, when it runs from an
    /// Applications folder, where `install.sh` and Homebrew put it;
    /// never from a build directory. System Settings > General > Login
    /// Items shows it, and turns it off.
    private func registerAtLogin() {
        guard installedInApplications(Bundle.main.bundlePath, home: NSHomeDirectory()) else {
            log("not in an Applications folder, so not starting at login")
            return
        }
        let service = SMAppService.mainApp
        guard service.status == .notRegistered else {
            log("start at login: \(service.status.word)")
            return
        }
        do {
            try service.register()
            log("registered to start at login")
        } catch {
            log("could not register to start at login: \(error.localizedDescription)")
        }
    }

    /// `--unregister`: no longer starts at login. What `uninstall.sh`
    /// runs before it removes the app.
    private func unregister() {
        do {
            try SMAppService.mainApp.unregister()
            log("no longer starts at login")
        } catch {
            log("could not unregister: \(error.localizedDescription)")
        }
    }

    /// `--icon PATH`: the icon as a PNG at 4x, black on white, for a look.
    private func writeIcon(to path: String) {
        guard let png = Icon.png(scale: 4) else {
            log("could not draw the icon")
            return
        }
        do {
            try png.write(to: URL(fileURLWithPath: path))
            log("wrote \(path)")
        } catch {
            log("could not write \(path): \(error.localizedDescription)")
        }
    }
}

extension SMAppService.Status {
    /// As the log says it.
    var word: String {
        switch self {
        case .notRegistered: return "not registered"
        case .enabled: return "enabled"
        case .requiresApproval: return "turned off in System Settings"
        case .notFound: return "not found"
        @unknown default: return "unknown"
        }
    }
}
