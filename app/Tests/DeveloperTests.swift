import AppKit
import SweepEngine
import XCTest

/// A home folder that goes away after the test.
private struct TestHome {
    let url: URL

    init() throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // The engine answers without links in paths, and /var is one.
        let real = try XCTUnwrap(realpath(folder.path(percentEncoded: false), nil))
        defer { free(real) }
        url = URL(filePath: String(cString: real), directoryHint: .isDirectory)
    }

    func add(_ file: String) throws {
        let url = url.appending(path: file)
        try FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(repeating: 1, count: 10_000).write(to: url)
    }

    func path(_ relative: String) -> String {
        url.appending(path: relative).path(percentEncoded: false)
    }

    func exists(_ relative: String) -> Bool {
        FileManager.default.fileExists(atPath: path(relative))
    }

    func remove() throws {
        try FileManager.default.removeItem(at: url)
    }
}

/// Goes through UniFFI into the real Rust engine, and uses the real Trash.
@MainActor
final class DeveloperModelTests: XCTestCase {
    private static let cache = ".cargo/registry/cache"
    private static let archive = "Library/Developer/Xcode/Archives/2026/App.xcarchive"

    private var home: TestHome!

    override func setUp() async throws {
        home = try TestHome()
        try home.add("\(Self.cache)/x")
        try home.add("\(Self.archive)/x")
        try home.add("Library/Caches/go-build/00/x")
        // Belongs to Smart Scan and AI Models.
        try home.add("Library/Caches/com.hnc.Discord/x")
        try home.add(".lmstudio/models/org/Tiny/x.gguf")
    }

    override func tearDown() async throws {
        try home.remove()
    }

    /// The apps with something in `home`. A Mac also has things outside of it, such as the
    /// runtimes of simulators.
    private func apps(_ overview: DeveloperOverview?, in home: TestHome) -> [String] {
        let groups = overview?.groups ?? []
        return groups.filter { $0.allItems.contains { $0.path.hasPrefix(home.path("")) } }
            .map(\.app)
    }

    private func scanned() async throws -> (DeveloperModel, DeveloperOverview) {
        let model = DeveloperModel(home: home.url)
        await model.start()?.value
        return (model, try XCTUnwrap(model.overview, "\(model.state)"))
    }

    func testCachesAreGroupedByApp() async throws {
        let (model, overview) = try await scanned()
        XCTAssertEqual(Set(apps(overview, in: home)), ["Cargo (Rust)", "Xcode"])
        let paths = overview.allItems.map(\.path).filter { $0.hasPrefix(home.path("")) }
        XCTAssertEqual(Set(paths), [home.path(Self.cache), home.path(Self.archive)])
        XCTAssertGreaterThanOrEqual(overview.reclaimableBytes, 20_000)
        XCTAssertTrue(overview.allItems.allSatisfy { $0.changedUnixMs != nil && !$0.preselected })
        XCTAssertTrue(model.selection.isEmpty)

        let archives = try XCTUnwrap(overview.groups.first { $0.app == "Xcode" })
        XCTAssertEqual(archives.entries.map(\.tier), [.personal])
        XCTAssertFalse(archives.entries[0].actionable)
        model.select(overview.allItems, true)
        XCTAssertEqual(model.selection, [home.path(Self.cache)], "archives are for review only")
        XCTAssertEqual(model.amountSelected(of: overview.allItems), .all)
        XCTAssertEqual(model.amountSelected(of: archives.allItems), .none)
    }

    func testCleaningAsksFirstAndCanBeUndone() async throws {
        let (model, overview) = try await scanned()
        await model.askToClean()
        XCTAssertNil(model.request, "nothing is selected")
        model.select(overview.allItems, true)
        await model.askToClean()
        let request = try XCTUnwrap(model.request, model.outcome?.message ?? "")
        XCTAssertEqual(request.items.map(\.path), [home.path(Self.cache)])
        XCTAssertTrue(home.exists(Self.cache), "asking changes nothing")

        await model.clean(request)
        let outcome = try XCTUnwrap(model.outcome)
        XCTAssertTrue(outcome.isGood, outcome.message)
        XCTAssertTrue(outcome.message.contains(CleanupOutcome.spaceNote))
        XCTAssertNotNil(outcome.sessionID)
        XCTAssertFalse(home.exists(Self.cache))
        XCTAssertTrue(home.exists("\(Self.archive)/x"))
        XCTAssertTrue(home.exists("Library/Caches/com.hnc.Discord/x"))
        XCTAssertEqual(apps(model.overview, in: home), ["Xcode"], "the list is up to date")
        XCTAssertTrue(model.selection.isEmpty)

        await model.undo()
        XCTAssertEqual(model.outcome?.isGood, true, model.outcome?.message ?? "")
        XCTAssertNil(model.outcome?.sessionID)
        XCTAssertTrue(home.exists("\(Self.cache)/x"))
        XCTAssertEqual(apps(model.overview, in: home).count, 2)
    }

    func testEveryToolIsListedAndAskedButNotRun() async throws {
        let (model, overview) = try await scanned()
        let go = try XCTUnwrap(overview.tools.first { $0.entry.ruleId == "go.build_cache" })
        XCTAssertEqual(go.entry.command, "go clean -cache")
        XCTAssertTrue(overview.tools.allSatisfy { $0.entry.undoable == false })
        XCTAssertEqual(overview.installedTools.count + overview.missingTools.count, 9)
        for tool in overview.tools {
            let check = model.checks[tool.entry.ruleId]
            XCTAssertEqual(check != nil, tool.worthAsking, tool.tool)
        }
        // Depends on whether this Mac has Go.
        XCTAssertEqual(go.worthAsking, go.installed)
        model.askToRun(go)
        if let command = model.command {
            await model.run(command, userAgreed: false)
            XCTAssertNil(model.command)
            guard case .failed(let why) = model.checks[command.ruleId] else {
                return XCTFail("it must not run without agreement")
            }
            XCTAssertTrue(why.contains("agree"), why)
        }
        XCTAssertTrue(home.exists("Library/Caches/go-build/00/x"))
    }

    func testAnEmptyHomeAndABadOneAreExplained() async throws {
        let empty = try TestHome()
        defer { try? empty.remove() }
        let model = DeveloperModel(home: empty.url)
        await model.start()?.value
        XCTAssertNotNil(model.overview)
        XCTAssertEqual(apps(model.overview, in: empty), [])

        let bad = DeveloperModel(home: URL(filePath: "/System"))
        await bad.start()?.value
        guard case .failed(let message) = bad.state else { return XCTFail("\(bad.state)") }
        XCTAssertTrue(message.contains("protected"), message)
    }

    func testSymbolsExist() async throws {
        let apps = ["Xcode", "Simulator", "Docker", "Gradle", "JetBrains IDEs", "Yarn"]
        let symbols = apps.map {
            DeveloperCaches(app: $0, items: 0, reclaimableBytes: 0, entries: []).symbol
        }
        for symbol in symbols + ["checkmark.circle", "lock", "questionmark.app"] {
            XCTAssertNotNil(
                NSImage(systemSymbolName: symbol, accessibilityDescription: nil), symbol)
        }
    }
}

/// Goes through UniFFI into the real Rust engine, and uses the real Trash.
@MainActor
final class AIModelsModelTests: XCTestCase {
    private static let tiny = ".lmstudio/models/org/Tiny"
    private static let list = ".ollama/models/manifests/registry.ollama.ai/library/broken/latest"

    private var home: TestHome!

    override func setUp() async throws {
        home = try TestHome()
    }

    override func tearDown() async throws {
        try home.remove()
    }

    private func store(_ app: String, in model: AIModelsModel) throws -> AiModelStore {
        try XCTUnwrap(model.stores.first { $0.app == app }, "\(model.state)")
    }

    func testNoAppIsAnEmptyListAndNotAnError() async throws {
        let model = AIModelsModel(home: home.url)
        guard case .loading = model.state else { return XCTFail("\(model.state)") }
        await model.refresh()
        XCTAssertEqual(model.stores.map(\.app), ["Hugging Face", "LM Studio", "Ollama"])
        XCTAssertTrue(model.stores.allSatisfy(\.models.isEmpty))
        // The programs could be on this Mac, but their folders are not in this home.
        XCTAssertFalse(try store("LM Studio", in: model).notLookedAt.contains { !$0.isEmpty })
        await model.askToRemove()
        XCTAssertNil(model.request)
        XCTAssertNil(model.outcome)
    }

    func testAModelIsRemovedAndPutBack() async throws {
        try home.add("\(Self.tiny)/x.gguf")
        try home.add(".lmstudio/models/org/Other/x.gguf")
        try home.add(".lmstudio/conversations/1.json")
        let model = AIModelsModel(home: home.url)
        await model.refresh()
        let studio = try store("LM Studio", in: model)
        XCTAssertTrue(studio.found && studio.undoable)
        XCTAssertEqual(Set(studio.models.map(\.name)), ["org/Tiny", "org/Other"])
        let tiny = try XCTUnwrap(studio.models.first { $0.name == "org/Tiny" })
        XCTAssertEqual(tiny.path, home.path(Self.tiny))
        XCTAssertGreaterThanOrEqual(tiny.allocatedBytes, 10_000)
        XCTAssertFalse(tiny.usage.isEmpty)

        model.select(tiny, true)
        await model.askToRemove()
        let request = try XCTUnwrap(model.request, model.outcome?.message ?? "")
        XCTAssertEqual(request.folders.map(\.path), [home.path(Self.tiny)])
        XCTAssertTrue(request.commands.isEmpty && request.staying.isEmpty)
        XCTAssertEqual(request.title, "Remove 1 model?")
        XCTAssertEqual(request.action, "Move to Trash")
        XCTAssertTrue(home.exists(Self.tiny), "asking changes nothing")

        await model.remove(request, userAgreed: false)
        XCTAssertEqual(model.outcome?.isGood, true, model.outcome?.message ?? "")
        XCTAssertFalse(home.exists(Self.tiny))
        XCTAssertEqual(try store("LM Studio", in: model).models.map(\.name), ["org/Other"])
        XCTAssertTrue(model.selection.isEmpty)
        XCTAssertTrue(home.exists(".lmstudio/conversations/1.json"))

        await model.undo()
        XCTAssertEqual(model.outcome?.isGood, true, model.outcome?.message ?? "")
        XCTAssertTrue(home.exists("\(Self.tiny)/x.gguf"))
        XCTAssertEqual(try store("LM Studio", in: model).models.count, 2)
    }

    func testAModelThatChangedStays() async throws {
        try home.add("\(Self.tiny)/x.gguf")
        let model = AIModelsModel(home: home.url)
        await model.refresh()
        model.select(try store("LM Studio", in: model).models[0], true)
        await model.askToRemove()
        let request = try XCTUnwrap(model.request, model.outcome?.message ?? "")
        try home.add("\(Self.tiny)/notes.txt")
        await model.remove(request, userAgreed: true)
        XCTAssertEqual(model.outcome?.isGood, false)
        XCTAssertEqual(model.outcome?.stayed.map(\.path), [home.path(Self.tiny)])
        XCTAssertNil(model.outcome?.sessionID)
        XCTAssertTrue(home.exists("\(Self.tiny)/x.gguf"))
    }

    func testWhatHasToStayCannotBeSelected() async throws {
        // Not a list that Ollama could have written.
        try home.add(Self.list)
        let model = AIModelsModel(home: home.url)
        await model.refresh()
        let ollama = try store("Ollama", in: model)
        XCTAssertTrue(ollama.found && !ollama.undoable)
        XCTAssertFalse(ollama.notLookedAt.isEmpty)
        let broken = try XCTUnwrap(ollama.models.first)
        XCTAssertEqual(broken.name, "broken:latest")
        XCTAssertFalse(broken.canBeRemoved)
        model.select(broken, true)
        XCTAssertTrue(model.selection.isEmpty)
    }

    func testTheEngineRefusesWhatItDidNotList() throws {
        try home.add("\(Self.tiny)/x.gguf")
        let library = try ModelSearch(home: home.path("")).run()
        for stranger in ["/etc/hosts", home.path(Self.tiny), "ollama:-f", ""] {
            XCTAssertThrowsError(
                try library.plan(ids: ["lm-studio:org/Tiny", stranger])
            ) { error in
                guard case ModelsError.Refused = error else { return XCTFail("\(error)") }
            }
        }
        XCTAssertTrue(home.exists("\(Self.tiny)/x.gguf"))
    }

    func testABadHomeIsExplained() async {
        let model = AIModelsModel(home: URL(filePath: "/System"))
        await model.refresh()
        guard case .failed(let message) = model.state else { return XCTFail("\(model.state)") }
        XCTAssertTrue(message.contains("protected"), message)
    }

    func testAResultSaysWhatIsGoneForGood() {
        let both = ActionOutcome(
            ModelRemovalResult(
                sessionId: "r1", movedItems: 1, movedBytes: 5000, deletedModels: 2, freedBytes: 7000,
                stayed: [], stopped: nil))
        XCTAssertTrue(both.isGood)
        XCTAssertTrue(both.message.contains("moved to the Trash"), both.message)
        XCTAssertTrue(both.message.contains("2 models deleted for good"), both.message)
        XCTAssertEqual(both.sessionID, "r1")
        let nothing = ActionOutcome(
            ModelRemovalResult(
                sessionId: nil, movedItems: 0, movedBytes: 0, deletedModels: 0, freedBytes: 0,
                stayed: [StayedItem(path: "x", reason: "in use", failed: false)], stopped: nil))
        XCTAssertFalse(nothing.isGood)
        XCTAssertEqual(nothing.message, "Nothing was removed.")
    }
}
