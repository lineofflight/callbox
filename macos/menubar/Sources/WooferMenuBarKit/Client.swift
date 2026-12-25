import Foundation

/// What a run of `woofer` came to.
public struct Outcome: Equatable {
    public let status: Int32
    public let stdout: String
    public let stderr: String

    public init(status: Int32, stdout: String, stderr: String) {
        self.status = status
        self.stdout = stdout
        self.stderr = stderr
    }
}

/// Runs `woofer` with some arguments. The app runs the binary; a test
/// answers from a script.
public protocol Runner {
    func run(_ arguments: [String]) -> Outcome
}

/// `woofer` at a path, run as a child process, its output collected. No
/// timeout: `woofer dictation on` may fetch a model first, and every call
/// is made off the main thread. `terminate` ends what runs, as quitting
/// does. Each run closes its pipes and drains what it autoreleased: the
/// thread that waits on `woofer now` never ends, so nothing else would.
public final class Shell: Runner {
    public let path: String
    private let lock = NSLock()
    private var running: Set<Process> = []

    public init(path: String) {
        self.path = path
    }

    public func run(_ arguments: [String]) -> Outcome {
        autoreleasepool { collect(arguments) }
    }

    private func collect(_ arguments: [String]) -> Outcome {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: path)
        process.arguments = arguments
        let out = Pipe()
        let err = Pipe()
        defer {
            for pipe in [out, err] {
                try? pipe.fileHandleForReading.close()
                try? pipe.fileHandleForWriting.close()
            }
        }
        process.standardOutput = out
        process.standardError = err
        process.standardInput = FileHandle.nullDevice
        do {
            try process.run()
        } catch {
            return Outcome(status: -1, stdout: "", stderr: "cannot run \(path): \(error.localizedDescription)")
        }
        lock.withLock { _ = running.insert(process) }
        defer { lock.withLock { _ = running.remove(process) } }
        // Both pipes drained, at once and before the wait, so a long
        // reply on either cannot fill it and stall the child.
        var stderr = Data()
        let drained = DispatchGroup()
        drained.enter()
        DispatchQueue.global().async {
            stderr = err.fileHandleForReading.readDataToEndOfFile()
            drained.leave()
        }
        let stdout = out.fileHandleForReading.readDataToEndOfFile()
        drained.wait()
        process.waitUntilExit()
        return Outcome(
            status: process.terminationStatus,
            stdout: String(decoding: stdout, as: UTF8.self),
            stderr: String(decoding: stderr, as: UTF8.self)
        )
    }

    /// Ends every run under way; each returns as it ends.
    public func terminate() {
        lock.withLock { running }.forEach { $0.terminate() }
    }
}

/// Why a run of `woofer` failed.
public struct WooferError: Error, Equatable {
    public let message: String
}

/// woofer, as the menu bar talks to it: each command by its arguments,
/// its output decoded, its failure as the one line `woofer` printed.
public final class Client {
    let runner: Runner
    /// Told why a read failed, since `status` and `history` answer with
    /// nothing then: the app logs it.
    public var failed: (String) -> Void = { _ in }

    public init(runner: Runner) {
        self.runner = runner
    }

    /// `woofer status --json`, or nil when it did not answer as JSON.
    public func status() -> Status? {
        read(["status", "--json"]) { try Status.decode($0) }
    }

    /// `woofer history --json`, or none when it did not answer as JSON.
    public func history() -> [Dictation] {
        read(["history", "--json"], Dictation.decode) ?? []
    }

    /// The command's stdout through `decode`, or nil, `failed` told why.
    private func read<T>(_ arguments: [String], _ decode: (String) throws -> T) -> T? {
        do {
            return try decode(try output(arguments))
        } catch {
            failed("woofer \(arguments.joined(separator: " ")): \(error)")
            return nil
        }
    }

    /// `woofer config get --json`.
    public func config() throws -> Config {
        try Config.decode(try output(["config", "get", "--json"]))
    }

    /// `woofer config set`: nil when written, else why not.
    public func set(_ change: Change) -> String? {
        failure(change.arguments)
    }

    public func copy(_ number: Int) -> String? {
        failure(["history", "copy", String(number)])
    }

    /// `woofer history clear`.
    public func deleteHistory() -> String? {
        failure(["history", "clear"])
    }

    /// `woofer mute` for `span`, or until unmuted without one.
    public func mute(_ span: String?) -> String? {
        failure(["mute"] + (span.map { [$0] } ?? []))
    }

    public func unmute() -> String? {
        failure(["unmute"])
    }

    /// `woofer start`, which waits while speech starts, fetching its
    /// model the first time.
    public func start() -> String? {
        failure(["start"])
    }

    /// `woofer stop`, then `woofer start`: the woofer beside the app in
    /// place of the one running.
    public func restart() -> String? {
        failure(["stop"]) ?? start()
    }

    /// `woofer dictation on` or `woofer dictation off`.
    public func dictation(on: Bool) -> String? {
        failure(["dictation", on ? "on" : "off"])
    }

    /// `woofer grant`: has the daemon show macOS's prompt for
    /// `permission`, so the grant is its own.
    public func ask(for permission: Permission) -> String? {
        failure(["grant", permission.rawValue])
    }

    /// `woofer live on` or `woofer live off`; it fails while dictation
    /// is off.
    public func live(on: Bool) -> String? {
        failure(["live", on ? "on" : "off"])
    }

    /// `woofer say --voice ID "Hi, I'm Name."`, as `woofer config` previews
    /// a voice.
    public func preview(voice id: String, name: String) -> String? {
        failure(["say", "--voice", id, "Hi, I'm \(name)."])
    }

    /// The command's stdout, or its error.
    private func output(_ arguments: [String]) throws -> String {
        let outcome = runner.run(arguments)
        if outcome.status != 0 {
            throw WooferError(message: message(outcome, arguments))
        }
        return outcome.stdout
    }

    /// Nil when the command succeeded, else its error.
    private func failure(_ arguments: [String]) -> String? {
        let outcome = runner.run(arguments)
        return outcome.status == 0 ? nil : message(outcome, arguments)
    }

    /// What `woofer` printed, without its `woofer: ` prefix; or, when it
    /// printed nothing, which command failed and how. Exit status 2 is
    /// clap refusing the arguments, which only a `woofer` from before
    /// these commands does.
    private func message(_ outcome: Outcome, _ arguments: [String]) -> String {
        if outcome.status == 2 {
            return "this Woofer is older than the menu bar; install Woofer again"
        }
        let said = outcome.stderr.trimmingCharacters(in: .whitespacesAndNewlines)
        if said.isEmpty {
            return "woofer \(arguments.joined(separator: " ")) failed (exit \(outcome.status))"
        }
        return said.hasPrefix("woofer: ") ? String(said.dropFirst("woofer: ".count)) : said
    }
}

extension WooferError: CustomStringConvertible {
    public var description: String { message }
}
