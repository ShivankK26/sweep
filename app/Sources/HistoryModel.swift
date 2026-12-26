import Foundation
import Observation
import SweepEngine

/// Past cleanups, and putting back what is still in the Trash.
@MainActor
@Observable
final class HistoryModel {
    enum State {
        case loading
        case loaded(HistoryOverview)
        case failed(String)
    }

    private(set) var state = State.loading
    /// The cleanups whose items are shown.
    private(set) var expanded: Set<String> = []
    private(set) var details: [String: HistoryDetail] = [:]
    /// Ids of items that can be restored.
    private(set) var selection: Set<String> = []
    /// What the user is asked to confirm. Nothing moves before that.
    var request: RestoreRequest?
    private(set) var isRestoring = false
    /// How the last restore went.
    private(set) var outcome: RestoreOutcome?

    @ObservationIgnored private let home: String
    /// Only the latest refresh may show its result.
    @ObservationIgnored private var refreshes = 0

    init(home: URL = FileManager.default.homeDirectoryForCurrentUser) {
        self.home = home.path(percentEncoded: false)
    }

    /// Looks again, because the user may have emptied the Trash in Finder.
    func refresh() async {
        refreshes += 1
        let refresh = refreshes
        // The first time, the latest cleanup that can be undone starts open.
        let open: Set<String>? = if case .loading = state { nil } else { expanded }
        let result = await engine { [home] in
            let overview = try historySessions(home: home)
            let first = overview.sessions.first { $0.restorableItems > 0 }?.id
            var details: [String: HistoryDetail] = [:]
            for id in open ?? Set([first].compactMap { $0 }) {
                details[id] = try? historySession(home: home, id: id)
            }
            return (overview, details)
        }
        guard refresh == refreshes else { return }
        switch result {
        case .success((let overview, let details)):
            state = .loaded(overview)
            if open == nil { expanded.formUnion(details.keys) }
            // One that was opened in the meantime keeps its items.
            self.details.merge(details) { _, new in new }
            forgetUnselectable()
        case .failure(let error):
            state = .failed(error.engineMessage)
        }
    }

    func toggle(_ session: HistorySession) async {
        if expanded.remove(session.id) == nil {
            expanded.insert(session.id)
            await load(session.id)
        }
    }

    func select(_ item: HistoryItem, _ isSelected: Bool) {
        if isSelected && item.restorable {
            selection.insert(item.id)
        } else {
            selection.remove(item.id)
        }
    }

    func selectedItems(of sessionID: String) -> [HistoryItem] {
        details[sessionID]?.items.filter { selection.contains($0.id) } ?? []
    }

    /// Asks for confirmation with a fresh list of what would be restored.
    func askToRestore(_ session: HistorySession, onlySelected: Bool) async {
        guard !isRestoring, let detail = await load(session.id) else { return }
        let items = detail.items.filter { item in
            item.restorable && (!onlySelected || selection.contains(item.id))
        }
        if items.isEmpty {
            outcome = RestoreOutcome(message: localized("There is nothing left to restore."), problems: [])
            await refresh()
        } else {
            request = RestoreRequest(sessionID: session.id, items: items)
        }
    }

    /// Restores exactly the items that the user saw in the request.
    func restore(_ request: RestoreRequest) async {
        guard !isRestoring else { return }
        isRestoring = true
        self.request = nil
        let result = await engine { [home] in
            try restoreItems(
                home: home, sessionId: request.sessionID, itemIds: request.items.map(\.id))
        }
        outcome = switch result {
        case .success(let items): RestoreOutcome(items)
        case .failure(let error): RestoreOutcome(message: error.engineMessage, problems: [])
        }
        isRestoring = false
        await refresh()
    }

    func dismissOutcome() {
        outcome = nil
    }

    @discardableResult
    private func load(_ id: String) async -> HistoryDetail? {
        let result = await engine { [home] in try historySession(home: home, id: id) }
        switch result {
        case .success(let detail):
            details[id] = detail
            forgetUnselectable()
            return detail
        case .failure(let error):
            outcome = RestoreOutcome(message: error.engineMessage, problems: [])
            return nil
        }
    }

    private func forgetUnselectable() {
        let restorable = details.values.flatMap(\.items).filter(\.restorable).map(\.id)
        selection.formIntersection(restorable)
    }
}

/// The engine blocks, so it must not run on the main thread.
func engine<T: Sendable>(
    _ work: @escaping @Sendable () throws -> T
) async -> Result<T, any Error> {
    await Task.detached(priority: .userInitiated) { Result { try work() } }.value
}

struct RestoreRequest: Identifiable {
    let sessionID: String
    let items: [HistoryItem]

    var id: String { sessionID }
    var bytes: UInt64 { items.reduce(0) { $0 + $1.allocatedBytes } }
}

struct RestoreOutcome {
    let message: String
    /// The items that stayed in the Trash.
    let problems: [RestoredItem]
    /// Whether everything is back.
    let isComplete: Bool

    init(message: String, problems: [RestoredItem]) {
        self.message = message
        self.problems = problems
        isComplete = false
    }

    init(_ items: [RestoredItem]) {
        problems = items.filter { !$0.isBack }
        isComplete = problems.isEmpty
        let back = items.count - problems.count
        message =
            isComplete
            ? localized("Restored \(counted(back, .item)).")
            : localized("Restored \(back) of \(counted(items.count, .item)).")
    }
}

struct HistoryDay: Identifiable {
    /// Midnight.
    let id: Date
    let sessions: [HistorySession]

    /// "Today", "Yesterday" or the date.
    var title: String {
        let formatter = DateFormatter()
        formatter.dateStyle = .full
        formatter.timeStyle = .none
        formatter.doesRelativeDateFormatting = true
        return formatter.string(from: id)
    }
}

extension HistoryOverview {
    /// The cleanups by day, newest first.
    func days(in calendar: Calendar = .current) -> [HistoryDay] {
        Dictionary(grouping: sessions) { calendar.startOfDay(for: $0.date) }
            .map { HistoryDay(id: $0.key, sessions: $0.value) }
            .sorted { $0.id > $1.id }
    }

    var restorableBytes: UInt64 { sessions.reduce(0) { $0 + $1.restorableBytes } }

    /// By commands. `nil` when none of them knows.
    var freedBytes: UInt64? {
        sessions.compactMap(\.freedBytes).reduce(nil) { ($0 ?? 0) + $1 }
    }
}

extension HistorySession {
    var date: Date { Date(timeIntervalSince1970: Double(atUnixMs) / 1000) }

    /// Otherwise only owner commands ran or processes ended, which nothing can undo.
    var isUndoable: Bool { items > 0 }

    var title: String { apps.joined(separator: ", ") }

    var summary: String {
        var parts: [String] = []
        if items > 0 {
            parts.append("\(counted(Int(items), .item)), \(fileSize(allocatedBytes))")
        }
        if commands > 0 {
            let freed = freedBytes.map { localized("freed \(fileSize($0))") } ?? localized("freed space unknown")
            parts.append("\(counted(Int(commands), .command)), \(freed)")
        }
        if processes > 0 { parts.append(localized("\(counted(Int(processes), .process)) asked to end")) }
        return parts.joined(separator: " · ")
    }

    var badge: String {
        if !isUndoable {
            localized("Not undoable")
        } else if restorableItems == items {
            localized("Can be restored")
        } else if restorableItems > 0 {
            localized("\(restorableItems) of \(items) can be restored")
        } else if restoredItems == items {
            localized("Restored")
        } else {
            localized("Nothing to restore")
        }
    }
}

extension HistoryItemStatus {
    static let all: [HistoryItemStatus] = [.inTrash, .blocked, .restored, .gone, .unknown]

    var title: String {
        switch self {
        case .inTrash: localized("In the Trash")
        case .blocked: localized("Blocked")
        case .restored: localized("Restored")
        case .gone: localized("No longer in the Trash")
        case .unknown: localized("Unknown")
        }
    }

    var symbol: String {
        switch self {
        case .inTrash: "trash"
        case .blocked: "exclamationmark.triangle"
        case .restored: "arrow.uturn.backward"
        case .gone: "trash.slash"
        case .unknown: "questionmark.circle"
        }
    }
}

extension Error {
    /// The engine's own words, without the name of the error.
    fileprivate var engineMessage: String {
        guard let error = self as? HistoryError else { return localizedDescription }
        return switch error {
        case .Busy(let message), .UnknownId(let message), .AlreadyRestored(let message),
            .NotUndoable(let message), .Unavailable(let message):
            message.prefix(1).uppercased() + message.dropFirst()
        }
    }
}

/// Decimal units, like Finder.
func fileSize(_ bytes: UInt64) -> String {
    Int64(clamping: bytes).formatted(.byteCount(style: .file, spellsOutZero: false))
}
