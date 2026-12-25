import AppKit
import WooferMenuBarKit

/// Shows the window while you dictate, unless turned off in Settings, and
/// tells the icon what woofer is doing. It waits on `woofer now --json
/// --after <n>`, on a thread of its own, for when a dictation starts and
/// ends, an agent speaks, and agents are muted or unmuted, which it tells
/// `onNow`, and a mute's change `onMuteChanged` too. While woofer runs it
/// keeps `/level` open for the icon, and `/words` for the window while it
/// is on: neither sends anything while nothing is heard, so the first word
/// of a dictation comes with no connection to make first.
/// Every ask is retried 5 s after woofer doesn't answer. When a
/// dictation typed nothing, it shows why for a few seconds (`Notices`).
/// Never logs the words.
final class Hud {
    private static let retry: TimeInterval = 5

    private let panel = HudPanel()
    /// A `woofer` of its own, so quitting ends its wait at once.
    private let shell: Shell
    private let client: Client
    private let feeds = DispatchQueue(label: "ht.lineofflig.woofer.menubar.feeds")
    private var stopped = false
    /// On `feeds`: the feeds open, by path, and whether `/words` may be,
    /// as the window is on: off, woofer keeps none of your words for it.
    private var sockets: [String: URLSessionWebSocketTask] = [:]
    private var open: Bool

    /// Whether it shows while you dictate.
    var enabled: Bool {
        didSet {
            update()
            let enabled = enabled
            feeds.async {
                self.open = enabled
                if !enabled { self.sockets["/words"]?.cancel(with: .goingAway, reason: nil) }
            }
        }
    }

    /// Told on the main thread as agents are muted or unmuted, and as
    /// woofer starts or stops answering.
    var onMuteChanged: () -> Void = {}

    /// Told on the main thread what woofer is doing, nil while it does
    /// not answer.
    var onNow: (Now?) -> Void = { _ in }

    /// Told on the main thread each level `/level` sends, 0 to 1, and 0
    /// as it goes.
    var onLevel: (Double) -> Void = { _ in }

    /// Told, on the main thread, whether live mode is on, each time
    /// woofer says what it is doing: the menu's switch follows it, open
    /// too, as the main queue runs while a menu tracks.
    var onLive: (Bool) -> Void = { _ in }

    private var dictating = false
    private var words = ""
    /// The notice shown while no dictation is, until it is let go.
    private var notice: NoticeLine?
    private var letGo: DispatchWorkItem?

    init(wooferPath: String, enabled: Bool) {
        shell = Shell(path: wooferPath)
        client = Client(runner: shell)
        self.enabled = enabled
        open = enabled
    }

    func start() {
        let watcher = Thread { [weak self] in self?.watch() }
        watcher.name = "woofer now"
        watcher.start()
        feed("/level", heard: { [weak self] message in
            guard let level = WooferMenuBarKit.level(message) else { return }
            self?.onLevel(level)
        }, connected: { [weak self] up in
            if !up { self?.onLevel(0) }
        })
        feed("/words", heard: { [weak self] message in
            guard let self, let words = WooferMenuBarKit.words(message) else { return }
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
        feeds.sync { sockets.values.forEach { $0.cancel(with: .goingAway, reason: nil) } }
    }

    /// Asks woofer what it is doing, then waits for each change after.
    private func watch() {
        var n: UInt64?
        var answered = true
        var muted: Bool?
        var notices = Notices()
        while !stopped {
            // This thread never ends, so each turn drains its own pool.
            autoreleasepool {
                guard let now = client.now(after: n) else {
                    notices.heard(nil)
                    n = nil
                    if answered { log("hud: woofer does not answer; asking again every 5 s") }
                    answered = false
                    DispatchQueue.main.async { self.dictating = false; self.update(); self.onNow(nil) }
                    if muted != nil {
                        muted = nil
                        DispatchQueue.main.async { self.onMuteChanged() }
                    }
                    Thread.sleep(forTimeInterval: Self.retry)
                    return
                }
                if !answered { log("hud: woofer answers") }
                answered = true
                n = now.n
                let notice = notices.heard(now)
                DispatchQueue.main.async {
                    // A dictation starting is the news now.
                    if now.dictating && !self.dictating {
                        self.forget()
                    }
                    self.dictating = now.dictating
                    if let notice {
                        self.noticed(notice)
                    }
                    self.update()
                    self.onNow(now)
                    self.onLive(now.live)
                }
                if muted != now.muted {
                    muted = now.muted
                    DispatchQueue.main.async { self.onMuteChanged() }
                }
            }
        }
    }

    /// Shows or hides the window as woofer is and Settings say: your
    /// words while you dictate, else a notice while there is one.
    private func update() {
        // The words are kept: they may come a moment before woofer says a
        // dictation started, and the last of each is "" anyway.
        guard enabled else {
            panel.hide()
            return
        }
        if dictating {
            panel.show(words)
        } else if let notice {
            panel.show(notice: notice)
        } else {
            panel.hide()
        }
    }

    /// Shows `notice` for `noticeSeconds`; the reason is logged, never
    /// the words.
    private func noticed(_ notice: Notice) {
        log("hud: nothing typed: \(notice.why)")
        self.notice = noticeLine(notice)
        letGo?.cancel()
        let letGo = DispatchWorkItem { [weak self] in
            self?.forget()
            self?.update()
        }
        self.letGo = letGo
        DispatchQueue.main.asyncAfter(deadline: .now() + noticeSeconds, execute: letGo)
    }

    /// Lets the notice go.
    private func forget() {
        letGo?.cancel()
        letGo = nil
        notice = nil
    }

    /// Follows `path` on speech's port while it answers, each message to
    /// `heard` on the main thread, `connected` told as it opens, by a
    /// ping, since nothing comes until something is heard, and as it goes.
    /// `/words` only while the window is on.
    private func feed(_ path: String, heard: @escaping (String) -> Void, connected: @escaping (Bool) -> Void) {
        feeds.async { [weak self] in
            guard let self, !self.stopped else { return }
            guard self.open || path != "/words", let port = self.client.status()?.speechPort,
                  let url = URL(string: "ws://127.0.0.1:\(port)\(path)")
            else {
                self.again(path, heard, connected)
                return
            }
            let socket = URLSession.shared.webSocketTask(with: url)
            self.sockets[path] = socket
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
                self.feeds.async { if self.sockets[path] === socket { self.sockets[path] = nil } }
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
