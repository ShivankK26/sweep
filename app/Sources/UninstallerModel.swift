import Foundation
import Observation
import SweepEngine

/// Installed apps, what they leave behind, and removing both.
@MainActor
@Observable
final class UninstallerModel {
    enum State<Value> {
        case loading
        case loaded(Value)
        case failed(String)

        var value: Value? {
            if case .loaded(let value) = self { value } else { nil }
        }
    }

    private(set) var apps = State<InstalledApps>.loading
    /// By path. Missing until the app was measured.
    private(set) var sizes: [String: AppSize] = [:]
    var search = ""

    private(set) var selectedApp: String?
    private(set) var leftovers = State<AppLeftovers>.loading
    private(set) var orphans = State<OrphanList>.loading
    /// Paths of leftovers to remove, on both lists.
    private var chosen: Set<String> = []

    /// What the user is asked to confirm. Nothing moves before that.
    var request: RemovalRequest?
    /// While the engine prepares, removes or restores something.
    private(set) var isBusy = false
    private(set) var outcome: RemovalOutcome?

    @ObservationIgnored private let home: String
    @ObservationIgnored private var measuring: Task<Void, Never>?

    init(home: URL = FileManager.default.homeDirectoryForCurrentUser) {
        self.home = home.path(percentEncoded: false)
    }

    /// The apps that match the search.
    var shownApps: [InstalledApp] {
        let all = apps.value?.apps ?? []
        let text = search.trimmingCharacters(in: .whitespaces)
        guard !text.isEmpty else { return all }
        return all.filter { app in
            app.name.localizedCaseInsensitiveContains(text)
                || app.bundleId?.localizedCaseInsensitiveContains(text) == true
        }
    }

    func refresh() async {
        switch await engine({ [home] in try installedApps(home: home) }) {
        case .success(let found):
            apps = .loaded(found)
            if let selectedApp, !found.apps.contains(where: { $0.path == selectedApp }) {
                await select(nil)
            }
            measure(found.apps.map(\.path))
        case .failure(let error):
            apps = .failed(error.removalMessage)
        }
    }

    /// One after the other, because each one reads a lot from the disk.
    private func measure(_ paths: [String]) {
        measuring?.cancel()
        measuring = Task { [weak self] in
            for path in paths where self != nil {
                let size = await Task.detached(priority: .utility) {
                    installedAppSize(path: path)
                }.value
                if Task.isCancelled { return }
                self?.sizes[path] = size
            }
        }
    }

    func select(_ path: String?) async {
        selectedApp = path
        chosen.subtract(leftovers.value?.items.map(\.path) ?? [])
        leftovers = .loading
        guard let path else { return }
        let result = await engine { [home] in try appLeftovers(home: home, appPath: path) }
        // The user may have picked another app in the meantime.
        guard selectedApp == path else { return }
        switch result {
        case .success(let found):
            leftovers = .loaded(found)
            chosen.formUnion(found.items.filter(\.preselected).map(\.path))
        case .failure(let error):
            leftovers = .failed(error.removalMessage)
        }
    }

    func findOrphans() async {
        switch await engine({ [home] in try orphanedLeftovers(home: home) }) {
        case .success(let found):
            orphans = .loaded(found)
        case .failure(let error):
            orphans = .failed(error.removalMessage)
        }
    }

    func isChosen(_ item: AppLeftover) -> Bool {
        chosen.contains(item.path)
    }

    var chosenLeftovers: [AppLeftover] { leftovers.value?.items.filter(isChosen) ?? [] }

    var chosenOrphans: [AppLeftover] {
        orphans.value?.groups.flatMap(\.items).filter(isChosen) ?? []
    }

    /// What has to stay cannot be chosen.
    func choose(_ item: AppLeftover, _ isChosen: Bool) {
        if isChosen && item.blocked == nil {
            chosen.insert(item.path)
        } else {
            chosen.remove(item.path)
        }
    }

    /// Asks the engine what would happen, then the user.
    func askToUninstall() async {
        guard let app = leftovers.value?.app, !isBusy else { return }
        let paths = chosenLeftovers.map(\.path)
        await prepare(app: app) { [home] in
            try previewUninstall(home: home, appPath: app.path, leftoverPaths: paths)
        }
    }

    func askToRemoveOrphans() async {
        let paths = chosenOrphans.map(\.path)
        guard !paths.isEmpty, !isBusy else { return }
        await prepare(app: nil) { [home] in try previewOrphanRemoval(home: home, paths: paths) }
    }

    private func prepare(
        app: InstalledApp?, _ preview: @escaping @Sendable () throws -> RemovalPreview
    ) async {
        isBusy = true
        defer { isBusy = false }
        outcome = nil
        switch await engine(preview) {
        case .success(let preview):
            if let refusal = preview.refusal {
                outcome = RemovalOutcome(problem: localized("\(app?.name ?? localized("This")) stays: \(refusal)."))
            } else {
                request = RemovalRequest(app: app, preview: preview)
            }
        case .failure(let error):
            outcome = RemovalOutcome(problem: error.removalMessage)
        }
    }

    /// Removes exactly what the user saw in the request.
    func remove(_ request: RemovalRequest) async {
        guard !isBusy else { return }
        isBusy = true
        self.request = nil
        let app = request.app?.path
        let leftovers = request.preview.paths.filter { $0 != app }
        let result = await engine { [home] in
            if let app {
                try uninstallApp(home: home, appPath: app, leftoverPaths: leftovers)
            } else {
                try removeOrphans(home: home, paths: leftovers)
            }
        }
        outcome = switch result {
        case .success(let result): RemovalOutcome(result, app: request.app)
        case .failure(let error): RemovalOutcome(problem: error.removalMessage)
        }
        isBusy = false
        await lookAgain()
    }

    /// Puts back what the last removal moved to the Trash.
    func undo() async {
        guard let session = outcome?.sessionID, !isBusy else { return }
        isBusy = true
        let result = await engine { [home] in try restoreSession(home: home, id: session) }
        outcome = switch result {
        case .success(let items): RemovalOutcome(restored: items)
        case .failure(let error): RemovalOutcome(problem: error.removalMessage)
        }
        isBusy = false
        await lookAgain()
    }

    func dismissOutcome() {
        outcome = nil
    }

    private func lookAgain() async {
        await refresh()
        if let selectedApp { await select(selectedApp) }
        if orphans.value != nil { await findOrphans() }
    }
}

struct RemovalRequest: Identifiable {
    /// `nil` for files of apps that are gone.
    let app: InstalledApp?
    let preview: RemovalPreview

    var id: String { preview.paths.joined(separator: "\n") }

    var title: String {
        if let app {
            localized("Uninstall \(app.name)?")
        } else {
            localized("Remove \(counted(preview.paths.count, .item))?")
        }
    }
}

struct RemovalOutcome {
    let message: String
    /// What stayed where it is, and why.
    let kept: [KeptItem]
    /// For undoing. `nil` if there is nothing to undo.
    let sessionID: String?
    let isComplete: Bool
    /// The app itself could not be moved.
    let isAppStuck: Bool

    init(problem: String) {
        message = problem.prefix(1).uppercased() + problem.dropFirst()
        kept = []
        sessionID = nil
        isComplete = false
        isAppStuck = false
    }

    init(_ result: RemovalResult, app: InstalledApp?) {
        let moved = result.movedPaths.count
        kept = result.kept
        isAppStuck = app != nil && moved == 0
        isComplete = result.kept.isEmpty && result.stopped == nil
        sessionID = moved > 0 ? result.sessionId : nil
        var parts: [String] = []
        if moved > 0 {
            if let app { parts.append(localized("Uninstalled \(app.name).")) }
            parts.append(
                localized("\(counted(moved, .item)), \(fileSize(result.movedBytes)), moved to the Trash."))
        }
        if let stopped = result.stopped { parts.append(stopped) }
        if parts.isEmpty { parts.append(localized("Nothing was moved.")) }
        message = parts.joined(separator: " ")
    }

    init(restored items: [RestoredItem]) {
        let problems = items.filter { !$0.isBack }
        kept = problems.map { KeptItem(path: $0.originalPath, reason: $0.message) }
        sessionID = nil
        isComplete = problems.isEmpty
        isAppStuck = false
        message =
            isComplete
            ? localized("Restored \(counted(items.count, .item)).")
            : localized("Restored \(items.count - problems.count) of \(counted(items.count, .item)).")
    }
}

struct LeftoverGroup: Identifiable {
    let location: String
    let items: [AppLeftover]

    var id: String { location }
}

extension AppLeftovers {
    /// The items by location, in the order of the engine.
    var groups: [LeftoverGroup] {
        var order: [String] = []
        for item in items where !order.contains(item.location) { order.append(item.location) }
        return order.map { location in
            LeftoverGroup(location: location, items: items.filter { $0.location == location })
        }
    }
}

extension AppSize {
    var text: String {
        complete ? fileSize(reclaimableBytes) : localized("at least \(fileSize(reclaimableBytes))")
    }
}

extension MatchConfidence {
    static let inOrder: [MatchConfidence] = [.exact, .related, .nameOnly]

    var title: String {
        switch self {
        case .exact: localized("Exact")
        case .related: localized("Related")
        case .nameOnly: localized("Name only")
        }
    }

    var symbol: String {
        switch self {
        case .exact: "checkmark.seal"
        case .related: "link"
        case .nameOnly: "questionmark.circle"
        }
    }
}

extension Error {
    /// The engine's own words, without the name of the error.
    fileprivate var removalMessage: String {
        switch self as any Error {
        case AppRemovalError.Busy(let message), AppRemovalError.Refused(let message),
            AppRemovalError.Unavailable(let message), HistoryError.Busy(let message),
            HistoryError.UnknownId(let message), HistoryError.AlreadyRestored(let message),
            HistoryError.NotUndoable(let message), HistoryError.Unavailable(let message):
            message
        default: localizedDescription
        }
    }
}
