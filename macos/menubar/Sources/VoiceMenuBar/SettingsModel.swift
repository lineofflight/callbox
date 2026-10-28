import AppKit
import UniformTypeIdentifiers
import VoiceMenuBarKit

/// The settings as the window shows them: read with `voice config get
/// --json` as it opens, each change written with `voice config set`, off
/// the main thread. voice reads the file again as it changes, so nothing
/// is restarted here.
final class SettingsModel: ObservableObject {
    enum Tab {
        case say, listen, about
    }

    /// The tab showing, Say first.
    @Published var tab = Tab.say
    @Published private(set) var config: Config?
    @Published var voice = ""
    @Published var volume = 0.8
    @Published var key = ""
    @Published var language = ""
    @Published var sounds = true
    @Published var level = 30
    @Published var onStart = ""
    @Published var history = true
    /// Why the last read or write failed, or nil.
    @Published var error: String?
    /// What the About tab says, from this app's bundle.
    let about = About(
        info: Bundle.main.infoDictionary ?? [:],
        resources: Bundle.main.resourceURL,
        exists: FileManager.default.fileExists(atPath:)
    )
    private let client: Client?
    private let queue = DispatchQueue(label: "ht.lineofflig.voice.menubar.settings")
    /// The on-start command and the volume as last written, so the same
    /// again writes nothing.
    private var savedCommand = ""
    private var savedVolume = 0.8
    /// Writes waiting for the typing or sliding to stop, by setting.
    private var waiting: [String: DispatchWorkItem] = [:]

    init(client: Client?) {
        self.client = client
    }

    /// The name of the voice chosen, for the preview.
    var voiceName: String {
        config?.say.voice.choices.first { $0.id == voice }?.name ?? voice
    }

    func load() {
        guard let client else {
            error = "Voice is not installed"
            return
        }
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
        level = config.listen.volume.value
        onStart = config.listen.onStart.value ?? ""
        savedCommand = onStart
        history = config.listen.history.value
        error = nil
    }

    /// The on-start command as typed; written 0.6 s after the last
    /// keystroke, or on Return, so no focus is watched.
    func typeCommand(_ text: String) {
        onStart = text
        later("on_start") { [weak self] in self?.saveCommand() }
    }

    /// Writes the command as typed, trimmed; empty removes it.
    func saveCommand() {
        waiting["on_start"]?.cancel()
        let trimmed = onStart.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed != savedCommand else { return }
        change(.listenOnStart(trimmed)) { self.savedCommand = trimmed }
    }

    /// The volume as slid, or stepped by a key; written 0.6 s after it
    /// stops moving.
    func volumeChanged() {
        later("volume") { [weak self] in self?.saveVolume() }
    }

    private func saveVolume() {
        let level = volume
        guard level != savedVolume else { return }
        change(.volume(level)) { self.savedVolume = level }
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

    /// Opens a page in the browser, or a file the bundle carries in the
    /// app that opens plain text, as `open -t` does: LICENSE has no
    /// extension, and a .md may have no app of its own.
    func open(_ link: AboutLink) {
        let workspace = NSWorkspace.shared
        guard link.url.isFileURL, let editor = workspace.urlForApplication(toOpen: .plainText) else {
            workspace.open(link.url)
            return
        }
        workspace.open([link.url], withApplicationAt: editor, configuration: NSWorkspace.OpenConfiguration())
    }
}
