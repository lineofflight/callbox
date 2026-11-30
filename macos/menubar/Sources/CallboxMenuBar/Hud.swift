import AppKit
import CallboxMenuBarKit

/// Shows the window while you dictate, unless turned off in Settings. It
/// waits on `callbox now --json --after <n>`, on a thread of its own, for
/// when a dictation starts and ends, and keeps `/level` and `/words` open
/// while callbox runs: they send nothing while you don't dictate, so the
/// first word and level of one come with no connection to make first.
/// Every ask is retried 5 s after callbox doesn't answer. Never logs the
/// words.
final class Hud {
    private static let retry: TimeInterval = 5

    private let panel = HudPanel()
    /// A `callbox` of its own, so quitting ends its wait at once.
    private let shell: Shell
    private let client: Client
    private let feeds = DispatchQueue(label: "ht.lineofflig.callbox.menubar.feeds")
    private var stopped = false
    /// On `feeds`: the feeds open, and whether they may be, as the window
    /// is on: off, callbox keeps none of your words for it.
    private var sockets: [URLSessionWebSocketTask] = []
    private var open: Bool

    /// Whether it shows while you dictate.
    var enabled: Bool {
        didSet {
            update()
            let enabled = enabled
            feeds.async {
                self.open = enabled
                if !enabled { self.sockets.forEach { $0.cancel(with: .goingAway, reason: nil) } }
            }
        }
    }

    private var dictating = false
    private var words = ""
    /// Whether the level comes, so the glow follows it.
    private var levelled = false

    init(callboxPath: String, enabled: Bool) {
        shell = Shell(path: callboxPath)
        client = Client(runner: shell)
        self.enabled = enabled
        open = enabled
    }

    func start() {
        let watcher = Thread { [weak self] in self?.watch() }
        watcher.name = "callbox now"
        watcher.start()
        feed("/level", heard: { [weak self] message in
            guard let self, let level = CallboxMenuBarKit.level(message) else { return }
            if self.panel.isVisible { self.panel.level(level) }
        }, connected: { [weak self] on in
            guard let self, on != self.levelled else { return }
            self.levelled = on
            self.panel.level(on ? 0 : nil)
        })
        feed("/words", heard: { [weak self] message in
            guard let self, let words = CallboxMenuBarKit.words(message) else { return }
            self.words = words
            self.update()
        }, connected: { [weak self] _ in
            self?.words = ""
            self?.update()
        })
    }

    /// Ends the wait and the feeds, as the app quits.
    func stop() {
        stopped = true
        shell.terminate()
        feeds.sync { sockets.forEach { $0.cancel(with: .goingAway, reason: nil) } }
    }

    /// Asks callbox what it is doing, then waits for each change after.
    private func watch() {
        var n: UInt64?
        var answered = true
        while !stopped {
            guard let now = client.now(after: n) else {
                n = nil
                if answered { log("hud: callbox does not answer; asking again every 5 s") }
                answered = false
                DispatchQueue.main.async { self.dictating = false; self.update() }
                Thread.sleep(forTimeInterval: Self.retry)
                continue
            }
            if !answered { log("hud: callbox answers") }
            answered = true
            n = now.n
            DispatchQueue.main.async { self.dictating = now.dictating; self.update() }
        }
    }

    /// Shows or hides the window as callbox is and Settings say.
    private func update() {
        // The words are kept: they may come a moment before callbox says a
        // dictation started, and the last of each is "" anyway.
        guard enabled && dictating else {
            panel.hide()
            return
        }
        let appearing = !panel.isVisible
        panel.show(words)
        if appearing { panel.level(levelled ? 0 : nil) }
    }

    /// Follows `path` on speech's port while it answers, each message to
    /// `heard` on the main thread, `connected` told as it opens, by a
    /// ping, since nothing comes until you dictate, and as it goes.
    private func feed(_ path: String, heard: @escaping (String) -> Void, connected: @escaping (Bool) -> Void) {
        feeds.async { [weak self] in
            guard let self, !self.stopped else { return }
            guard self.open, let port = self.client.status()?.speechPort,
                  let url = URL(string: "ws://127.0.0.1:\(port)\(path)")
            else {
                self.again(path, heard, connected)
                return
            }
            let socket = URLSession.shared.webSocketTask(with: url)
            self.sockets.append(socket)
            socket.resume()
            socket.sendPing { error in
                guard error == nil else { return }
                log("hud: following \(path)")
                DispatchQueue.main.async { connected(true) }
            }
            self.receive(socket, path, heard, connected)
        }
    }

    private func receive(_ socket: URLSessionWebSocketTask, _ path: String, _ heard: @escaping (String) -> Void, _ connected: @escaping (Bool) -> Void) {
        socket.receive { [weak self] result in
            guard let self else { return }
            switch result {
            case .success(let message):
                if case .string(let text) = message {
                    DispatchQueue.main.async { heard(text) }
                }
                self.receive(socket, path, heard, connected)
            case .failure:
                DispatchQueue.main.async { connected(false) }
                self.feeds.async { self.sockets.removeAll { $0 === socket } }
                self.again(path, heard, connected)
            }
        }
    }

    private func again(_ path: String, _ heard: @escaping (String) -> Void, _ connected: @escaping (Bool) -> Void) {
        feeds.asyncAfter(deadline: .now() + Self.retry) { [weak self] in
            self?.feed(path, heard: heard, connected: connected)
        }
    }
}
