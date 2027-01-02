import AppKit
import SweepEngine
import XCTest

final class ScreenTests: XCTestCase {
    func testEveryScreenHasARealSymbolAndItsOwnShortcut() {
        XCTAssertEqual(Set(Screen.allCases.map(\.shortcut)).count, Screen.allCases.count)
        for screen in Screen.allCases {
            XCTAssertNotNil(
                NSImage(systemSymbolName: screen.symbol, accessibilityDescription: nil),
                "\(screen.title): no symbol named \(screen.symbol)")
        }
    }
}

/// The commands that Smart Scan offers one by one.
final class OwnerCommandTests: XCTestCase {
    func testCommandsAreListedButNeverRunWithoutAgreement() throws {
        let home = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        let cache = home.appending(path: "Library/Caches/go-build")
        try FileManager.default.createDirectory(at: cache, withIntermediateDirectories: true)
        try Data(count: 10_000).write(to: cache.appending(path: "a"))
        defer { try? FileManager.default.removeItem(at: home) }
        let path = home.path(percentEncoded: false)

        let commands = try ownerCommands(home: path)
        let go = try XCTUnwrap(commands.first { $0.ruleId == "go.build_cache" })
        XCTAssertEqual(go.command, "go clean -cache")
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(go.reclaimableBytes), 10_000)
        XCTAssertTrue(commands.allSatisfy { !$0.undoable })

        XCTAssertThrowsError(
            try runOwnerCommand(
                home: path, ruleId: "go.build_cache", userAgreedToPermanentDeletion: false))
        XCTAssertTrue(FileManager.default.fileExists(atPath: cache.appending(path: "a").path))
        XCTAssertTrue(try ownerCommandHistory(home: path).isEmpty)
    }
}

/// With a pretend macOS, except for the last test.
@MainActor
final class AccessModelTests: XCTestCase {
    /// What macOS answers. Read off the main thread, like the real probe.
    private final class Answer: @unchecked Sendable {
        private let lock = NSLock()
        private var value: FullDiskAccess
        init(_ value: FullDiskAccess) { self.value = value }
        func get() -> FullDiskAccess { lock.withLock { value } }
        func set(_ new: FullDiskAccess) { lock.withLock { value = new } }
    }

    private var suite = ""
    private var defaults: UserDefaults!

    override func setUp() async throws {
        suite = "sweep-tests-\(UUID().uuidString)"
        defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
    }

    override func tearDown() async throws {
        defaults.removePersistentDomain(forName: suite)
    }

    private func model(_ answer: Answer) -> AccessModel {
        AccessModel(defaults: defaults, probe: { answer.get() })
    }

    func testTheFirstRunExplainsAndTheChoiceIsRemembered() async {
        let answer = Answer(.notGranted)
        let first = model(answer)
        XCTAssertEqual(first.stage, .checking)
        XCTAssertFalse(first.showsBanner)
        await first.check().value
        XCTAssertEqual(first.stage, .onboarding)
        XCTAssertFalse(first.showsBanner)

        first.continueInPartialMode()
        XCTAssertEqual(first.stage, .main)
        XCTAssertTrue(first.showsBanner)

        let next = model(answer)
        await next.check().value
        XCTAssertEqual(next.stage, .main)
        XCTAssertTrue(next.showsBanner, "partial mode stays visible")
    }

    func testAccessThatIsAlreadyThereNeedsNoOnboarding() async {
        let model = model(Answer(.granted))
        await model.check().value
        XCTAssertEqual(model.stage, .main)
        XCTAssertFalse(model.showsBanner)
    }

    func testAllowingAccessEndsTheOnboardingAtTheNextCheck() async {
        let answer = Answer(.notGranted)
        let model = model(answer)
        await model.check().value
        answer.set(.granted)
        XCTAssertEqual(model.stage, .onboarding)
        await model.check().value
        XCTAssertEqual(model.stage, .main)
        XCTAssertFalse(model.showsBanner)

        // Taking it away again shows the banner and does not start over.
        answer.set(.notGranted)
        await model.check().value
        XCTAssertEqual(model.stage, .main)
        XCTAssertTrue(model.showsBanner)
    }

    func testTheBannerLeadsBackToTheOnboarding() async {
        let model = model(Answer(.notGranted))
        await model.check().value
        model.continueInPartialMode()
        model.showOnboarding()
        XCTAssertEqual(model.stage, .onboarding)
        await model.check().value
        XCTAssertEqual(model.stage, .onboarding, "a check without news changes nothing")
        model.continueInPartialMode()
        XCTAssertEqual(model.stage, .main)
    }

    func testNotKnowingIsNeverShownAsAccess() async {
        let model = model(Answer(.unknown))
        await model.check().value
        XCTAssertEqual(model.stage, .onboarding)
        model.continueInPartialMode()
        XCTAssertTrue(model.showsBanner)
    }

    func testTheRealProbeGivesAClearAnswer() async {
        let model = AccessModel(defaults: defaults)
        await model.check().value
        XCTAssertNotNil(model.status)
        XCTAssertNotEqual(model.status, .unknown)
        XCTAssertFalse(protectedAreaNames().isEmpty)
    }

    func testSymbolsAndTheSettingsPageExist() {
        let symbols = NeverTouched.places.map(\.symbol) + ["lock.shield", "eye.slash"]
        for symbol in symbols {
            XCTAssertNotNil(
                NSImage(systemSymbolName: symbol, accessibilityDescription: nil), symbol)
        }
        XCTAssertNotNil(NSWorkspace.shared.urlForApplication(toOpen: AccessModel.settingsURL))
    }
}

/// Goes through UniFFI into the real Rust engine, and uses the real Trash.
@MainActor
final class ScanModelTests: XCTestCase {
    private static let cache = "Library/Caches/com.hnc.Discord"
    private static let log = "Library/Logs/sweep-test-\(UUID().uuidString).log"

    private var home: URL!

    override func setUp() async throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // The engine answers without links in paths, and /var is one.
        let real = try XCTUnwrap(realpath(folder.path(percentEncoded: false), nil))
        defer { free(real) }
        home = URL(filePath: String(cString: real), directoryHint: .isDirectory)
        try add("\(Self.cache)/x")
        try add(Self.log)
        let old = Date.now.addingTimeInterval(-90 * 24 * 60 * 60)
        try FileManager.default.setAttributes([.modificationDate: old], ofItemAtPath: path(Self.log))
        try add("Library/Developer/Xcode/Archives/2026-01-01/App.xcarchive/x")
        try add("Library/Caches/go-build/00/x")
    }

    override func tearDown() async throws {
        try FileManager.default.removeItem(at: home)
    }

    private func add(_ file: String) throws {
        let url = home.appending(path: file)
        try FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(count: 10_000).write(to: url)
    }

    private func path(_ relative: String) -> String {
        home.appending(path: relative).path(percentEncoded: false)
    }

    private func exists(_ relative: String) -> Bool {
        FileManager.default.fileExists(atPath: path(relative))
    }

    private func scanned() async throws -> (ScanModel, CleanupPreview) {
        let model = ScanModel(home: home)
        await model.start()?.value
        guard case .choosing = model.state else {
            throw UnexpectedState(state: "\(model.state)")
        }
        return (model, try XCTUnwrap(model.preview))
    }

    private func entry(_ rule: String, in preview: CleanupPreview) throws -> CleanupEntry {
        let entries = preview.tiers.flatMap(\.groups).flatMap(\.entries)
        return try XCTUnwrap(entries.first { $0.ruleId == rule }, rule)
    }

    func testFindingsAreGroupedAndNothingUnverifiedIsSelected() async throws {
        let (model, preview) = try await scanned()
        XCTAssertEqual(preview.tiers.map(\.tier), SafetyTier.all)
        XCTAssertEqual(preview.tiers.map(\.actionable), [true, true, false, false])
        XCTAssertEqual(Set(preview.tiers[1].groups.map(\.category)), [.developer, .system])
        // A Mac also has old files in the shared folders for temporary files.
        let personal = preview.tiers[2].groups.filter {
            $0.allItems.contains { $0.path.hasPrefix(path("")) }
        }
        XCTAssertEqual(personal.map(\.category), [.developer])
        XCTAssertTrue(preview.offersSomething)
        XCTAssertTrue(model.selection.isEmpty, "no rule is verified yet")

        let cache = try entry("user.app_caches", in: preview)
        XCTAssertEqual(cache.undoable, true)
        XCTAssertEqual(cache.items.map(\.path), [path(Self.cache)])
        XCTAssertGreaterThanOrEqual(cache.items[0].reclaimableBytes, 10_000)
        XCTAssertTrue(cache.items[0].selectable, cache.items[0].keptBecause ?? "")
        let archive = try entry("xcode.archives", in: preview)
        XCTAssertNotNil(archive.blockedBecause)

        model.select(archive.items, true)
        XCTAssertTrue(model.selection.isEmpty, "personal data cannot be selected")
        await model.askToClean()
        XCTAssertNil(model.request)
    }

    func testAnAppThatRunsKeepsItsFiles() async throws {
        // This test runs in one of the programs that use the folder.
        try add("Library/Developer/Xcode/DerivedData/App/x")
        let (model, preview) = try await scanned()
        let builds = try entry("xcode.derived_data", in: preview)
        try XCTSkipIf(builds.items[0].selectable, "started by something else than xcodebuild")
        XCTAssertTrue(try XCTUnwrap(builds.blockedBecause).contains("in use"))
        model.select(builds.items, true)
        XCTAssertTrue(model.selection.isEmpty)
    }

    func testAGroupIsSelectedAsAWhole() async throws {
        let (model, preview) = try await scanned()
        let items = preview.tiers[1].groups.flatMap(\.allItems)
        let cache = try entry("user.app_caches", in: preview).items
        XCTAssertEqual(model.amountSelected(of: items), .none)
        model.select(cache, true)
        XCTAssertEqual(model.amountSelected(of: items), .some)
        XCTAssertEqual(model.amountSelected(of: cache), .all)
        XCTAssertEqual(model.selectedBytes, cache[0].reclaimableBytes)
        model.select(items, true)
        XCTAssertEqual(model.amountSelected(of: items), .all)
        XCTAssertEqual(model.selection, [path(Self.cache), path(Self.log)], "no command folders")
        model.select(items, false)
        XCTAssertEqual(model.amountSelected(of: items), .none)
    }

    func testCleaningAsksFirstAndCanBeUndone() async throws {
        let (model, preview) = try await scanned()
        let items = preview.tiers[1].groups.flatMap(\.allItems)
        model.select(items, true)
        await model.askToClean()
        let request = try XCTUnwrap(model.request, model.notice ?? "")
        XCTAssertEqual(Set(request.items.map(\.path)), [path(Self.cache), path(Self.log)])
        XCTAssertEqual(request.bytes, model.selectedBytes)
        XCTAssertTrue(exists(Self.cache) && exists(Self.log), "asking changes nothing")

        // One of them changes while the user reads the question.
        try add("\(Self.cache)/new")
        await model.clean(request)
        guard case .finished(let outcome) = model.state else {
            return XCTFail("unexpected state: \(model.state) \(model.notice ?? "")")
        }
        XCTAssertFalse(exists(Self.log))
        XCTAssertTrue(exists("\(Self.cache)/x"))
        XCTAssertFalse(outcome.isComplete)
        XCTAssertEqual(outcome.result.movedItems, 1)
        XCTAssertEqual(outcome.result.stayed.map(\.path), [path(Self.cache)])
        XCTAssertTrue(outcome.title.hasSuffix("moved to the Trash"), outcome.title)
        XCTAssertEqual(outcome.detail, "1 item moved. 1 item stayed in place.")

        let session = try XCTUnwrap(outcome.result.sessionId)
        let history = try historySessions(home: path(""))
        XCTAssertEqual(history.sessions.map(\.id), [session])
        XCTAssertTrue(try restoreSession(home: path(""), id: session).allSatisfy(\.isBack))
        XCTAssertTrue(exists(Self.log))

        model.finish()
        guard case .idle = model.state else { return XCTFail("\(model.state)") }
        XCTAssertNil(model.preview)
        XCTAssertTrue(model.selection.isEmpty)
    }

    func testTheEngineRefusesWhatItDidNotOffer() throws {
        let results = try SmartScan(home: path("")).run()
        for stranger in ["/etc/hosts", path(".ssh"), path("Library/Caches/go-build")] {
            let cleanup = SmartCleanup(results: results, paths: [path(Self.log), stranger])
            XCTAssertThrowsError(try cleanup.run()) { error in
                guard case SmartScanError.Refused = error else { return XCTFail("\(error)") }
            }
        }
        XCTAssertTrue(exists(Self.log))
        XCTAssertTrue(try historySessions(home: path("")).sessions.isEmpty)
    }

    func testACommandIsCheckedFirstAndNeedsAgreement() async throws {
        let (model, preview) = try await scanned()
        let go = try entry("go.build_cache", in: preview)
        XCTAssertEqual(go.command, "go clean -cache")
        XCTAssertEqual(go.undoable, false)
        XCTAssertTrue(go.items.allSatisfy { !$0.selectable })

        await model.askToRun(go)
        XCTAssertNil(model.busyCommand)
        // Depends on whether this Mac has Go.
        XCTAssertNotEqual(model.command == nil, model.commandNotes[go.ruleId] == nil)
        if let command = model.command {
            await model.run(command, userAgreed: false)
            XCTAssertNil(model.command)
            XCTAssertEqual(model.commandNotes[go.ruleId]?.isDone, false)
        }
        XCTAssertTrue(exists("Library/Caches/go-build/00/x"))
    }

    func testAFailedScanExplainsItself() async throws {
        let model = ScanModel(home: URL(filePath: "/System"))
        await model.start()?.value
        guard case .failed(let message) = model.state else {
            return XCTFail("unexpected state: \(model.state)")
        }
        XCTAssertTrue(message.contains("protected"), message)
    }

    func testOnlyOneScanRunsAtATimeAndItCanBeCancelled() async {
        let model = ScanModel(home: home)
        let first = model.start()
        XCTAssertTrue(model.isBusy)
        XCTAssertNil(model.start())
        model.cancel()
        await first?.value
        XCTAssertFalse(model.isBusy)
        // Too late to cancel if the scan was quicker.
        switch model.state {
        case .idle: XCTAssertNil(model.preview)
        case .choosing: XCTAssertNotNil(model.preview)
        default: XCTFail("unexpected state: \(model.state)")
        }
    }

    func testProgressGoesFromZeroToOne() {
        func fraction(_ phase: SmartScanPhase, _ done: UInt64, _ total: UInt64) -> Double {
            SmartScanProgress(
                phase: phase, done: done, total: total, reclaimableBytes: 0, current: nil
            ).fraction
        }
        XCTAssertEqual(fraction(.starting, 0, 0), 0)
        XCTAssertEqual(fraction(.searching, 1, 2), 0.05, accuracy: 0.001)
        XCTAssertEqual(fraction(.measuring, 0, 0), 0.1, accuracy: 0.001)
        XCTAssertEqual(fraction(.measuring, 4, 4), 1, accuracy: 0.001)
        XCTAssertEqual(fraction(.moving, 1, 4), 0.25, accuracy: 0.001)
    }

    func testAnOutcomeSaysWhatStayed() {
        let nothing = CleanupOutcome(
            CleanupResult(
                sessionId: nil, movedItems: 0, movedBytes: 0, stayed: [], stopped: "you stopped it",
                notReached: 2))
        XCTAssertFalse(nothing.movedAnything || nothing.isComplete)
        XCTAssertEqual(nothing.title, "Nothing was moved")
        XCTAssertEqual(nothing.detail, "2 items not reached.")
        let all = CleanupOutcome(
            CleanupResult(
                sessionId: "r1", movedItems: 2, movedBytes: 5000, stayed: [], stopped: nil,
                notReached: 0))
        XCTAssertTrue(all.isComplete)
        XCTAssertEqual(all.detail, "2 items moved.")
        XCTAssertTrue(CleanupOutcome.spaceNote.contains("when the Trash is emptied"))
    }

    func testSymbolsExist() {
        let symbols = SafetyTier.all.map(\.symbol) + CleanupCategory.all.map(\.symbol)
        for symbol in symbols + ["terminal", "stop.circle", "sparkles", "eye.slash"] {
            XCTAssertNotNil(
                NSImage(systemSymbolName: symbol, accessibilityDescription: nil), symbol)
        }
    }
}

/// Goes through UniFFI into the real Rust engine, and audits the Mac it runs on.
@MainActor
final class AuditModelTests: XCTestCase {
    private var home: URL!

    override func setUp() async throws {
        home = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        let agents = home.appending(path: "Library/LaunchAgents")
        try FileManager.default.createDirectory(at: agents, withIntermediateDirectories: true)
        let agent = ["Label": "t.gone", "Program": "/sweep-no-such-program"]
        try PropertyListEncoder().encode(agent).write(to: agents.appending(path: "t.gone.plist"))
    }

    override func tearDown() async throws {
        try FileManager.default.removeItem(at: home)
    }

    func testAnAuditFindsALaunchAgentWithoutItsProgram() async throws {
        let model = AuditModel()
        let task = model.start(home: home)
        XCTAssertTrue(model.isRunning)
        XCTAssertNil(model.start(home: home))
        await task?.value

        guard case .finished(let summary) = model.state else {
            return XCTFail("unexpected state: \(model.state)")
        }
        let item = try XCTUnwrap(summary.items.first { $0.name == "t.gone" })
        XCTAssertEqual(item.kind, .launchAgent)
        XCTAssertEqual(item.severity, .review)
        XCTAssertEqual(item.programExists, false)
        XCTAssertNotNil(item.reveal)

        let shown = summary.groups(.review).flatMap(\.items)
        XCTAssertTrue(shown.contains(item))
        XCTAssertEqual(shown.count, summary.count(.review))
        XCTAssertFalse(summary.groups(.info).flatMap(\.items).contains(item))
        XCTAssertEqual(summary.groups(nil).flatMap(\.items).count, summary.items.count)
    }

    func testAFailedAuditExplainsItself() async {
        let model = AuditModel()
        await model.start(home: URL(filePath: "/sweep-no-such-home"))?.value
        guard case .failed(let message) = model.state else {
            return XCTFail("unexpected state: \(model.state)")
        }
        XCTAssertTrue(message.contains("/sweep-no-such-home"), message)
    }

    func testHiddenCharactersInNamesAreShown() {
        XCTAssertEqual("a\u{202E}b\n".revealingHiddenCharacters, "a\u{FFFD}b\u{FFFD}")
        XCTAssertEqual("Zoë 日本".revealingHiddenCharacters, "Zoë 日本")
    }

    func testSeveritySymbolsExist() {
        for severity in AuditSeverity.inOrder {
            XCTAssertNotNil(
                NSImage(systemSymbolName: severity.symbol, accessibilityDescription: nil))
        }
    }
}

/// Reads the memory of the Mac the tests run on.
@MainActor
final class MemoryModelTests: XCTestCase {
    func testRefreshingReadsThisMac() async throws {
        let model = MemoryModel()
        XCTAssertNil(model.report)
        await model.refresh()
        await model.refresh()

        let report = try XCTUnwrap(model.report, model.failure ?? "")
        XCTAssertNil(model.failure)
        XCTAssertEqual(report.totals.totalBytes, ProcessInfo.processInfo.physicalMemory)
        XCTAssertNotNil(report.totals.pressure)
        XCTAssertNotNil(report.totals.availablePercent)
        XCTAssertNotNil(report.totals.swapUsedBytes)
        let me = try XCTUnwrap(
            report.processes.first { $0.pid == ProcessInfo.processInfo.processIdentifier })
        XCTAssertGreaterThan(me.footprintBytes, 0)
        XCTAssertNotNil(me.cpuPercent, "the second sample knows the processor use")
        XCTAssertFalse(report.apps.isEmpty)
    }

    func testAnOpenScreenKeepsWatching() async throws {
        let model = MemoryModel()
        model.screenAppeared()
        for _ in 0..<100 where model.report == nil {
            try await Task.sleep(for: .milliseconds(50))
        }
        XCTAssertNotNil(model.report)
        model.screenDisappeared()
    }

    func testEverySuspectHasARealSymbol() {
        let kinds: [MemorySuspectKind] = [
            .growing, .orphanedHelper, .idleDevServer, .bootedSimulator,
        ]
        for kind in kinds {
            XCTAssertNotNil(
                NSImage(systemSymbolName: kind.symbol, accessibilityDescription: nil), kind.symbol)
        }
    }
}

/// The real sampler once, made-up numbers otherwise.
@MainActor
final class StatsModelTests: XCTestCase {
    private var suite = ""
    private var defaults: UserDefaults!

    override func setUp() async throws {
        suite = "sweep-tests-\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suite)
    }

    override func tearDown() async throws {
        defaults.removePersistentDomain(forName: suite)
    }

    private nonisolated static func report(
        cpu: Double? = nil, network: NetworkRate? = nil
    ) -> StatsReport {
        StatsReport(
            cpuPercent: cpu, coresPercent: cpu.map { [$0] } ?? [], memory: nil, disk: nil,
            network: network)
    }

    private func quietModel() -> StatsModel {
        StatsModel(defaults: defaults) { Self.report() }
    }

    func testTheRealSamplerKnowsThisMac() async throws {
        defaults.set(false, forKey: StatsModel.settingKey)
        let model = StatsModel(defaults: defaults)
        await model.refresh()
        XCTAssertNil(model.report?.cpuPercent, "one sample is not enough")
        try await Task.sleep(for: .milliseconds(400))
        await model.refresh()

        let report = try XCTUnwrap(model.report)
        XCTAssertTrue((0...100).contains(try XCTUnwrap(report.cpuPercent)))
        XCTAssertEqual(report.coresPercent.count, ProcessInfo.processInfo.processorCount)
        XCTAssertEqual(report.memory?.totalBytes, ProcessInfo.processInfo.physicalMemory)
        XCTAssertNotNil(report.memory?.takenPercent)
        XCTAssertNotNil(report.network)
        let disk = try XCTUnwrap(report.disk)
        let volume = try URL(filePath: "/").resourceValues(forKeys: [.volumeTotalCapacityKey])
        XCTAssertEqual(disk.totalBytes, UInt64(try XCTUnwrap(volume.volumeTotalCapacity)))
        XCTAssertLessThan(disk.freeBytes, disk.totalBytes)
        XCTAssertEqual(model.points.count, 2)
    }

    func testItSlowsDownWhenNobodyLooks() {
        let model = quietModel()
        XCTAssertEqual(model.interval, StatsModel.whileHidden)
        model.setSeen(true, in: .panel)
        XCTAssertEqual(model.interval, StatsModel.whileSeen)
        model.setSeen(true, in: .screen)
        model.setSeen(false, in: .panel)
        XCTAssertEqual(model.interval, StatsModel.whileSeen, "the screen is still there")
        model.setSeen(false, in: .screen)
        XCTAssertEqual(model.interval, StatsModel.whileHidden)
        model.showsMenuBarExtra = false
        XCTAssertNil(model.interval, "nobody needs it")
        model.setSeen(true, in: .screen)
        XCTAssertEqual(model.interval, StatsModel.whileSeen)
    }

    func testOpeningThePanelSamplesAtOnce() async throws {
        defaults.set(false, forKey: StatsModel.settingKey)
        let model = quietModel()
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertNil(model.report, "off means no samples")
        model.setSeen(true, in: .panel)
        for _ in 0..<100 where model.report == nil {
            try await Task.sleep(for: .milliseconds(20))
        }
        XCTAssertNotNil(model.report)
        model.setSeen(false, in: .panel)
    }

    func testTheMenuBarIsOnByDefaultAndTheSettingIsKept() {
        XCTAssertTrue(StatsModel.showsMenuBarExtra(in: defaults))
        let model = quietModel()
        XCTAssertTrue(model.showsMenuBarExtra)
        model.showsMenuBarExtra = false
        XCTAssertFalse(StatsModel.showsMenuBarExtra(in: defaults))
        XCTAssertFalse(quietModel().showsMenuBarExtra)
    }

    func testOnlyTheLastMinutesAreKept() {
        defaults.set(false, forKey: StatsModel.settingKey)
        let model = quietModel()
        let start = ContinuousClock.now
        for minute in 0..<10 {
            model.record(Self.report(cpu: Double(minute)), at: start + .seconds(60 * minute))
        }
        XCTAssertEqual(model.points.map(\.cpu), [4, 5, 6, 7, 8, 9])
    }

    func testCurvesAreDrawnByTimeAndStopWhereNothingIsKnown() {
        let start = ContinuousClock.now
        let samples: [(Int, Double?)] = [(0, 0), (150, 50), (200, nil), (250, 200), (300, 100)]
        let points = samples.map { StatsPoint(at: start + .seconds($0.0), cpu: $0.1) }
        let lines = Sparkline.lines(points, top: 100, value: \.cpu)
        XCTAssertEqual(lines.count, 2)
        XCTAssertEqual(lines[0], [CGPoint(x: 0, y: 0), CGPoint(x: 0.5, y: 0.5)])
        XCTAssertEqual(lines[1].map(\.y), [1, 1], "never outside of the frame")
        XCTAssertEqual(lines[1][1].x, 1)
        XCTAssertTrue(Sparkline.lines(points, top: 100, value: \.sent).isEmpty)
        XCTAssertEqual(Sparkline.highest(points, [\.cpu, \.sent]), 200)
        XCTAssertNil(Sparkline.highest([StatsPoint(at: start, cpu: 0)], [\.cpu]))
    }

    func testNumbersAsText() {
        XCTAssertEqual(StatsText.percent(12.6), "13%")
        XCTAssertEqual(StatsText.percent(100.4), "100%")
        for text in [StatsText.percent(nil), StatsText.rate(nil), StatsText.disk(nil)] {
            XCTAssertEqual(text, "–", "unknown is not 0")
        }
        XCTAssertEqual(StatsText.rate(0), "0 kB/s")
        XCTAssertEqual(StatsText.rate(700), "1 kB/s")
        XCTAssertEqual(StatsText.rate(999_499), "999 kB/s")
        // The decimal point depends on the region of the Mac.
        for (rate, unit) in [(UInt64(999_500), "MB/s"), (3_400_000, "MB/s"), (.max, "GB/s")] {
            XCTAssertTrue(StatsText.rate(rate).hasSuffix(" \(unit)"), StatsText.rate(rate))
        }
        XCTAssertTrue(StatsText.disk(250_000_000_000).contains("250"))
    }

    func testTheSymbolInTheMenuBarExists() {
        for symbol in ["gauge.with.dots.needle.33percent", "cpu", "network", "internaldrive"] {
            XCTAssertNotNil(
                NSImage(systemSymbolName: symbol, accessibilityDescription: nil), symbol)
        }
    }
}

private struct UnexpectedState: Error {
    let state: String
}

/// Goes through UniFFI into the real Rust engine, with a made-up journal and
/// Trash in a temporary home folder.
@MainActor
final class HistoryModelTests: XCTestCase {
    private var home: URL!
    private var lines: [String] = []

    override func setUp() async throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // The engine refuses links in paths, and /var is one.
        let real = try XCTUnwrap(realpath(folder.path(percentEncoded: false), nil))
        defer { free(real) }
        home = URL(filePath: String(cString: real), directoryHint: .isDirectory)
        for name in [".Trash", "cache", "Library/Application Support/Undust"] {
            try FileManager.default.createDirectory(
                at: home.appending(path: name), withIntermediateDirectories: true)
        }
    }

    override func tearDown() async throws {
        try FileManager.default.removeItem(at: home)
    }

    private func path(_ relative: String) -> String {
        home.appending(path: relative).path(percentEncoded: false)
    }

    private func contents(_ relative: String) -> String? {
        try? String(contentsOf: home.appending(path: relative), encoding: .utf8)
    }

    private func record(
        _ id: String, session: String, at date: Date, rule: String, undoable: Bool,
        event: [String: Any]
    ) throws {
        let entry: [String: Any] = [
            "v": 1, "id": id, "run_id": session, "rule_id": rule, "tier": 2,
            "at_unix_ms": Int(date.timeIntervalSince1970 * 1000), "undoable": undoable,
            "event": event,
        ]
        let line = try JSONSerialization.data(withJSONObject: entry)
        lines.append(String(decoding: line, as: UTF8.self) + "\n")
        let journal = home.appending(path: "Library/Application Support/Undust/journal.jsonl")
        try lines.joined().write(to: journal, atomically: true, encoding: .utf8)
    }

    private func addTrashed(_ name: String, session: String, at date: Date) throws {
        try name.write(
            to: home.appending(path: ".Trash/\(name)"), atomically: true, encoding: .utf8)
        let attributes = try FileManager.default.attributesOfItem(atPath: path(".Trash/\(name)"))
        try record(
            name, session: session, at: date, rule: "xcode.derived_data", undoable: true,
            event: [
                "type": "trashed", "intent_id": "intent-\(name)", "allocated_bytes": 1000,
                "original_path": path("cache/\(name)"), "trashed_path": path(".Trash/\(name)"),
                "item": [
                    "inode": try XCTUnwrap(attributes[.systemFileNumber] as? Int),
                    "created_unix_ms": NSNull(),
                ] as [String: Any],
            ])
    }

    private func addCommand(session: String, at date: Date) throws {
        try record(
            "command", session: session, at: date, rule: "homebrew.cache", undoable: false,
            event: [
                "type": "command_ran", "intent_id": "i", "command": ["brew", "cleanup"],
                "exit_code": 0, "freed_bytes": 500, "error": NSNull(),
            ])
    }

    private func overview(_ model: HistoryModel) throws -> HistoryOverview {
        guard case .loaded(let overview) = model.state else {
            throw UnexpectedState(state: "\(model.state)")
        }
        return overview
    }

    func testNoJournalMeansNoSessions() async throws {
        let model = HistoryModel(home: home)
        await model.refresh()
        guard case .loaded(let overview) = model.state else {
            return XCTFail("unexpected state: \(model.state)")
        }
        XCTAssertTrue(overview.sessions.isEmpty)
        XCTAssertTrue(overview.days().isEmpty)
        XCTAssertNil(overview.freedBytes)
    }

    func testSessionsAreGroupedByDayNewestFirst() async throws {
        let now = Date.now
        let earlier = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: -3, to: now))
        try addTrashed("a", session: "r1", at: earlier)
        try addTrashed("b", session: "r1", at: earlier)
        try addCommand(session: "r2", at: now)
        let model = HistoryModel(home: home)
        await model.refresh()

        let overview = try overview(model)
        XCTAssertEqual(overview.days().map { $0.sessions.map(\.id) }, [["r2"], ["r1"]])
        XCTAssertEqual(overview.restorableBytes, 2000)
        XCTAssertEqual(overview.freedBytes, 500)
        let (command, files) = (overview.sessions[0], overview.sessions[1])
        XCTAssertFalse(command.isUndoable)
        XCTAssertEqual(command.badge, "Not undoable")
        XCTAssertEqual(command.title, "Homebrew")
        XCTAssertEqual(files.badge, "Can be restored")
        XCTAssertTrue(files.summary.hasPrefix("2 items, "), files.summary)
        XCTAssertEqual(model.expanded, ["r1"], "the latest one that can be undone starts open")
        XCTAssertEqual(model.details["r1"]?.items.map(\.status), [.inTrash, .inTrash])

        await model.toggle(command)
        XCTAssertEqual(model.details["r2"]?.commands.map(\.command), ["brew cleanup"])
        await model.askToRestore(command, onlySelected: false)
        XCTAssertNil(model.request, "a command cannot be undone")
        XCTAssertNotNil(model.outcome)
        XCTAssertThrowsError(try restoreSession(home: path(""), id: "r2")) { error in
            guard case HistoryError.NotUndoable = error else { return XCTFail("\(error)") }
        }
    }

    func testOnlySelectedItemsAreRestoredAfterAConfirmation() async throws {
        for name in ["a", "b"] { try addTrashed(name, session: "r1", at: .now) }
        let model = HistoryModel(home: home)
        await model.refresh()
        let session = try overview(model).sessions[0]
        let items = try XCTUnwrap(model.details["r1"]?.items)
        model.select(items[1], true)
        XCTAssertEqual(model.selectedItems(of: "r1").map(\.id), ["b"])

        await model.askToRestore(session, onlySelected: true)
        let request = try XCTUnwrap(model.request)
        XCTAssertEqual(request.items.map(\.id), ["b"])
        XCTAssertEqual(request.bytes, 1000)
        XCTAssertNil(contents("cache/b"), "nothing moves before the user agrees")

        await model.restore(request)
        XCTAssertEqual(contents("cache/b"), "b")
        XCTAssertNil(contents("cache/a"))
        XCTAssertNil(model.request)
        XCTAssertEqual(model.outcome?.message, "Restored 1 item.")
        XCTAssertEqual(model.outcome?.isComplete, true)
        XCTAssertTrue(model.selection.isEmpty)
        XCTAssertEqual(model.details["r1"]?.items.map(\.status), [.inTrash, .restored])
        XCTAssertEqual(try overview(model).sessions[0].badge, "1 of 2 can be restored")
    }

    func testNothingIsReplacedAndTheReasonIsShown() async throws {
        for name in ["a", "b", "c"] { try addTrashed(name, session: "r1", at: .now) }
        try FileManager.default.removeItem(at: home.appending(path: ".Trash/c"))
        let model = HistoryModel(home: home)
        await model.refresh()
        let session = try overview(model).sessions[0]
        await model.askToRestore(session, onlySelected: false)
        let request = try XCTUnwrap(model.request)
        XCTAssertEqual(request.items.map(\.id), ["a", "b"])

        // Something appears while the user reads the question.
        try "newer".write(
            to: home.appending(path: "cache/a"), atomically: true, encoding: .utf8)
        await model.restore(request)
        XCTAssertEqual(contents("cache/a"), "newer")
        XCTAssertEqual(contents(".Trash/a"), "a")
        XCTAssertEqual(contents("cache/b"), "b")
        XCTAssertEqual(model.outcome?.message, "Restored 1 of 2 items.")
        XCTAssertEqual(model.outcome?.problems.map(\.id), ["a"])
        let items = try XCTUnwrap(model.details["r1"]?.items)
        XCTAssertEqual(items.map(\.status), [.blocked, .restored, .gone])
        XCTAssertNotNil(items[0].detail)
        model.select(items[0], true)
        XCTAssertTrue(model.selection.isEmpty, "a blocked item cannot be selected")
        model.dismissOutcome()
        XCTAssertNil(model.outcome)
    }

    func testAFailureExplainsItself() async {
        let model = HistoryModel(home: URL(filePath: "/sweep-no-such-home"))
        await model.refresh()
        guard case .failed(let message) = model.state else {
            return XCTFail("unexpected state: \(model.state)")
        }
        XCTAssertTrue(message.contains("/sweep-no-such-home"), message)
    }

    func testEveryStatusHasARealSymbol() {
        for status in HistoryItemStatus.all {
            XCTAssertNotNil(
                NSImage(systemSymbolName: status.symbol, accessibilityDescription: nil),
                status.symbol)
        }
    }
}

final class SunburstTests: XCTestCase {
    private func node(_ parent: UInt32?, _ bytes: UInt64, _ kind: LensKind = .folder) -> LensNode {
        LensNode(
            id: nil, parent: parent, name: "n", path: nil, kind: kind, logicalBytes: bytes,
            allocatedBytes: bytes, files: 1, items: 1, complete: true, unmeasured: nil,
            keptBecause: nil)
    }

    func testPiecesAreInsideTheirFolderAndInProportion() {
        // The last tenth is the folder's own.
        let burst = Sunburst([
            node(nil, 100), node(0, 60), node(1, 30), node(2, 30), node(1, 15), node(0, 30),
            node(0, 0),
        ])
        let arcs = Dictionary(uniqueKeysWithValues: burst.arcs.map { ($0.id, $0) })
        XCTAssertEqual(arcs.keys.sorted(), [1, 2, 3, 4, 5], "nothing is drawn for no bytes")
        XCTAssertEqual(burst.arcs.map(\.ring), [1, 2, 3, 2, 1])
        XCTAssertEqual(burst.arcs.map(\.group), [0, 0, 0, 0, 1])
        for (id, start, end) in [
            (1, 0, 0.6), (2, 0, 0.3), (3, 0, 0.3), (4, 0.3, 0.45), (5, 0.6, 0.9),
        ] {
            XCTAssertEqual(arcs[id]!.start, start, accuracy: 1e-9)
            XCTAssertEqual(arcs[id]!.end, end, accuracy: 1e-9)
        }
    }

    func testFilesThatGrewDoNotGoAroundTwice() {
        let burst = Sunburst([node(nil, 100), node(0, 150, .file), node(0, 50, .file)])
        XCTAssertEqual(burst.arcs.map(\.end), [0.75, 1])
        XCTAssertTrue(Sunburst([node(nil, 0), node(0, 0)]).arcs.isEmpty)
    }

    func testPointsFindWhatIsThere() {
        // Three quarters, and in there a ring that is half as long.
        let burst = Sunburst([node(nil, 100), node(0, 75), node(1, 50), node(0, 25)])
        func target(_ x: Double, _ y: Double) -> Sunburst.Target? {
            burst.target(at: CGPoint(x: 100 + x, y: 100 + y), size: 200)
        }
        XCTAssertEqual(target(0, 0), .center)
        XCTAssertEqual(target(0, 29), .center)
        let first = Sunburst.radii(ring: 1, radius: 100)
        let second = Sunburst.radii(ring: 2, radius: 100)
        XCTAssertEqual(first.outer, second.inner, accuracy: 1e-9)
        let (near, far) = ((first.inner + first.outer) / 2, (second.inner + second.outer) / 2)
        XCTAssertEqual(target(near, 0), .node(1), "a quarter turn from the top")
        XCTAssertEqual(target(0, near), .node(1))
        XCTAssertEqual(target(-near * 0.7, -near * 0.7), .node(3))
        XCTAssertEqual(target(far, 0), .node(2))
        XCTAssertNil(target(-far, 1), "empty")
        XCTAssertNil(target(99, 99), "outside")
    }
}

/// Goes through UniFFI into the real Rust engine.
@MainActor
final class LensModelTests: XCTestCase {
    private var home: URL!

    override func setUp() async throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // The engine refuses links in paths, and /var is one.
        let real = try XCTUnwrap(realpath(folder.path(percentEncoded: false), nil))
        defer { free(real) }
        home = URL(filePath: String(cString: real), directoryHint: .isDirectory)
        for (file, size) in [
            ("code/target/debug", 3_000_000), ("code/main", 1_000_000), ("Documents/a", 2_000_000),
            ("b", 500_000),
        ] {
            let url = home.appending(path: file)
            try FileManager.default.createDirectory(
                at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data(repeating: 1, count: size).write(to: url)
            // Before that, macOS does not know the size on the disk.
            let handle = try FileHandle(forWritingTo: url)
            try handle.synchronize()
            try handle.close()
        }
    }

    override func tearDown() async throws {
        try FileManager.default.removeItem(at: home)
    }

    private func exists(_ relative: String) -> Bool {
        FileManager.default.fileExists(
            atPath: home.appending(path: relative).path(percentEncoded: false))
    }

    private func scanned() async throws -> LensModel {
        let model = LensModel(home: home)
        await model.start(home)?.value
        guard model.page != nil else { throw UnexpectedState(state: "\(model.state)") }
        return model
    }

    private func index(_ name: String, in model: LensModel) throws -> Int {
        try XCTUnwrap(model.page?.nodes.firstIndex { $0.name == name }, name)
    }

    func testAScanShowsTheLargestFirstAndOpensFolders() async throws {
        let model = try await scanned()
        let page = try XCTUnwrap(model.page)
        XCTAssertEqual(page.direct.map { page.nodes[$0].name }, ["code", "Documents", "b"])
        XCTAssertTrue(page.spokenSummary.hasPrefix("code "), page.spokenSummary)
        XCTAssertTrue(page.spokenSummary.contains("%, Documents "), page.spokenSummary)
        XCTAssertEqual(page.folder.files, 4)
        XCTAssertEqual(page.sunburst.arcs.filter { $0.ring == 1 }.count, 3)
        XCTAssertEqual(page.sunburst.arcs.map(\.ring).max(), 3)
        XCTAssertTrue(page.gaps.isEmpty)

        await model.open(try index("target", in: model))
        XCTAssertEqual(model.page?.trail.map(\.name).dropFirst(), ["code", "target"])
        await model.open(try index("debug", in: model))
        XCTAssertEqual(model.selected?.name, "debug", "a file is selected, not opened")
        await model.goUp()
        XCTAssertEqual(model.page?.folder.name, "code")
        XCTAssertNil(model.selected, "the selection was about another page")
        await model.goUp()
        await model.goUp()
        XCTAssertEqual(model.page?.trail.count, 1, "not above the scanned folder")

        // From an outer ring to where the file is.
        await model.open(try index("debug", in: model))
        XCTAssertEqual(model.page?.folder.name, "target")
    }

    func testWhatTheGuardRefusesIsNotEvenAskedFor() async throws {
        let model = try await scanned()
        for name in ["Documents", "a"] {
            let node = try XCTUnwrap(model.page?.nodes[index(name, in: model)])
            XCTAssertFalse(node.canBeTrashed)
            XCTAssertTrue(try XCTUnwrap(node.keptBecause).contains("~/Documents is protected"))
            await model.askToTrash(node)
            XCTAssertNil(model.request)
        }
        // Nor does the engine rely on the app for that.
        let path = home.path(percentEncoded: false)
        let tree = try LensScan(home: path, folder: path).run()
        let id = try XCTUnwrap(tree.view(folder: 0, depth: 1, top: 9, minShare: 0)
            .first { $0.name == "Documents" }?.id)
        XCTAssertThrowsError(try tree.planTrash(id: id)) { error in
            guard case LensError.Refused = error else { return XCTFail("\(error)") }
        }
        XCTAssertTrue(exists("Documents/a"))
    }

    /// Uses the real Trash of this Mac, and takes the item out of it again.
    func testAMoveNeedsAConfirmationAndCanBeUndone() async throws {
        let model = try await scanned()
        let before = try XCTUnwrap(model.page?.folder.allocatedBytes)
        await model.askToTrash(try XCTUnwrap(model.page?.nodes[index("target", in: model)]))
        let request = try XCTUnwrap(model.request, model.outcome?.message ?? "no request")
        XCTAssertEqual(request.name, "target")
        XCTAssertEqual(request.files, 1)
        XCTAssertTrue(exists("code/target/debug"), "nothing moves before the user agrees")

        await model.trash(request)
        XCTAssertNil(model.request)
        XCTAssertEqual(model.outcome?.isGood, true, model.outcome?.message ?? "")
        XCTAssertFalse(exists("code/target"))
        let after = try XCTUnwrap(model.page?.folder.allocatedBytes)
        XCTAssertLessThanOrEqual(after, before - 3_000_000)
        XCTAssertFalse(model.page?.nodes.contains { $0.name == "target" } ?? true)

        let history = HistoryModel(home: home)
        await history.refresh()
        guard case .loaded(let overview) = history.state else {
            return XCTFail("unexpected state: \(history.state)")
        }
        XCTAssertEqual(overview.sessions.map(\.title), ["Space Lens"])

        await model.undo()
        XCTAssertTrue(exists("code/target/debug"), model.outcome?.message ?? "")
        XCTAssertEqual(model.outcome?.isGood, true)
        XCTAssertEqual(model.page?.folder.allocatedBytes, before)
    }

    func testAChangeAfterTheQuestionStopsTheMove() async throws {
        let model = try await scanned()
        await model.askToTrash(try XCTUnwrap(model.page?.nodes[index("target", in: model)]))
        let request = try XCTUnwrap(model.request, model.outcome?.message ?? "no request")
        try Data(count: 10).write(to: home.appending(path: "code/target/new"))
        await model.trash(request)
        XCTAssertTrue(exists("code/target/new") && exists("code/target/debug"))
        XCTAssertEqual(model.outcome?.isGood, false)
        XCTAssertTrue(try XCTUnwrap(model.outcome?.message).contains("changed"))
    }

    func testAFailureExplainsItselfAndAScanCanBeCancelled() async throws {
        let model = LensModel(home: home)
        await model.start(home.appending(path: "missing"))?.value
        guard case .failed(let message) = model.state else {
            return XCTFail("unexpected state: \(model.state)")
        }
        XCTAssertTrue(message.contains("missing"), message)

        let task = model.start(home)
        XCTAssertTrue(model.isScanning)
        XCTAssertNil(model.start(home), "one at a time")
        model.cancel()
        await task?.value
        XCTAssertFalse(model.isScanning)
    }

    func testEveryNodeHasARealSymbol() {
        for kind in [LensKind.folder, .file, .special, .other] {
            for unmeasured in [nil, "why"] {
                let node = LensNode(
                    id: nil, parent: nil, name: "n", path: nil, kind: kind, logicalBytes: 0,
                    allocatedBytes: 0, files: 0, items: 0, complete: true, unmeasured: unmeasured,
                    keptBecause: nil)
                XCTAssertNotNil(
                    NSImage(systemSymbolName: node.symbol, accessibilityDescription: nil),
                    node.symbol)
            }
        }
    }
}

/// Goes through UniFFI into the real Rust engine, and uses the real Trash.
@MainActor
final class UninstallerModelTests: XCTestCase {
    private var home: URL!
    private let id = "com.example.sweep-test-\(UUID().uuidString.prefix(8))"

    override func setUp() async throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // The engine answers without links in paths, and /var is one.
        let real = try XCTUnwrap(realpath(folder.path(percentEncoded: false), nil))
        defer { free(real) }
        home = URL(filePath: String(cString: real), directoryHint: .isDirectory)

        let contents = home.appending(path: "Applications/Sweep Example.app/Contents")
        try FileManager.default.createDirectory(at: contents, withIntermediateDirectories: true)
        let info = ["CFBundleIdentifier": id, "CFBundleShortVersionString": "1.2"]
        try PropertyListEncoder().encode(info).write(to: contents.appending(path: "Info.plist"))
        try add("Library/Caches/\(id)")
        try add("Library/Application Support/Sweep Example")
        try add("Library/Caches/com.gone.\(id)")
    }

    override func tearDown() async throws {
        try FileManager.default.removeItem(at: home)
    }

    private func add(_ folder: String) throws {
        let url = home.appending(path: folder)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        try Data(count: 10_000).write(to: url.appending(path: "x"))
    }

    private func path(_ relative: String) -> String {
        home.appending(path: relative).path(percentEncoded: false)
    }

    private func exists(_ relative: String) -> Bool {
        FileManager.default.fileExists(atPath: path(relative))
    }

    private func modelWithExampleSelected() async throws -> UninstallerModel {
        let model = UninstallerModel(home: home)
        await model.refresh()
        model.search = "sweep exam"
        XCTAssertEqual(model.shownApps.map(\.name), ["Sweep Example"])
        await model.select(model.shownApps.first?.path)
        return model
    }

    func testOnlyExactMatchesAreSelected() async throws {
        let model = try await modelWithExampleSelected()
        let found = try XCTUnwrap(model.leftovers.value)
        XCTAssertEqual(found.app.bundleId, id)
        XCTAssertNil(found.app.blocked)
        XCTAssertEqual(found.groups.map(\.location), ["Application Support", "Caches"])
        XCTAssertEqual(found.items.map(\.confidence), [.nameOnly, .exact])
        XCTAssertEqual(model.chosenLeftovers.map(\.path), [path("Library/Caches/\(id)")])
        XCTAssertGreaterThanOrEqual(found.items[1].size.reclaimableBytes, 10_000)

        model.choose(found.items[0], true)
        XCTAssertEqual(model.chosenLeftovers.count, 2)
        await model.select(nil)
        XCTAssertTrue(model.chosenLeftovers.isEmpty)
    }

    func testUninstallingAsksFirstAndCanBeUndone() async throws {
        let model = try await modelWithExampleSelected()
        await model.askToUninstall()
        let request = try XCTUnwrap(model.request, model.outcome?.message ?? "")
        XCTAssertEqual(
            request.preview.paths,
            [path("Applications/Sweep Example.app"), path("Library/Caches/\(id)")])
        XCTAssertTrue(exists("Applications/Sweep Example.app"), "asking changes nothing")

        await model.remove(request)
        let outcome = try XCTUnwrap(model.outcome)
        XCTAssertTrue(outcome.isComplete, "\(outcome)")
        XCTAssertNotNil(outcome.sessionID)
        XCTAssertNil(model.selectedApp)
        XCTAssertFalse(exists("Applications/Sweep Example.app"))
        XCTAssertFalse(exists("Library/Caches/\(id)"))
        XCTAssertTrue(exists("Library/Application Support/Sweep Example/x"))

        await model.undo()
        XCTAssertEqual(model.outcome?.isComplete, true, "\(String(describing: model.outcome))")
        XCTAssertNil(model.outcome?.sessionID)
        XCTAssertTrue(exists("Applications/Sweep Example.app/Contents/Info.plist"))
        XCTAssertTrue(exists("Library/Caches/\(id)/x"))
        XCTAssertEqual(model.shownApps.count, 1)
    }

    func testOrphansAreNeverSelected() async throws {
        let model = UninstallerModel(home: home)
        await model.findOrphans()
        let group = try XCTUnwrap(model.orphans.value?.groups.first { $0.bundleId.contains("gone") })
        XCTAssertTrue(model.chosenOrphans.isEmpty)
        await model.askToRemoveOrphans()
        XCTAssertNil(model.request)

        model.choose(group.items[0], true)
        await model.askToRemoveOrphans()
        XCTAssertEqual(model.request?.preview.paths, group.items.map(\.path))
        XCTAssertTrue(exists("Library/Caches/com.gone.\(id)/x"))
    }

    func testConfidenceSymbolsExist() {
        for confidence in MatchConfidence.inOrder {
            XCTAssertNotNil(
                NSImage(systemSymbolName: confidence.symbol, accessibilityDescription: nil))
        }
    }
}
