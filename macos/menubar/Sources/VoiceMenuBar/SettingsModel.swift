import AppKit
import ServiceManagement
import UniformTypeIdentifiers
import VoiceMenuBarKit

/// The settings as the window shows them: read with `voice config get
/// --json` as it opens, each change written with `voice config set`, off
/// the main thread. voice reads the file again as it changes, so nothing
/// is restarted here.
final class SettingsModel: ObservableObject {
    /// The tab showing, General first, then whichever was last.
    @Published var tab = SettingsTab.general
    /// Whether the menu bar starts at login, as System Settings > General
    /// > Login Items has it.
    @Published var launchAtLogin = false
    /// Whether it can: only from an Applications folder.
    let canLaunchAtLogin: Bool
    @Published private(set) var config: Config?
    @Published var voice = ""
    @Published var volume = 0.8
    @Published var key = ""
    @Published var language = ""
    @Published var sounds = true
    /// The Mac's volume while you dictate, where its slider stands.
    @Published var level = 50.0
    /// Whether a dictation is heard again as it ends and fixed.
    @Published var fix = true
    @Published var history = true
    /// voice's state as last read, for the Dictation switch.
    @Published private(set) var status: Status?
    /// Which way the switch is being turned while `voice listen on` or
    /// `off` runs, which may fetch a model first; else nil.
    @Published private(set) var turning: Bool?
    /// Why the last read or write failed, or nil.
    @Published var error: String?
    /// What the About tab says, from this app's bundle.
    let about = About(info: Bundle.main.infoDictionary ?? [:])
    private let client: Client?
    private let queue = DispatchQueue(label: "ht.lineofflig.voice.menubar.settings")
    /// The volume as last written, so the same again writes nothing.
    private var savedVolume = 0.8
    /// The same for the volume while you dictate.
    private var savedLevel = 50
    /// Writes waiting for the typing or sliding to stop, by setting.
    private var waiting: [String: DispatchWorkItem] = [:]

    /// `installed` is whether the app runs from an Applications folder.
    init(client: Client?, installed: Bool) {
        self.client = client
        canLaunchAtLogin = installed
    }

    /// The name of the voice chosen, for the preview.
    var voiceName: String {
        config?.say.voice.choices.first { $0.id == voice }?.name ?? voice
    }

    func load() {
        launchAtLogin = canLaunchAtLogin && SMAppService.mainApp.status == .enabled
        guard let client else {
            error = "Voice is not installed"
            return
        }
        readStatus()
        queue.async {
            let read = Result { try client.config() }
            DispatchQueue.main.async {
                switch read {
                case .success(let config):
                    self.show(config)
                    log("settings read: \(config.say.voice.choices.count) voices, from \(config.file)")
                case .failure(let why):
                    self.error = "\(why)"
                    log("could not read the settings: \(why)")
                }
            }
        }
    }

    private func show(_ config: Config) {
        self.config = config
        voice = config.say.voice.value
        volume = config.say.volume.value
        savedVolume = volume
        key = config.listen.key.value
        language = config.listen.language.value
        sounds = config.listen.sounds.value
        level = Double(config.listen.volume.value)
        savedLevel = config.listen.volume.value
        fix = config.listen.fix.value
        history = config.listen.history.value
        error = nil
    }

    /// What the Dictation switch shows.
    var dictation: DictationSwitch {
        dictationSwitch(status: status, turning: turning)
    }

    /// Turns listen on or off, off the main thread, then reads the state
    /// it ended in.
    func turnListen(_ on: Bool) {
        guard let client, turning == nil else { return }
        turning = on
        DispatchQueue.global().async {
            let failed = client.listen(on: on)
            DispatchQueue.main.async {
                self.turning = nil
                self.error = failed
                log(failed.map { "could not turn listen \(on ? "on" : "off"): \($0)" } ?? "turned listen \(on ? "on" : "off")")
                self.readStatus()
            }
        }
    }

    private func readStatus() {
        guard let client else { return }
        queue.async {
            let status = client.status()
            DispatchQueue.main.async { self.status = status }
        }
    }

    /// The volume as slid, or stepped by a key; written 0.6 s after it
    /// stops moving.
    func volumeChanged() {
        later("volume") { [weak self] in self?.saveVolume() }
    }

    /// The volume at its nearest step, as it is saved and shown.
    var steppedVolume: Double {
        guard let range = config?.say.volume else { return volume }
        return snapped(volume, step: range.step, in: range.min...range.max)
    }

    private func saveVolume() {
        let level = steppedVolume
        guard level != savedVolume else { return }
        change(.volume(level)) { self.savedVolume = level }
    }

    /// The volume while you dictate, as slid or stepped by a key;
    /// written 0.6 s after it stops moving.
    func levelChanged() {
        later("level") { [weak self] in self?.saveLevel() }
    }

    /// That volume at its nearest step, as it is saved and shown.
    var steppedLevel: Int {
        config?.listen.volume.stepped(level) ?? Int(level)
    }

    private func saveLevel() {
        let level = steppedLevel
        guard level != savedLevel else { return }
        change(.listenVolume(level)) { self.savedLevel = level }
    }

    /// Runs `work` 0.6 s from now, in place of any `key` still waiting.
    private func later(_ key: String, _ work: @escaping () -> Void) {
        waiting[key]?.cancel()
        let item = DispatchWorkItem(block: work)
        waiting[key] = item
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6, execute: item)
    }

    /// Writes `change`, then `saved` on the main thread; the window
    /// shows why if it is refused.
    func change(_ change: Change, saved: (() -> Void)? = nil) {
        guard let client else { return }
        queue.async {
            let failed = client.set(change)
            DispatchQueue.main.async {
                self.error = failed
                if let failed {
                    log("could not save a setting: \(failed)")
                } else {
                    log("saved \(change.arguments[2])")
                    saved?()
                }
            }
        }
    }

    /// Turns Launch at login on or off. One turned off in System Settings
    /// is turned on there, so it opens there.
    func setLaunchAtLogin(_ on: Bool) {
        let service = SMAppService.mainApp
        do {
            if on {
                try service.register()
            } else {
                try service.unregister()
            }
            error = nil
            log(on ? "registered to start at login" : "no longer starts at login")
        } catch {
            self.error = "Could not turn Launch at login \(on ? "on" : "off"): \(error.localizedDescription)"
            log("could not turn launch at login \(on ? "on" : "off"): \(error.localizedDescription)")
        }
        if on && service.status == .requiresApproval {
            SMAppService.openSystemSettingsLoginItems()
        }
        launchAtLogin = service.status == .enabled
    }

    /// Has the chosen voice introduce itself, through voice.
    func preview() {
        guard let client else { return }
        let (id, name) = (voice, voiceName)
        queue.async {
            let failed = client.preview(voice: id, name: name)
            DispatchQueue.main.async {
                self.error = failed
            }
        }
    }

    /// Opens one of the project's pages in the browser.
    func open(_ link: AboutLink) {
        NSWorkspace.shared.open(link.url)
    }
}
