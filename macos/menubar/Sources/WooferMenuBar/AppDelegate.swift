import AppKit
import ServiceManagement
import WooferMenuBarKit

/// The item in the menu bar and its dropdown. The dropdown is rebuilt
/// from the last status and history as it opens, and again once `woofer
/// status --json` and `woofer history --json` have answered, off the main
/// thread, when they changed anything; each action runs its `woofer`
/// command on a queue of its own, so the reads keep landing while one
/// takes long, shows as a line meanwhile, or Live Mode's switch held, and
/// refreshes after. The icon follows what `Hud` hears woofer doing.
final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuDelegate {
    /// `woofer`, beside this app's executable or wherever it is
    /// installed; nil when it is nowhere.
    let wooferPath: String?
    let client: Client?
    let settings: SettingsModel
    /// Whether the app runs from an Applications folder, where it starts
    /// at login.
    let installed = installedInApplications(Bundle.main.bundlePath, home: NSHomeDirectory())
    private var statusItem: NSStatusItem?
    private var icon: StatusIcon?
    private let menu = NSMenu()
    private var status: Status? {
        didSet {
            icon?.show(waiting: status?.dictation == .waiting)
            follow()
        }
    }
    /// The next read of the status while dictation is on its way.
    private var following: DispatchWorkItem?
    private var history: [Dictation] = []
    /// The dropdown as last drawn, so a refresh that changes nothing
    /// leaves an open menu alone.
    private var shown: [MenuEntry] = []
    /// What the action running is doing, shown as a line until it ends.
    private var pending: String?
    /// What `woofer start`, run as the app opens, is doing, shown while
    /// no action is.
    private var starting: String?
    private var autostart: Autostart
    /// What Live Mode is being turned to while `woofer live` runs, the
    /// switch held there until it ends.
    private var turningLive: Bool?
    /// Live Mode's line, the same one each rebuild.
    private let liveView = LiveView()
    private lazy var liveItem: NSMenuItem = {
        let item = NSMenuItem()
        item.view = liveView
        return item
    }()
    /// Where `woofer` is asked how it is: one read at a time, never on
    /// the main thread.
    private let queue = DispatchQueue(label: "ht.lineofflig.woofer.menubar.reads")
    /// Where an action runs, so the reads never wait behind one.
    private let actions = DispatchQueue(label: "ht.lineofflig.woofer.menubar.actions")
    /// The window shown while you dictate, and what shows it.
    private var hud: Hud?
    /// The window alone, shown by `--hud-preview`.
    private var preview: HudPanel?
    /// The icon alone, with states to pick, shown by `--icon-demo`.
    private var demo: IconDemo?
    /// Whether the Settings window must come forward again, after macOS
    /// has left full screen to show it.
    private var forward = ComeForward()
    /// Whether it runs only to learn a vocabulary (`--extract-vocab`):
    /// nothing shown, and no woofer command run, not even to read the
    /// settings.
    private let extracting = extractVocabularyFiles(arguments: CommandLine.arguments) != nil

    override init() {
        let executableDirectory = Bundle.main.executableURL?.deletingLastPathComponent().path ?? ""
        wooferPath = extracting ? nil : locateWoofer(executableDirectory: executableDirectory, home: NSHomeDirectory()) {
            FileManager.default.isExecutableFile(atPath: $0)
        }
        client = wooferPath.map { Client(runner: Shell(path: $0)) }
        settings = SettingsModel(client: client, installed: installed)
        autostart = Autostart(installed: installed, arguments: CommandLine.arguments, version: Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String)
        super.init()
        client?.failed = { log($0) }
    }

    func applicationWillFinishLaunching(_ notification: Notification) {
        let arguments = CommandLine.arguments
        // `--extract-vocab FILE...`, run by woofer: the terms, and done,
        // with nothing shown.
        if let files = extractVocabularyFiles(arguments: arguments) {
            Task.detached { await ExtractVocabulary.run(files: files) }
            return
        }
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
        if extracting { return }
        log("woofer menu bar \(Bundle.main.infoDictionary?["CFBundleShortVersionString"] ?? "") started; woofer is \(wooferPath ?? "not installed")")
        if MoveToApplications.offer() { return }
        // `--hud-preview TEXT`: the window shown while you dictate, with
        // TEXT as your words, none for "", until the app is quit; nothing
        // else.
        let arguments = CommandLine.arguments
        if let at = arguments.firstIndex(of: "--hud-preview") {
            let panel = HudPanel()
            panel.show(at + 1 < arguments.count ? arguments[at + 1] : "")
            preview = panel
            log("showing the dictation window, window \(panel.windowNumber), as a preview until quit")
            return
        }
        // `--icon-demo`: the icon in the menu bar, its menu picking a
        // state, a voice made up for the ones that move; no woofer.
        if arguments.contains("--icon-demo") {
            demo = IconDemo()
            log("showing the icon with states to pick, until quit")
            return
        }
        // `--hud-notice JSON`: the window with a notice, as `woofer now
        // --json` gives one, `{"n":1,"why":"window","kept":true}`, until
        // the app is quit; nothing else.
        if let at = arguments.firstIndex(of: "--hud-notice") {
            let json = at + 1 < arguments.count ? arguments[at + 1] : ""
            guard let notice = try? JSONDecoder().decode(Notice.self, from: Data(json.utf8)) else {
                log("--hud-notice takes a notice as JSON, such as {\"n\":1,\"why\":\"window\",\"kept\":true}")
                exit(1)
            }
            let panel = HudPanel()
            panel.show(notice: noticeLine(notice))
            preview = panel
            log("showing the dictation window with a notice, window \(panel.windowNumber), as a preview until quit")
            return
        }
        menu.delegate = self
        menu.autoenablesItems = false
        liveView.onFlip = { [weak self] in self?.turnLive($0) }
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        item.button?.toolTip = "Woofer"
        item.menu = menu
        statusItem = item
        icon = item.button.map(StatusIcon.init)
        settings.onStatus = { [weak self] in
            self?.status = $0
            self?.rebuild()
        }
        settings.updater = Updater(installed: installed)
        rebuild()
        refresh()
        registerAtLogin()
        keepSettingsForward()
        if let wooferPath {
            let hud = Hud(wooferPath: wooferPath, enabled: settings.showHud)
            settings.onHudSettingChanged = { [weak hud] in hud?.enabled = $0 }
            hud.onMuteChanged = { [weak self] in self?.refresh() }
            hud.onNow = { [weak self] in self?.icon?.show($0) }
            hud.onLevel = { [weak self] in self?.icon?.heard($0) }
            hud.onLive = { [weak self] in self?.liveTurned($0) }
            hud.start()
            self.hud = hud
        }
        if let tab = settingsTab(arguments: CommandLine.arguments) {
            DispatchQueue.main.async { self.showSettings(on: tab) }
        }
    }

    /// Ends the window's wait on woofer, so quitting is at once; for an
    /// update, woofer too.
    func applicationWillTerminate(_ notification: Notification) {
        hud?.stop()
        settings.updater?.quitting()
    }

    // MARK: The dropdown

    func menuWillOpen(_ menu: NSMenu) {
        rebuild()
        refresh()
    }

    /// Asks woofer how it is and what was dictated, then draws the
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
                let state = status.map { "\($0.running ? "running" : "not running"), \($0.muted ? "muted" : "not muted"), dictation \($0.dictation.rawValue)\($0.live ? ", live" : "")" } ?? "no status"
                log("woofer \(state); \(history.count) dictations")
                switch self.autostart.action(status: status) {
                case .start: self.start()
                case .restart: self.start(again: true)
                case nil: break
                }
            }
        }
    }

    /// Reads the status again in 5 s while dictation is on its way, as
    /// `woofer now` says nothing of a grant that comes, so the icon's dot
    /// goes with it.
    private func follow() {
        following?.cancel()
        following = nil
        guard let client, status?.dictation.isOnItsWay == true else { return }
        let item = DispatchWorkItem { [weak self] in
            self?.queue.async {
                let status = client.status()
                DispatchQueue.main.async {
                    self?.status = status
                    self?.rebuild()
                }
            }
        }
        following = item
        DispatchQueue.main.asyncAfter(deadline: .now() + 5, execute: item)
    }

    /// Live mode on or off as `woofer now` says, which may have turned by
    /// the key or `woofer live` while the menu is open: its switch follows.
    private func liveTurned(_ live: Bool) {
        guard let status, status.live != live else { return }
        self.status = status.with(live: live)
        rebuild()
    }

    /// The dropdown, from the last status and history, drawn again only
    /// when something changed: Live Mode's line alone, in place.
    private func rebuild() {
        let entries: [MenuEntry] = if client == nil {
            [.disabled("Woofer is not installed"), .separator, .quit]
        } else {
            menuEntries(status: status, history: history, pending: pending ?? starting, turningLive: turningLive, updates: settings.updater?.canCheck ?? false, macOS27: onMacOS27)
        }
        if !menu.items.isEmpty && onlyLiveChanged(shown, entries) {
            for case .live(let state) in entries {
                liveView.show(state)
            }
            shown = entries
            return
        }
        guard entries != shown || menu.items.isEmpty else { return }
        shown = entries
        // Live Mode's line stays in the menu as the rest is drawn again, as
        // the status and history come in once it opens: a click on it then
        // would be lost with it.
        var keep = false
        if case .live = entries.first, menu.items.first === liveItem {
            keep = true
        }
        while menu.items.count > (keep ? 1 : 0) {
            menu.removeItem(at: menu.items.count - 1)
        }
        for entry in entries {
            switch entry {
            case .live(let state):
                liveView.show(state)
                if !keep {
                    menu.addItem(liveItem)
                }
            case .permissions(let title):
                let item = NSMenuItem(title: title, action: #selector(openPermissions), keyEquivalent: "")
                item.target = self
                menu.addItem(item)
            case .dictation(let number, let label):
                let item = NSMenuItem(title: label, action: #selector(copyDictation(_:)), keyEquivalent: "")
                item.target = self
                item.tag = number
                menu.addItem(item)
            case .deleteHistory:
                let item = NSMenuItem(title: "Delete All History", action: #selector(deleteHistory), keyEquivalent: "")
                item.target = self
                menu.addItem(item)
            case .separator:
                menu.addItem(.separator())
            case .disabled(let text):
                menu.addItem(disabled(text))
            case .mute(let items, let enabled):
                let item = NSMenuItem(title: "Mute", action: nil, keyEquivalent: "")
                let submenu = NSMenu(title: "Mute")
                submenu.autoenablesItems = false
                for entry in items {
                    switch entry {
                    case .choice(let choice):
                        let span = NSMenuItem(title: choice.title, action: #selector(mute(_:)), keyEquivalent: "")
                        span.target = self
                        span.representedObject = choice.argument
                        submenu.addItem(span)
                    case .untilTime:
                        let until = NSMenuItem(title: "Until…", action: #selector(muteUntil), keyEquivalent: "")
                        until.target = self
                        submenu.addItem(until)
                    case .separator:
                        submenu.addItem(.separator())
                    case .untilUnmuted:
                        let untimed = NSMenuItem(title: "Until unmuted", action: #selector(mute(_:)), keyEquivalent: "")
                        untimed.target = self
                        submenu.addItem(untimed)
                    }
                }
                item.submenu = submenu
                item.isEnabled = enabled
                menu.addItem(item)
            case .unmute:
                let item = NSMenuItem(title: "Unmute", action: #selector(unmute), keyEquivalent: "")
                item.target = self
                menu.addItem(item)
            case .settings:
                let item = NSMenuItem(title: "Settings…", action: #selector(openSettings), keyEquivalent: ",")
                item.target = self
                menu.addItem(item)
            case .checkForUpdates(let enabled):
                let item = NSMenuItem(title: "Check for Updates…", action: #selector(checkForUpdates), keyEquivalent: "")
                item.target = self
                item.isEnabled = enabled
                menu.addItem(item)
            case .quit:
                menu.addItem(quit())
            }
        }
        hideImages(menu)
    }

    /// No icons beside the items, as macOS adds to some, such as a gear
    /// to Settings…: the dropdown is words alone.
    private func hideImages(_ menu: NSMenu) {
        guard #available(macOS 27, *) else { return }
        for item in menu.items {
            item.preferredImageVisibility = .hidden
            if let submenu = item.submenu {
                hideImages(submenu)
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
        run("copy dictation \(number)", doing: "copying dictation \(number)…") { $0.copy(number) }
    }

    @objc private func deleteHistory() {
        run("delete the history", doing: "deleting the history…") { $0.deleteHistory() }
    }

    @objc private func mute(_ sender: NSMenuItem) {
        let span = sender.representedObject as? String
        run("mute agents", doing: "muting agents…") { $0.mute(span) }
    }

    /// Until…: asks for a time of day, the next hour to start with, and
    /// mutes until the clock next reads it.
    @objc private func muteUntil() {
        let picker = NSDatePicker()
        picker.datePickerStyle = .textFieldAndStepper
        picker.datePickerElements = .hourMinute
        picker.dateValue = Calendar.current.nextDate(
            after: Date(), matching: DateComponents(minute: 0), matchingPolicy: .nextTime
        ) ?? Date()
        picker.sizeToFit()
        let alert = NSAlert()
        alert.messageText = "Mute agents until"
        alert.accessoryView = picker
        alert.addButton(withTitle: "Mute")
        alert.addButton(withTitle: "Cancel")
        NSApp.activate(ignoringOtherApps: true)
        alert.window.initialFirstResponder = picker
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        let time = Calendar.current.dateComponents([.hour, .minute], from: picker.dateValue)
        let argument = String(format: "%02d:%02d", time.hour ?? 0, time.minute ?? 0)
        run("mute agents", doing: "muting agents…") { $0.mute(argument) }
    }

    @objc private func unmute() {
        run("unmute agents", doing: "unmuting agents…") { $0.unmute() }
    }

    /// Live Mode's switch, flipped: the menu stays open, the switch held
    /// until `woofer live` has answered.
    private func turnLive(_ on: Bool) {
        turningLive = on
        run("turn live mode \(on ? "on" : "off")", { $0.live(on: on) }) { failed in
            self.turningLive = nil
            self.status = answered(self.status, live: on, failed: failed)
            self.rebuild()
        }
    }

    /// Opens Settings on You, whose Permissions give what is missing.
    @objc private func openPermissions() {
        showSettings(on: .you)
    }

    @objc private func checkForUpdates() {
        settings.updater?.check()
    }

    /// Opens Settings on the tab last shown, General at first.
    @objc func openSettings() {
        showSettings(on: settings.tab)
    }

    /// Opens Settings on `tab`, read afresh: the file may have changed
    /// since, by `woofer config` or by hand, and on the screen the menu
    /// was used on, the one under the pointer.
    func showSettings(on tab: SettingsTab) {
        settings.tab = tab
        settings.load()
        let pointer = NSEvent.mouseLocation
        let screen = NSScreen.screens.first { NSMouseInRect(pointer, $0.frame, false) } ?? NSScreen.main
        NSApp.settingsWindow.map(joinActiveSpace)
        NSApp.sendAction(Selector(("showSettingsWindow:")), to: nil, from: nil)
        guard let window = NSApp.settingsWindow else { return }
        joinActiveSpace(window)
        if let screen, let frame = moved(window.frame, to: screen.frame, visible: screen.visibleFrame) {
            window.setFrameOrigin(frame.origin)
        }
        forward.opened(at: Date())
        bringForward(window)
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
            let shown = NSApp.windows.filter(\.isVisible).map { "\($0.title) (\($0.identifier?.rawValue ?? "no id"))" }
            log("settings opened; windows showing: \(shown)")
        }
    }

    /// Opens `window` in the desktop Space you are in, rather than in the
    /// one it was last in, perhaps out of sight. From an app in full
    /// screen, macOS switches to a desktop to show it: it is kept out of
    /// the full screen Space, the first time it opens and after.
    private func joinActiveSpace(_ window: NSWindow) {
        window.collectionBehavior.remove(.fullScreenAuxiliary)
        window.collectionBehavior.insert(.moveToActiveSpace)
    }

    /// Puts `window` over every other app's, ready to type in. A plain
    /// `activate()` only asks, and the app in front need not yield to a
    /// menu bar app, so it is told to ignore the others.
    private func bringForward(_ window: NSWindow) {
        NSApp.activate(ignoringOtherApps: true)
        window.makeKeyAndOrderFront(nil)
        window.orderFrontRegardless()
    }

    /// Brings the Settings window forward again when opening it left full
    /// screen: the switch ends after `showSettings` has, and macOS then
    /// puts the app last used in that Space in front.
    private func keepSettingsForward() {
        let center = NSWorkspace.shared.notificationCenter
        center.addObserver(forName: NSWorkspace.activeSpaceDidChangeNotification, object: nil, queue: .main) { [weak self] _ in
            guard let self, let window = NSApp.settingsWindow, window.isVisible,
                  self.forward.switched(at: Date(), toWindow: window.isOnActiveSpace)
            else { return }
            log("the Space changed as settings opened, so bringing them forward")
            self.bringForward(window)
        }
        center.addObserver(forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) { [weak self] note in
            let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
            guard let self, app != .current, let window = NSApp.settingsWindow, window.isVisible,
                  self.forward.overtaken(at: Date())
            else { return }
            log("another app came over settings, so bringing them forward")
            self.bringForward(window)
        }
    }

    /// Runs `action`, to `what`, off the main thread, the dropdown
    /// saying it is `doing` so meanwhile.
    private func run(_ what: String, doing: String, _ action: @escaping (Client) -> String?) {
        pending = doing
        run(what, action) { _ in self.pending = nil }
    }

    /// Runs `action`, to `what`, off the main thread, and `ended`, told
    /// whether it failed, once it has; says so if it failed, and refreshes
    /// the dropdown either way.
    private func run(_ what: String, _ action: @escaping (Client) -> String?, ended: @escaping (Bool) -> Void) {
        guard let client else { return ended(true) }
        rebuild()
        actions.async {
            let failed = action(client)
            DispatchQueue.main.async {
                ended(failed != nil)
                if let failed {
                    self.report(what, failed)
                } else {
                    log("did \(what)")
                }
                self.refresh()
            }
        }
    }

    /// Runs `woofer start` off the main thread, apart from the actions,
    /// so none waits out a first start's download, or stops an older woofer
    /// first, to start `again`; then reads the status and the settings
    /// again.
    private func start(again: Bool = false) {
        guard let client else { return }
        starting = again ? "updating woofer…" : "starting woofer…"
        rebuild()
        log(again ? "woofer is older than the app, so starting it again" : "woofer is not running, so starting it")
        DispatchQueue.global().async {
            let failed = again ? client.restart() : client.start()
            DispatchQueue.main.async {
                self.starting = nil
                if let failed {
                    self.report("start woofer", failed)
                } else {
                    log("did start woofer")
                }
                self.refresh()
                self.settings.load()
            }
        }
    }

    /// Says `what` could not be done, and why woofer said so, the
    /// dropdown closed first: Live Mode's switch leaves it open, and an
    /// alert under it could not be clicked.
    private func report(_ what: String, _ why: String) {
        log("could not \(what): \(why)")
        menu.cancelTracking()
        let alert = NSAlert()
        alert.messageText = "Could not \(what)"
        alert.informativeText = why
        NSApp.activate(ignoringOtherApps: true)
        alert.runModal()
    }

    // MARK: Starting at login

    /// Set once the app has registered itself to start at login, or found
    /// it was, so it never does again: Launch at login turned off, in
    /// Settings or in System Settings, stays off.
    private static let offered = "offeredLaunchAtLogin"

    /// Registers the app to start at login the first time it runs from an
    /// Applications folder, where `install.sh` and Homebrew put it; never
    /// from a build directory. Settings' General tab turns it off, as
    /// System Settings > General > Login Items does.
    private func registerAtLogin() {
        guard installed else {
            log("not in an Applications folder, so not starting at login")
            return
        }
        let service = SMAppService.mainApp
        let defaults = UserDefaults.standard
        let register = registersAtLogin(
            installed: installed,
            offered: defaults.bool(forKey: Self.offered),
            registered: service.status != .notRegistered
        )
        defaults.set(true, forKey: Self.offered)
        guard register else {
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
    /// runs before it removes the app, so an install after registers it
    /// again.
    private func unregister() {
        UserDefaults.standard.removeObject(forKey: Self.offered)
        do {
            try SMAppService.mainApp.unregister()
            log("no longer starts at login")
        } catch {
            log("could not unregister: \(error.localizedDescription)")
        }
    }

    /// `--icon PATH`: every state of the icon as a PNG at 4x, on a light
    /// menu bar and a dark one, for a look.
    private func writeIcon(to path: String) {
        guard let png = Icon.sheet(scale: 4) else {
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

extension NSApplication {
    /// The Settings window, once SwiftUI has made it.
    var settingsWindow: NSWindow? {
        windows.first { $0.identifier?.rawValue == "com_apple_SwiftUI_Settings_window" }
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
