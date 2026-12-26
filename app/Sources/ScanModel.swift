import Foundation
import Observation
import SweepEngine

/// Smart Scan from start to finish: look, choose, confirm, and move to the Trash.
@MainActor
@Observable
final class ScanModel {
    enum State {
        case idle
        case scanning
        /// The user chooses from the `preview`.
        case choosing
        case cleaning
        case finished(CleanupOutcome)
        case failed(String)
    }

    private(set) var state = State.idle
    /// Of the running scan or cleanup.
    private(set) var progress: SmartScanProgress?
    private(set) var preview: CleanupPreview?
    /// Paths of items to clean. Only selectable ones.
    private(set) var selection: Set<String> = []
    /// What the user is asked to confirm. Nothing moves before that.
    var request: CleanupRequest?
    /// Why a cleanup did not start.
    private(set) var notice: String?

    /// The owner command the user is asked to confirm. It cannot be undone.
    var command: OwnerCommand?
    /// The rule whose command is being checked or runs right now.
    private(set) var busyCommand: String?
    /// How commands went, by rule.
    private(set) var commandNotes: [String: CommandNote] = [:]

    @ObservationIgnored private let home: String
    @ObservationIgnored private var scan: SmartScan?
    @ObservationIgnored private var cleanup: SmartCleanup?
    @ObservationIgnored private var results: SmartScanResults?

    init(home: URL = FileManager.default.homeDirectoryForCurrentUser) {
        self.home = home.path(percentEncoded: false)
    }

    /// While the engine works, nothing else may start.
    var isBusy: Bool {
        switch state {
        case .scanning, .cleaning: true
        default: busyCommand != nil
        }
    }

    /// Starts a read-only scan unless something is running already.
    @discardableResult
    func start() -> Task<Void, Never>? {
        guard !isBusy else { return nil }
        forget()
        state = .scanning
        let scan = SmartScan(home: home)
        self.scan = scan
        let watching = follow { scan.progress() }
        return Task {
            let result = await engine {
                let results = try scan.run()
                return (results, results.preview())
            }
            watching.cancel()
            progress = nil
            self.scan = nil
            switch result {
            case .success((let results, let preview)):
                self.results = results
                self.preview = preview
                selection = Set(preview.items.filter(\.preselected).map(\.path))
                state = .choosing
            case .failure(SmartScanError.Cancelled):
                state = .idle
            case .failure(let error):
                state = .failed(error.scanMessage)
            }
        }
    }

    /// Stops the scan, or the cleanup before its next item.
    func cancel() {
        scan?.cancel()
        cleanup?.cancel()
    }

    /// Back to the start. The next scan looks at everything again.
    func finish() {
        guard !isBusy else { return }
        forget()
        state = .idle
    }

    private func forget() {
        results = nil
        preview = nil
        selection = []
        request = nil
        command = nil
        commandNotes = [:]
        notice = nil
        progress = nil
    }

    private func follow(_ look: @escaping @Sendable () -> SmartScanProgress) -> Task<Void, Never> {
        Task {
            while !Task.isCancelled {
                progress = look()
                try? await Task.sleep(for: .milliseconds(150))
            }
        }
    }

    /// Checks again what can be cleaned, because the user may have quit an app.
    func refresh() async {
        guard case .choosing = state, let results else { return }
        let preview = await engine { results.preview() }
        // Another scan may have started in the meantime.
        guard case .choosing = state, results === self.results,
            case .success(let preview) = preview
        else { return }
        self.preview = preview
        selection.formIntersection(preview.items.filter(\.selectable).map(\.path))
    }

    // MARK: Choosing

    func select(_ items: [CleanupItem], _ isSelected: Bool) {
        let paths = items.filter(\.selectable).map(\.path)
        if isSelected {
            selection.formUnion(paths)
        } else {
            selection.subtract(paths)
        }
    }

    func amountSelected(of items: [CleanupItem]) -> SelectedAmount {
        let selectable = items.filter(\.selectable)
        let selected = selectable.count(where: { selection.contains($0.path) })
        if selected == 0 { return .none }
        return selected == selectable.count ? .all : .some
    }

    var selectedItems: [CleanupItem] {
        preview?.items.filter { selection.contains($0.path) } ?? []
    }

    var selectedBytes: UInt64 { selectedItems.reduce(0) { $0 + $1.reclaimableBytes } }

    // MARK: Cleaning

    /// Asks for confirmation with a fresh look at what is selected.
    func askToClean() async {
        guard !isBusy else { return }
        notice = nil
        let before = selection.count
        await refresh()
        guard case .choosing = state, request == nil else { return }
        let items = selectedItems.sorted { $0.reclaimableBytes > $1.reclaimableBytes }
        if items.count < before {
            notice =
                localized("\(counted(before - items.count, .item)) cannot be cleaned right now, see below.")
        }
        if !items.isEmpty { request = CleanupRequest(items: items) }
    }

    /// Moves exactly the items that the user saw in the request.
    func clean(_ request: CleanupRequest) async {
        guard !isBusy, let results else { return }
        self.request = nil
        notice = nil
        state = .cleaning
        let cleanup = SmartCleanup(results: results, paths: request.items.map(\.path))
        self.cleanup = cleanup
        let watching = follow { cleanup.progress() }
        let result = await engine { try cleanup.run() }
        watching.cancel()
        progress = nil
        self.cleanup = nil
        switch result {
        case .success(let result):
            state = .finished(CleanupOutcome(result))
        case .failure(let error):
            // Nothing moved, so the user can try again.
            notice = error.scanMessage
            state = .choosing
        }
    }

    // MARK: Owner commands

    /// Asks the tool what it would do, then asks the user.
    func askToRun(_ entry: CleanupEntry) async {
        guard !isBusy, case .choosing = state, entry.command != nil, let results else { return }
        busyCommand = entry.ruleId
        commandNotes[entry.ruleId] = nil
        let result = await engine { try results.checkCommand(ruleId: entry.ruleId) }
        busyCommand = nil
        switch result {
        case .success(let command):
            if let blocked = command.blocked {
                note(entry.ruleId, localized("Cannot run: \(blocked)."))
            } else {
                self.command = command
            }
        case .failure(let error):
            note(entry.ruleId, error.scanMessage)
        }
    }

    /// Runs one owner command. The engine refuses without the user's agreement.
    func run(_ command: OwnerCommand, userAgreed: Bool) async {
        guard !isBusy else { return }
        busyCommand = command.ruleId
        self.command = nil
        let result = await engine { [home] in
            try runOwnerCommand(
                home: home, ruleId: command.ruleId, userAgreedToPermanentDeletion: userAgreed)
        }
        busyCommand = nil
        switch result {
        case .success(let result):
            let freed = result.freedBytes.map { localized("Freed \(fileSize($0))") } ?? localized("Freed space unknown")
            if let error = result.error {
                note(command.ruleId, localized("\(freed), but it failed: \(error)"))
            } else {
                commandNotes[command.ruleId] = CommandNote(
                    text: localized("Done. \(freed) right away."), isDone: true)
            }
        case .failure(let error):
            note(command.ruleId, error.scanMessage)
        }
    }

    private func note(_ ruleID: String, _ text: String) {
        commandNotes[ruleID] = CommandNote(text: text, isDone: false)
    }
}

enum SelectedAmount {
    case none, some, all
}

struct CommandNote {
    let text: String
    /// Then there is nothing left to run.
    let isDone: Bool
}

struct CleanupRequest: Identifiable {
    /// The largest first.
    let items: [CleanupItem]

    let id = UUID()
    var bytes: UInt64 { items.reduce(0) { $0 + $1.reclaimableBytes } }
}

/// The result of a cleanup, in words.
struct CleanupOutcome {
    /// On every screen that moves something to the Trash.
    static let spaceNote = localized("The space returns when the Trash is emptied.")

    let result: CleanupResult

    init(_ result: CleanupResult) {
        self.result = result
    }

    var movedAnything: Bool { result.movedItems > 0 }

    /// Whether everything the user chose is in the Trash.
    var isComplete: Bool {
        movedAnything && result.stayed.isEmpty && result.stopped == nil
    }

    var title: String {
        movedAnything ? localized("\(fileSize(result.movedBytes)) moved to the Trash") : localized("Nothing was moved")
    }

    var detail: String {
        var parts: [String] = []
        if movedAnything { parts.append(localized("\(counted(Int(result.movedItems), .item)) moved.")) }
        if !result.stayed.isEmpty {
            parts.append(localized("\(counted(result.stayed.count, .item)) stayed in place."))
        }
        if result.notReached > 0 {
            parts.append(localized("\(counted(Int(result.notReached), .item)) not reached."))
        }
        return parts.joined(separator: " ")
    }
}

extension SmartScanProgress {
    /// From 0 to 1. Searching is much faster than measuring.
    var fraction: Double {
        let part = total == 0 ? 0 : Double(done) / Double(total)
        return switch phase {
        case .starting: 0
        case .searching: 0.1 * part
        case .measuring: 0.1 + 0.9 * part
        case .moving: part
        }
    }

    var title: String {
        switch phase {
        case .starting: localized("Starting…")
        case .searching: localized("Looking for caches and logs…")
        case .measuring: localized("Measuring what was found…")
        case .moving: localized("Moving to the Trash…")
        }
    }
}

extension CleanupPreview {
    /// All items of all tiers.
    var items: [CleanupItem] { tiers.flatMap(\.groups).flatMap(\.allItems) }

    var isEmpty: Bool { tiers.allSatisfy(\.groups.isEmpty) }

    /// Whether there is anything the user could choose or run.
    var offersSomething: Bool {
        tiers.contains { $0.actionable && !$0.groups.isEmpty }
    }
}

extension CleanupGroup {
    /// Of all entries. `items` is only their number.
    var allItems: [CleanupItem] { entries.flatMap(\.items) }
}

extension CleanupEntry {
    /// Says so when the size is not exact.
    var sizeText: String {
        guard let reclaimableBytes else { return localized("Size unknown") }
        let bytes = fileSize(reclaimableBytes)
        return switch (complete, upperBound) {
        case (true, false): bytes
        case (true, true): localized("up to \(bytes)")
        case (false, false): localized("at least \(bytes)")
        case (false, true): localized("about \(bytes)")
        }
    }

    /// Why nothing in it can be chosen right now, if it is the same for all items.
    var blockedBecause: String? {
        if let keptBecause { return keptBecause }
        guard let first = items.first?.keptBecause,
            items.allSatisfy({ $0.keptBecause == first })
        else { return nil }
        return first
    }
}

extension SafetyTier {
    var title: String {
        switch self {
        case .safest: localized("Safest")
        case .checkFirst: localized("Check first")
        case .personal: localized("Personal")
        case .keep: localized("Keep")
        }
    }

    var detail: String {
        switch self {
        case .safest: localized("Rebuildable and not in use. Selected for you.")
        case .checkFirst: localized("Probably fine, but look at it. Never selected for you.")
        case .personal: localized("Your data, for review only. Sweep does not clean it.")
        case .keep: localized("Has to stay. Listed so that you know why.")
        }
    }

    var symbol: String {
        switch self {
        case .safest: "checkmark.shield"
        case .checkFirst: "eye"
        case .personal: "person"
        case .keep: "lock"
        }
    }

    static let all: [SafetyTier] = [.safest, .checkFirst, .personal, .keep]
}

extension CleanupCategory {
    var title: String {
        switch self {
        case .browsers: localized("Browsers")
        case .developer: localized("Developer")
        case .aiModels: localized("AI Models")
        case .system: localized("System")
        }
    }

    var symbol: String {
        switch self {
        case .browsers: "globe"
        case .developer: "hammer"
        case .aiModels: "brain"
        case .system: "gearshape"
        }
    }

    static let all: [CleanupCategory] = [.browsers, .developer, .aiModels, .system]
}

extension Error {
    /// The engine's own words, without the name of the error.
    fileprivate var scanMessage: String {
        let message =
            switch self as any Error {
            case SmartScanError.Busy(let message), SmartScanError.Refused(let message),
                SmartScanError.Unavailable(let message), EngineError.Command(let message),
                EngineError.Scan(let message), EngineError.Journal(let message),
                EngineError.Catalog(let message):
                message
            default: localizedDescription
            }
        return message.prefix(1).uppercased() + message.dropFirst()
    }
}
