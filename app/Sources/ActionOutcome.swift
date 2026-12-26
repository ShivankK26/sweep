import Foundation
import SweepEngine

/// How a cleanup in the Developer, AI Models, Security Audit or Duplicates & Large Files
/// screen went, in words.
struct ActionOutcome: Sendable {
    let message: String
    var isGood = false
    /// What stayed, and why.
    var stayed: [StayedItem] = []
    /// Set if this can be undone right here.
    var sessionID: String?

    init(message: String, isGood: Bool = false) {
        self.message = message
        self.isGood = isGood
    }

    init(_ result: CleanupResult) {
        let outcome = CleanupOutcome(result)
        message = outcome.movedAnything
            ? "\(outcome.title). \(CleanupOutcome.spaceNote)"
            : Self.sentence(outcome.title, stopped: result.stopped)
        isGood = outcome.isComplete
        stayed = result.stayed
        sessionID = result.sessionId
    }

    init(_ result: ModelRemovalResult) {
        var parts: [String] = []
        if result.movedItems > 0 {
            parts.append(
                "\(fileSize(result.movedBytes)) moved to the Trash. \(CleanupOutcome.spaceNote)")
        }
        if result.deletedModels > 0 {
            let freed = result.freedBytes.map { ", \(fileSize($0)) free now" } ?? ""
            parts.append("\(counted(Int(result.deletedModels), "model")) deleted for good\(freed).")
        }
        if parts.isEmpty { parts.append("Nothing was removed.") }
        if let stopped = result.stopped { parts.append("Stopped early: \(stopped).") }
        message = parts.joined(separator: " ")
        isGood =
            result.stayed.isEmpty && result.stopped == nil
            && result.movedItems + result.deletedModels > 0
        stayed = result.stayed
        sessionID = result.sessionId
    }

    private static func sentence(_ title: String, stopped: String?) -> String {
        stopped.map { "\(title): \($0)." } ?? "\(title)."
    }

    /// Puts everything back that this moved, like History & Undo does.
    func undo(home: String) async -> ActionOutcome? {
        guard let sessionID else { return nil }
        let result = await engine { try restoreSession(home: home, id: sessionID) }
        switch result {
        case .success(let items):
            let problems = items.filter { !$0.isBack }
            var outcome = ActionOutcome(
                message: problems.isEmpty
                    ? "Everything is back where it was."
                    : "\(counted(problems.count, "item")) could not be put back.",
                isGood: problems.isEmpty)
            outcome.stayed = problems.map {
                StayedItem(path: $0.originalPath, reason: $0.message, failed: true)
            }
            return outcome
        case .failure(let error):
            return ActionOutcome(message: error.plainMessage)
        }
    }
}

extension Error {
    /// The engine's own words, without the name of the error.
    var plainMessage: String {
        let message =
            switch self as any Error {
            case SmartScanError.Busy(let message), SmartScanError.Refused(let message),
                SmartScanError.Unavailable(let message), SmartScanError.Cancelled(let message),
                ModelsError.Busy(let message), ModelsError.Refused(let message),
                ModelsError.Unavailable(let message), ModelsError.Cancelled(let message),
                MalwareError.Busy(let message), MalwareError.Refused(let message),
                MalwareError.Unavailable(let message), MalwareError.Cancelled(let message),
                PickedFilesError.Busy(let message), PickedFilesError.Refused(let message),
                PickedFilesError.Unavailable(let message),
                PickedFilesError.Cancelled(let message),
                PrivacyError.Busy(let message), PrivacyError.Refused(let message),
                PrivacyError.Unavailable(let message),
                HistoryError.Busy(let message), HistoryError.UnknownId(let message),
                HistoryError.AlreadyRestored(let message), HistoryError.NotUndoable(let message),
                HistoryError.Unavailable(let message), EngineError.Command(let message),
                EngineError.Scan(let message), EngineError.Journal(let message),
                EngineError.Catalog(let message), EngineError.Memory(let message):
                message
            default: localizedDescription
            }
        return message.prefix(1).uppercased() + message.dropFirst()
    }
}

/// "3 days ago" for a time from the engine.
func timeAgo(_ unixMs: UInt64) -> String {
    let date = Date(timeIntervalSince1970: Double(unixMs) / 1000)
    return date > .now ? "just now" : date.formatted(.relative(presentation: .named))
}
