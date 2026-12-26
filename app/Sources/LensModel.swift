import Foundation
import Observation
import SweepEngine

/// What takes up space in a folder, and moving a part of it to the Trash.
@MainActor
@Observable
final class LensModel {
    enum State {
        case idle
        case scanning(LensProgress)
        case finished(LensPage)
        case failed(String)
    }

    private(set) var state = State.idle
    /// The folder of the latest scan.
    private(set) var folder: URL
    /// The index of a node on the page.
    var selection: Int?
    /// What the user is asked to confirm. Nothing moves before that.
    var request: LensRequest?
    /// Checking, moving or restoring something right now.
    private(set) var isWorking = false
    /// How that went.
    private(set) var outcome: LensOutcome?

    @ObservationIgnored let home: URL
    @ObservationIgnored private var scan: LensScan?
    @ObservationIgnored private var tree: LensTree?
    /// Only the latest page may be shown.
    @ObservationIgnored private var pages = 0

    init(home: URL = FileManager.default.homeDirectoryForCurrentUser) {
        self.home = home
        folder = home
    }

    var page: LensPage? {
        if case .finished(let page) = state { page } else { nil }
    }

    var isScanning: Bool {
        if case .scanning = state { true } else { false }
    }

    /// The selected node, if the page has it.
    var selected: LensNode? {
        page?.node(selection)
    }

    /// Measures a folder. Only looks.
    @discardableResult
    func start(_ folder: URL) -> Task<Void, Never>? {
        guard !isScanning, !isWorking else { return nil }
        self.folder = folder
        let scan = LensScan(
            home: home.path(percentEncoded: false), folder: folder.path(percentEncoded: false))
        self.scan = scan
        tree = nil
        request = nil
        outcome = nil
        state = .scanning(scan.progress())
        let watching = Task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(200))
                if isScanning, !Task.isCancelled { state = .scanning(scan.progress()) }
            }
        }
        return Task {
            let result = await engine { try scan.run() }
            watching.cancel()
            self.scan = nil
            switch result {
            case .success(let tree):
                self.tree = tree
                await show(0)
            case .failure(LensError.Cancelled):
                state = .idle
            case .failure(let error):
                state = .failed(error.lensMessage)
            }
        }
    }

    func cancel() {
        scan?.cancel()
    }

    /// Shows a folder of the latest scan.
    func show(_ folder: UInt32) async {
        guard let tree else { return }
        pages += 1
        let page = pages
        let result = await engine { try LensPage(tree, folder: folder) }
        guard page == pages, tree === self.tree else { return }
        switch result {
        case .success(let page):
            state = .finished(page)
            selection = nil
        case .failure(let error):
            outcome = LensOutcome(message: error.lensMessage, isGood: false)
        }
    }

    /// Goes into a folder. For anything else, to where it is.
    func open(_ index: Int) async {
        guard let page, let node = page.node(index) else { return }
        if node.kind == .folder, node.items > 0, let id = node.id {
            await show(id.folder)
        } else if let parent = node.parent, parent > 0,
            let id = page.nodes[Int(parent)].id
        {
            await show(id.folder)
        } else if node.kind != .other {
            selection = index
        }
    }

    /// Goes to the folder that the shown one is in, within the scan.
    func goUp() async {
        if let crumb = page?.trail.dropLast().last { await show(crumb.folder) }
    }

    /// Checks the item, then asks the user to confirm. Changes nothing.
    func askToTrash(_ node: LensNode) async {
        guard let tree, let id = node.id, node.canBeTrashed, !isWorking else { return }
        isWorking = true
        outcome = nil
        let result = await engine { try LensRequest(tree.planTrash(id: id)) }
        isWorking = false
        switch result {
        case .success(let request): self.request = request
        case .failure(let error):
            outcome = LensOutcome(
                message: localized("\(node.name) stays: \(error.lensMessage(capitalized: false))."),
                isGood: false)
        }
    }

    /// Moves exactly what the user saw in the request, or nothing.
    func trash(_ request: LensRequest) async {
        guard let tree, !isWorking else { return }
        isWorking = true
        self.request = nil
        let result = await engine { try tree.moveToTrash(plan: request.plan) }
        isWorking = false
        switch result {
        case .success(let moved):
            outcome = LensOutcome(
                message:
                    localized("Moved \(request.name) to the Trash. \(fileSize(request.reclaimableBytes)) return once you empty it."),
                isGood: true, moved: moved)
        case .failure(let error):
            outcome = LensOutcome(
                message: localized("\(request.name) stays: \(error.lensMessage(capitalized: false))."),
                isGood: false)
        }
        await refresh()
    }

    /// Puts the item back that was just moved, like History & Undo does.
    func undo() async {
        guard let tree, let moved = outcome?.moved, !isWorking else { return }
        isWorking = true
        let result = await engine { [home] in
            let items = try restoreSession(
                home: home.path(percentEncoded: false), id: moved.sessionId())
            tree.putBack(moved: moved)
            return items
        }
        isWorking = false
        outcome = switch result {
        case .success(let items):
            if let problem = items.first(where: { !$0.isBack }) {
                LensOutcome(message: localized("It stays in the Trash: \(problem.message)."), isGood: false)
            } else {
                LensOutcome(message: localized("It is back where it was."), isGood: true)
            }
        case .failure(let error): LensOutcome(message: error.lensMessage, isGood: false)
        }
        await refresh()
    }

    func dismissOutcome() {
        outcome = nil
    }

    private func refresh() async {
        if let folder = page?.trail.last?.folder { await show(folder) }
    }
}

/// One folder and what is in it, as it is on the screen.
struct LensPage: Sendable {
    /// More than this cannot be told apart in the sunburst.
    private static let top: UInt32 = 24
    private static let minShare = 0.004

    /// From the scanned folder to this one.
    let trail: [LensCrumb]
    /// The folder, then what is in it, each after the one it is in.
    let nodes: [LensNode]
    /// The indices of what is directly in the folder, the largest first.
    let direct: [Int]
    let sunburst: Sunburst
    /// The path of the scanned folder.
    let root: String
    /// Whose data was skipped because Full Disk Access is missing.
    let skippedAreas: [String]
    /// What else could not be measured.
    let gaps: [LensGap]

    init(_ tree: LensTree, folder: UInt32) throws {
        let nodes = try tree.view(
            folder: folder, depth: UInt32(Sunburst.rings), top: Self.top, minShare: Self.minShare)
        self.nodes = nodes
        direct = nodes.indices.filter { nodes[$0].parent == 0 }
        sunburst = Sunburst(nodes)
        trail = tree.trail(folder: folder)
        root = tree.root()
        skippedAreas = tree.skippedAreas()
        gaps = tree.gaps()
    }

    var folder: LensNode { nodes[0] }

    /// The sunburst in words: the largest things in the folder.
    var spokenSummary: String {
        guard !direct.isEmpty, folder.allocatedBytes > 0 else {
            return localized("Nothing to show")
        }
        var parts = direct.prefix(3).map { index in
            let node = nodes[index]
            let share = min(Double(node.allocatedBytes) / Double(folder.allocatedBytes), 1)
            return "\(node.title) \(share.formatted(.percent.precision(.fractionLength(0))))"
        }
        if direct.count > 3 { parts.append(localized("and \(direct.count - 3) more")) }
        return parts.joined(separator: ", ")
    }

    /// `nil` also for a number from another page.
    func node(_ index: Int?) -> LensNode? {
        guard let index, nodes.indices.contains(index) else { return nil }
        return nodes[index]
    }
}

struct LensRequest: Identifiable, Sendable {
    fileprivate let plan: LensTrashPlan
    let path: String
    let files: UInt64
    let allocatedBytes: UInt64
    let reclaimableBytes: UInt64

    fileprivate init(_ plan: LensTrashPlan) {
        self.plan = plan
        path = plan.path()
        files = plan.files()
        allocatedBytes = plan.allocatedBytes()
        reclaimableBytes = plan.reclaimableBytes()
    }

    var id: String { path }
    var name: String { (path as NSString).lastPathComponent }
}

struct LensOutcome {
    let message: String
    let isGood: Bool
    /// Set if this can be undone right here.
    var moved: LensMoved?
}

extension LensNode {
    /// The engine decides, and checks again before anything moves.
    var canBeTrashed: Bool { id != nil && keptBecause == nil }

    var title: String {
        kind == .other ? counted(Int(items), .smallerItem) : name.revealingHiddenCharacters
    }

    /// Says so when parts are missing.
    var sizeText: String {
        complete ? fileSize(allocatedBytes) : localized("at least \(fileSize(allocatedBytes))")
    }

    var symbol: String {
        switch kind {
        case .folder: unmeasured == nil ? "folder.fill" : "folder.badge.questionmark"
        case .file: "doc.fill"
        case .special: "link"
        case .other: "ellipsis.circle"
        }
    }

    var summary: String {
        if let unmeasured { return localized("Not measured: \(unmeasured)") }
        return switch kind {
        case .folder: counted(Int(files), .file)
        case .file: localized("File")
        case .special: localized("Link or other special file")
        case .other: localized("Too small to show by themselves")
        }
    }
}

extension Error {
    fileprivate var lensMessage: String { lensMessage(capitalized: true) }

    /// The engine's own words, without the name of the error.
    fileprivate func lensMessage(capitalized: Bool) -> String {
        let message =
            switch self as any Error {
            case LensError.Refused(let message), LensError.Gone(let message),
                LensError.Busy(let message), LensError.Unavailable(let message),
                LensError.Cancelled(let message), HistoryError.Busy(let message),
                HistoryError.UnknownId(let message), HistoryError.AlreadyRestored(let message),
                HistoryError.NotUndoable(let message), HistoryError.Unavailable(let message):
                message
            default: localizedDescription
            }
        return capitalized ? message.prefix(1).uppercased() + message.dropFirst() : message
    }
}
