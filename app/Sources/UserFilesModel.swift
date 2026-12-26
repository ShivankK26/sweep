import Foundation
import Observation
import SweepEngine

/// Duplicates and large files in folders that the user chose, and moving the ones they
/// pick. These are the user's own files, so nothing is ever selected without being asked.
@MainActor
@Observable
final class UserFilesModel {
    enum Kind: String, CaseIterable, Identifiable {
        case duplicates, large

        var id: Self { self }
        var title: String { self == .duplicates ? localized("Duplicates") : localized("Large & Old Files") }
        var symbol: String { self == .duplicates ? "doc.on.doc" : "archivebox" }
    }

    enum State<Value> {
        case idle
        case searching(SearchProgress)
        case ready(Value)
        case failed(String)

        var value: Value? {
            if case .ready(let value) = self { value } else { nil }
        }
    }

    static let duplicateSizes: [UInt64] = [100_000, 1_000_000, 10_000_000, 100_000_000]
    static let largeSizes: [UInt64] = [
        1_000_000, 10_000_000, 50_000_000, 100_000_000, 500_000_000, 1_000_000_000,
    ]
    /// Days, or `nil` for all files.
    static let ages: [UInt32?] = [nil, 90, 180, 365, 730]

    var kind = Kind.duplicates
    private(set) var folders: [URL] = []
    var duplicateMinBytes: UInt64 = 1_000_000
    var largeMinBytes: UInt64 = 100_000_000
    var unusedDays: UInt32?

    private(set) var duplicates = State<DuplicateResult>.idle
    private(set) var large = State<LargeResult>.idle
    /// Paths, for each kind of list.
    private var selections: [Kind: Set<String>] = [:]
    /// In the Trash now, so no longer shown.
    private(set) var gone: Set<String> = []

    /// What the user is asked to confirm. Nothing moves before that.
    var request: UserFilesRequest?
    /// Checking, moving or restoring right now.
    private(set) var isWorking = false
    private(set) var outcome: ActionOutcome?

    @ObservationIgnored let home: URL
    @ObservationIgnored private var search: FileSearch?
    /// Folders that macOS opened for Sweep because the user chose them.
    @ObservationIgnored private var opened: [URL] = []
    @ObservationIgnored private var lastMoved: Set<String> = []

    init(home: URL = FileManager.default.homeDirectoryForCurrentUser) {
        self.home = home
    }

    var isSearching: Bool {
        if case .searching = duplicates { return true }
        if case .searching = large { return true }
        return false
    }

    /// Where to look. Lists of other folders are dropped.
    func choose(_ folders: [URL]) {
        guard !folders.isEmpty, !isSearching, !isWorking else { return }
        for folder in opened { folder.stopAccessingSecurityScopedResource() }
        opened = folders.filter { $0.startAccessingSecurityScopedResource() }
        self.folders = folders
        duplicates = .idle
        large = .idle
        selections = [:]
        gone = []
        outcome = nil
    }

    /// Looks for the kind of files that is shown. Only reads.
    @discardableResult
    func start() -> Task<Void, Never>? {
        guard !folders.isEmpty, !isSearching, !isWorking else { return nil }
        let kind = kind
        let search = FileSearch(
            home: home.path(percentEncoded: false),
            folders: folders.map { $0.path(percentEncoded: false) },
            minBytes: kind == .duplicates ? duplicateMinBytes : largeMinBytes)
        self.search = search
        selections[kind] = []
        gone = []
        outcome = nil
        show(search.progress(), kind)
        let watching = Task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(200))
                if isSearching, !Task.isCancelled { show(search.progress(), kind) }
            }
        }
        let days = unusedDays
        return Task {
            switch kind {
            case .duplicates:
                let result = await engine { try DuplicateResult(search.duplicates()) }
                watching.cancel()
                duplicates = Self.state(result)
            case .large:
                let result = await engine { try LargeResult(search.largeFiles(unusedDays: days)) }
                watching.cancel()
                large = Self.state(result)
            }
            self.search = nil
        }
    }

    func cancel() {
        search?.cancel()
    }

    private func show(_ progress: SearchProgress, _ kind: Kind) {
        switch kind {
        case .duplicates: duplicates = .searching(progress)
        case .large: large = .searching(progress)
        }
    }

    private static func state<Value>(_ result: Result<Value, any Error>) -> State<Value> {
        switch result {
        case .success(let value): .ready(value)
        case .failure(PickedFilesError.Cancelled): .idle
        case .failure(let error): .failed(error.plainMessage)
        }
    }

    // MARK: What is shown

    /// Sets that still have something to gain, without what is in the Trash.
    var shownSets: [DuplicateSet] {
        let sets = duplicates.value?.sets ?? []
        guard !gone.isEmpty else { return sets }
        return sets.compactMap { all in
            var left = all
            left.files.removeAll { gone.contains($0.file.path) }
            return Set(left.files.map(\.copy)).count > 1 ? left : nil
        }
    }

    var shownFiles: [LargeUserFile] {
        (large.value?.files ?? []).filter { !gone.contains($0.file.path) }
    }

    var notes: SearchNotes? {
        kind == .duplicates ? duplicates.value?.notes : large.value?.notes
    }

    // MARK: Selecting

    private var selection: Set<String> {
        get { selections[kind] ?? [] }
        set { selections[kind] = newValue }
    }

    func isSelected(_ file: UserFile) -> Bool {
        selection.contains(file.path)
    }

    /// One file of each set has to stay. The engine makes sure of that as well.
    func canSelect(_ file: UserFile, in group: DuplicateSet? = nil) -> Bool {
        guard file.keptBecause == nil else { return false }
        guard let group, !isSelected(file) else { return true }
        return group.files.contains { $0.file.path != file.path && !isSelected($0.file) }
    }

    func select(_ file: UserFile, _ isSelected: Bool, in group: DuplicateSet? = nil) {
        if !isSelected {
            selection.remove(file.path)
        } else if canSelect(file, in: group) {
            selection.insert(file.path)
        }
    }

    func selectNothing() {
        selection = []
    }

    /// Selects all copies but the ones to keep. Replaces the selection.
    func selectCopies(keeping rule: KeepRule) {
        guard let result = duplicates.value else { return }
        let shown = Set(shownSets.flatMap(\.files).map(\.file.path))
        selection = []
        // One by one, so that something stays even if some files are gone by now.
        let suggested = Set(result.list.suggest(keep: rule)).intersection(shown)
        for group in shownSets {
            for file in group.files where suggested.contains(file.file.path) {
                select(file.file, true, in: group)
            }
        }
    }

    var selectedFiles: [UserFile] {
        let all = kind == .duplicates
            ? shownSets.flatMap(\.files).map(\.file) : shownFiles.map(\.file)
        return all.filter(isSelected)
    }

    // MARK: Moving

    /// Checks the selected files, then asks the user to confirm. Changes nothing.
    func askToMove() async {
        let paths = selectedFiles.map(\.path)
        guard !paths.isEmpty, !isWorking, !isSearching else { return }
        isWorking = true
        outcome = nil
        let kind = kind
        let (copies, files) = (duplicates.value?.list, large.value?.list)
        let synced = notes?.syncedByIcloud ?? []
        let result = await engine {
            let plan = try kind == .duplicates
                ? copies?.plan(paths: paths) : files?.plan(paths: paths)
            return plan.map { UserFilesRequest($0, synced: synced) }
        }
        isWorking = false
        switch result {
        case .success(let request?) where !request.files.isEmpty:
            self.request = request
        case .success(let request):
            var outcome = ActionOutcome(message: localized("Nothing can be moved right now."))
            outcome.stayed = request?.staying ?? []
            self.outcome = outcome
        case .failure(let error):
            outcome = ActionOutcome(message: error.plainMessage)
        }
    }

    /// Moves exactly what the user saw in the request.
    func move(_ request: UserFilesRequest) async {
        guard !isWorking else { return }
        isWorking = true
        self.request = nil
        let result = await engine { try request.plan.moveToTrash() }
        switch result {
        case .success(let result):
            outcome = ActionOutcome(result)
            let paths = request.files.map(\.path)
            lastMoved = Set(
                paths.filter {
                    !FileManager.default.fileExists(atPath: $0)
                })
            gone.formUnion(lastMoved)
            for kind in Kind.allCases { selections[kind]?.subtract(lastMoved) }
        case .failure(let error):
            outcome = ActionOutcome(message: error.plainMessage)
        }
        isWorking = false
    }

    /// Puts back what was just moved to the Trash.
    func undo() async {
        guard !isWorking, let outcome else { return }
        isWorking = true
        if let undone = await outcome.undo(home: home.path(percentEncoded: false)) {
            self.outcome = undone
            gone.subtract(lastMoved.subtracting(undone.stayed.map(\.path)))
        }
        isWorking = false
    }

    func dismissOutcome() {
        outcome = nil
    }
}

struct DuplicateResult: Sendable {
    fileprivate let list: DuplicateList
    let sets: [DuplicateSet]
    let reclaimableBytes: UInt64
    let sharingAlready: UInt64
    let notes: SearchNotes

    fileprivate init(_ list: DuplicateList) {
        self.list = list
        sets = list.sets()
        reclaimableBytes = list.reclaimableBytes()
        sharingAlready = list.sharingAlready()
        notes = list.notes()
    }
}

struct LargeResult: Sendable {
    fileprivate let list: LargeFileList
    let files: [LargeUserFile]
    let matchingFiles: UInt64
    let matchingBytes: UInt64
    let notes: SearchNotes

    fileprivate init(_ list: LargeFileList) {
        self.list = list
        files = list.files()
        matchingFiles = list.matchingFiles()
        matchingBytes = list.matchingBytes()
        notes = list.notes()
    }
}

struct UserFilesRequest: Identifiable, Sendable {
    fileprivate let plan: PickedFilesPlan
    let files: [PlannedUserFile]
    /// Selected, but cannot go right now.
    let staying: [StayedItem]
    let reclaimableBytes: UInt64
    /// Folders of these files that iCloud Drive seems to sync.
    let synced: [String]
    let id = UUID()

    fileprivate init(_ plan: PickedFilesPlan, synced: [String]) {
        self.plan = plan
        let files = plan.files()
        self.files = files
        staying = plan.staying()
        reclaimableBytes = plan.reclaimableBytes()
        self.synced = synced.filter { folder in
            files.contains { $0.path.hasPrefix(folder + "/") }
        }
    }

    var title: String { localized("Move \(counted(files.count, .file)) to the Trash?") }
}

extension SearchProgress {
    /// From 0 to 1.
    var share: Double {
        totalBytes == 0 ? 0 : min(1, Double(comparedBytes) / Double(totalBytes))
    }
}

extension DuplicateSet {
    var name: String {
        files.first.map { ($0.file.path as NSString).lastPathComponent } ?? ""
    }

    /// Whether another file of the set uses the same storage.
    func sharesStorage(_ file: DuplicateFile) -> Bool {
        files.contains { $0.copy == file.copy && $0.file.path != file.file.path }
    }
}

extension LargeUserFile {
    /// Says what is known, because macOS does not note every use.
    var usage: String {
        guard let lastUsedUnixMs else { return localized("Last use unknown") }
        let when = timeAgo(lastUsedUnixMs)
        return switch basis {
        case .opened: localized("Last opened \(when)")
        case .read: localized("Last read \(when)")
        case .added: localized("Added \(when), no later use known")
        case .changed: localized("Changed \(when), no later use known")
        }
    }
}

func ageTitle(_ days: UInt32?) -> String {
    switch days {
    case nil: localized("Used any time")
    case 90: localized("Not used for 3 months")
    case 180: localized("Not used for 6 months")
    case 365: localized("Not used for a year")
    case 730: localized("Not used for 2 years")
    case .some(let days): localized("Not used for \(days) days")
    }
}
