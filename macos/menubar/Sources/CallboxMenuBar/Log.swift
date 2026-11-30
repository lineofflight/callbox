import Foundation

/// One line to the log: stderr when run from a terminal, the unified
/// log always (`log show --predicate 'process == "CallboxMenuBar"'`).
/// Never a dictation's words.
func log(_ message: String) {
    NSLog("%@", message)
}
