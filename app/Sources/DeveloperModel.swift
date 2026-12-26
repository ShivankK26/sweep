import Foundation
import Observation
import SweepEngine

/// Caches of developer tools, and the tools that clean up by themselves.
@MainActor
@Observable
final class DeveloperModel {
    enum State {
        case idle
        case scanning
        case ready(DeveloperOverview)
        case failed(String)
    }

    /// What is known about an owner command.
    enum Check {
        /// The tool is being asked. Nothing is deleted.
        case asking
        case ready(OwnerCommand)
        case nothingToClean
        /// It cannot run now. Says why.
        case blocked(String)
        case running
        case done(String)
        case failed(String)
    }

    private(set) var state = State.idle
    /// Of the running scan.
    private(set) var progress: SmartScanProgress?
    /// Paths of items to clean. Only selectable ones.
    private(set) var selection: Set<String> = []
    /// Cleaning, restoring or looking again right now.
    private(set) var isWorking = false
    /// What the user is asked to confirm. Nothing moves before that.
    var request: CleanupRequest?
    /// How the last cleanup or undo went.
    private(set) var outcome: ActionOutcome?
    /// By rule.
    private(set) var checks: [String: Check] = [:]
    /// The command the user is asked to confirm. It cannot be undone.
    var command: OwnerCommand?

    @ObservationIgnored private let home: String
    @ObservationIgnored private var scan: SmartScan?
    @ObservationIgnored private var results: SmartScanResults?
    /// Tools are only asked for the latest one.
    @ObservationIgnored private var scans = 0

    init(home: URL = FileManager.default.homeDirectoryForCurrentUser) {
        self.home = home.path(percentEncoded: false)
    }

    var overview: DeveloperOverview? {
        if case .ready(let overview) = state { overview } else { nil }
    }

    var isRunningCommand: Bool {
        checks.values.contains { if case .running = $0 { true } else { false } }
    }

    /// While the engine changes something or scans, nothing else may start.
    var isBusy: Bool {
        if case .scanning = state { return true }
        return isWorking || isRunningCommand
    }

    // MARK: Looking

    /// Starts a read-only scan, then asks the installed tools what they would do.
    @discardableResult
    func start() -> Task<Void, Never>? {
        guard !isBusy else { return nil }
        scans += 1
        state = .scanning
        selection = []
        checks = [:]
        request = nil
        command = nil
        outcome = nil
        let scan = SmartScan(home: home)
        self.scan = scan
        let watching = Task {
            while !Task.isCancelled {
                progress = scan.progress()
                try? await Task.sleep(for: .milliseconds(150))
            }
        }
        return Task {
            let result = await look(scan)
            watching.cancel()
            progress = nil
            self.scan = nil
            switch result {
            case .success((let results, let overview)):
                self.results = results
                state = .ready(overview)
                await askTools()
            case .failure(SmartScanError.Cancelled):
                state = .idle
            case .failure(let error):
                state = .failed(error.plainMessage)
            }
        }
    }

    func cancel() {
        scan?.cancel()
    }

    private func look(
        _ scan: SmartScan
    ) async -> Result<(SmartScanResults, DeveloperOverview), any Error> {
        await engine {
            let results = try scan.run()
            return (results, results.developer())
        }
    }

    /// Looks again while the old list stays on the screen.
    private func lookAgain() async {
        let result = await look(SmartScan(home: home))
        guard case .success((let results, let overview)) = result else { return }
        self.results = results
        state = .ready(overview)
        selection.formIntersection(overview.allItems.filter(\.selectable).map(\.path))
    }

    /// Checks again what can be cleaned, because the user may have quit an app.
    func refresh() async {
        guard !isBusy, let results, overview != nil else { return }
        let result = await engine { results.developer() }
        guard !isBusy, results === self.results, case .success(let overview) = result else { return }
        state = .ready(overview)
        selection.formIntersection(overview.allItems.filter(\.selectable).map(\.path))
    }

    // MARK: Caches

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
        overview?.allItems.filter { selection.contains($0.path) } ?? []
    }

    /// Asks for confirmation with a fresh look at what is selected.
    func askToClean() async {
        guard !isBusy else { return }
        outcome = nil
        let before = selection.count
        await refresh()
        let items = selectedItems.sorted { $0.reclaimableBytes > $1.reclaimableBytes }
        if items.count < before {
            outcome = ActionOutcome(
                message: localized("\(counted(before - items.count, .item)) cannot be cleaned right now."))
        }
        if !items.isEmpty, !isBusy { request = CleanupRequest(items: items) }
    }

    /// Moves exactly the items that the user saw in the request.
    func clean(_ request: CleanupRequest) async {
        guard !isBusy, let results else { return }
        self.request = nil
        isWorking = true
        let result = await engine {
            try SmartCleanup(results: results, paths: request.items.map(\.path)).run()
        }
        outcome = switch result {
        case .success(let result): ActionOutcome(result)
        case .failure(let error): ActionOutcome(message: error.plainMessage)
        }
        await lookAgain()
        isWorking = false
    }

    /// Puts back what was just moved.
    func undo() async {
        guard !isBusy, let outcome else { return }
        isWorking = true
        self.outcome = await outcome.undo(home: home) ?? outcome
        await lookAgain()
        isWorking = false
    }

    func dismissOutcome() {
        outcome = nil
    }

    // MARK: Owner commands

    /// Asks every installed tool, one after the other, so that the list fills in.
    private func askTools() async {
        guard let results, let overview else { return }
        let scan = scans
        for tool in overview.tools where tool.worthAsking {
            await ask(tool.entry.ruleId, results)
            guard scan == scans else { return }
        }
    }

    /// Asks one tool again, e.g. after the user started it.
    func askAgain(_ tool: DeveloperCommand) async {
        guard !isBusy, let results else { return }
        await ask(tool.entry.ruleId, results)
    }

    private func ask(_ rule: String, _ results: SmartScanResults) async {
        if case .running = checks[rule] { return }
        checks[rule] = .asking
        let result = await engine { try results.checkCommand(ruleId: rule) }
        guard case .asking = checks[rule] else { return }
        switch result {
        case .success(let command):
            if command.blocked != nil, command.reclaimableBytes == 0 {
                checks[rule] = .nothingToClean
            } else if let why = command.blocked {
                checks[rule] = .blocked(why)
            } else {
                checks[rule] = .ready(command)
            }
        case .failure(let error):
            checks[rule] = .failed(error.plainMessage)
        }
    }

    /// Asks the user. The command was checked before, and is again before it runs.
    func askToRun(_ tool: DeveloperCommand) {
        guard !isBusy, case .ready(let command) = checks[tool.entry.ruleId] else { return }
        self.command = command
    }

    /// Runs one owner command. The engine refuses without the user's agreement.
    func run(_ command: OwnerCommand, userAgreed: Bool) async {
        guard !isBusy else { return }
        self.command = nil
        checks[command.ruleId] = .running
        let result = await engine { [home] in
            try runOwnerCommand(
                home: home, ruleId: command.ruleId, userAgreedToPermanentDeletion: userAgreed)
        }
        switch result {
        case .success(let result):
            let freed = result.freedBytes.map { localized("Freed \(fileSize($0))") } ?? localized("Freed space unknown")
            if let error = result.error {
                checks[command.ruleId] = .failed(localized("\(freed), but it failed: \(error)"))
            } else {
                checks[command.ruleId] = .done(localized("Done. \(freed) right away."))
            }
        case .failure(let error):
            checks[command.ruleId] = .failed(error.plainMessage)
        }
    }
}

extension DeveloperOverview {
    /// Of all caches.
    var allItems: [CleanupItem] { groups.flatMap(\.allItems) }

    var reclaimableBytes: UInt64 { groups.reduce(0) { $0 + $1.reclaimableBytes } }

    var installedTools: [DeveloperCommand] { tools.filter(\.installed) }

    var missingTools: [String] { tools.filter { !$0.installed }.map(\.tool) }
}

extension DeveloperCaches {
    /// Of all entries. `items` is only their number.
    var allItems: [CleanupItem] { entries.flatMap(\.entry.items) }

    /// A picture for the app, by what it is.
    var symbol: String {
        switch app {
        case "Xcode": "hammer"  // not localized: the name in the rules
        case "Simulator": "iphone"  // not localized: the name in the rules
        case "Docker": "shippingbox"  // not localized: the name in the rules
        case "Gradle", "JetBrains IDEs": "curlybraces"  // not localized: the name in the rules
        default: "archivebox"
        }
    }
}
