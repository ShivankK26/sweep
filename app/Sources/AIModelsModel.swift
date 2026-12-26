import Foundation
import Observation
import SweepEngine

/// AI models on this Mac, and removing the ones the user picks.
@MainActor
@Observable
final class AIModelsModel {
    enum State {
        case loading
        case ready([AiModelStore])
        case failed(String)
    }

    private(set) var state = State.loading
    /// Ids of models. Only those that Sweep may remove.
    private(set) var selection: Set<String> = []
    /// What the user is asked to confirm. Nothing goes before that.
    var request: ModelRequest?
    /// Looking, checking, removing or restoring right now.
    private(set) var isWorking = false
    private(set) var outcome: ActionOutcome?

    @ObservationIgnored private let home: String
    @ObservationIgnored private var library: ModelLibrary?

    init(home: URL = FileManager.default.homeDirectoryForCurrentUser) {
        self.home = home.path(percentEncoded: false)
    }

    var stores: [AiModelStore] {
        if case .ready(let stores) = state { stores } else { [] }
    }

    /// Looks for models. Only looks, and keeps an old list on the screen meanwhile.
    func refresh() async {
        guard !isWorking else { return }
        isWorking = true
        await look()
        isWorking = false
    }

    private func look() async {
        let result = await engine { [home] in
            let library = try ModelSearch(home: home).run()
            return (library, library.stores())
        }
        switch result {
        case .success((let library, let stores)):
            self.library = library
            state = .ready(stores)
            let removable = stores.flatMap(\.models).filter(\.canBeRemoved).map(\.id)
            selection.formIntersection(removable)
        case .failure(let error):
            library = nil
            selection = []
            state = .failed(error.plainMessage)
        }
    }

    func select(_ model: AiModel, _ isSelected: Bool) {
        if isSelected && model.canBeRemoved {
            selection.insert(model.id)
        } else {
            selection.remove(model.id)
        }
    }

    var selectedModels: [AiModel] {
        stores.flatMap(\.models).filter { selection.contains($0.id) }
    }

    /// Checks the selected models, then asks the user to confirm. Changes nothing.
    func askToRemove() async {
        guard !isWorking, let library, !selection.isEmpty else { return }
        isWorking = true
        outcome = nil
        let ids = selectedModels.map(\.id)
        let result = await engine { try ModelRequest(library.plan(ids: ids)) }
        isWorking = false
        switch result {
        case .success(let request) where request.isEmpty:
            var outcome = ActionOutcome(message: localized("Nothing can be removed right now."))
            outcome.stayed = request.staying
            self.outcome = outcome
        case .success(let request):
            self.request = request
        case .failure(let error):
            outcome = ActionOutcome(message: error.plainMessage)
        }
    }

    /// Removes exactly what the user saw in the request. The engine refuses to delete
    /// for good without the user's agreement.
    func remove(_ request: ModelRequest, userAgreed: Bool) async {
        guard !isWorking, let library else { return }
        isWorking = true
        self.request = nil
        let result = await engine {
            try library.remove(
                plan: request.plan, userAgreedToPermanentDeletion: userAgreed)
        }
        outcome = switch result {
        case .success(let result): ActionOutcome(result)
        case .failure(let error): ActionOutcome(message: error.plainMessage)
        }
        await look()
        isWorking = false
    }

    /// Puts back what was just moved to the Trash.
    func undo() async {
        guard !isWorking, let outcome else { return }
        isWorking = true
        self.outcome = await outcome.undo(home: home) ?? outcome
        await look()
        isWorking = false
    }

    func dismissOutcome() {
        outcome = nil
    }
}

struct ModelRequest: Identifiable, Sendable {
    fileprivate let plan: ModelRemovalPlan
    /// Go to the Trash.
    let folders: [ModelFolder]
    /// Delete for good.
    let commands: [ModelCommand]
    /// Selected, but cannot go right now.
    let staying: [StayedItem]
    let id = UUID()

    fileprivate init(_ plan: ModelRemovalPlan) {
        self.plan = plan
        folders = plan.folders()
        commands = plan.commands()
        staying = plan.staying()
    }

    var isEmpty: Bool { folders.isEmpty && commands.isEmpty }
    var folderBytes: UInt64 { folders.reduce(0) { $0 + $1.reclaimableBytes } }

    var title: String {
        let models = folders.count(where: { $0.model != nil }) + commands.count
        return localized("Remove \(counted(models, .model))?")
    }

    var action: String {
        if commands.isEmpty { return localized("Move to Trash") }
        return folders.isEmpty ? localized("Delete for Good") : localized("Remove")
    }
}

extension AiModel {
    /// The engine decides, and checks again before anything happens.
    var canBeRemoved: Bool { keptBecause == nil }

    var sizeText: String {
        complete ? fileSize(allocatedBytes) : localized("at least \(fileSize(allocatedBytes))")
    }

    /// Only if it gives back less than its size.
    var sharedText: String? {
        guard complete, reclaimableBytes < allocatedBytes else { return nil }
        return localized("shares \(fileSize(allocatedBytes - reclaimableBytes))")
    }

    var usage: String {
        if let lastOpenedUnixMs { return localized("Last opened \(timeAgo(lastOpenedUnixMs))") }
        guard let changedUnixMs else { return localized("Last use unknown") }
        return localized("Downloaded or changed \(timeAgo(changedUnixMs)), not opened since")
    }

    var kindTitle: String? {
        switch kind {
        case .model: nil
        case .dataset: localized("Dataset")
        case .space: localized("Space")
        }
    }
}
