import AppKit
import SweepEngine
import XCTest

final class ScreenTests: XCTestCase {
    func testTheSidebarHasNineScreensWithRealSymbols() {
        XCTAssertEqual(Screen.allCases.count, 9)
        for screen in Screen.allCases {
            XCTAssertNotNil(
                NSImage(systemSymbolName: screen.symbol, accessibilityDescription: nil),
                "\(screen.title): no symbol named \(screen.symbol)")
        }
    }
}

/// The API for the Developer screen, which does not exist yet.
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

/// Goes through UniFFI into the real Rust engine.
@MainActor
final class ScanModelTests: XCTestCase {
    private var home: URL!

    override func setUp() async throws {
        home = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        let project = home.appending(path: "Library/Developer/Xcode/DerivedData/App")
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        try Data(count: 10_000).write(to: project.appending(path: "build.o"))
    }

    override func tearDown() async throws {
        try FileManager.default.removeItem(at: home)
    }

    func testAScanReportsTiersAndFindings() async throws {
        let model = ScanModel()
        await model.start(home: home)?.value

        guard case .finished(let summary) = model.state else {
            return XCTFail("unexpected state: \(model.state)")
        }
        XCTAssertEqual(summary.tiers.map(\.tier), [.safest, .checkFirst, .personal, .keep])
        XCTAssertEqual(summary.findings.map(\.ruleId), ["xcode.derived_data"])
        XCTAssertGreaterThanOrEqual(summary.findings[0].reclaimableBytes, 10_000)
        XCTAssertEqual(summary.findings[0].category, .developer)
        XCTAssertEqual(
            summary.categories.map(\.category), [.browsers, .developer, .aiModels, .system])
        XCTAssertNotNil(summary.findings[0].inUse, "process checks work on macOS")
        XCTAssertNotEqual(summary.fullDiskAccess, .unknown)
    }

    func testAFailedScanExplainsItself() async throws {
        let model = ScanModel()
        await model.start(home: URL(filePath: "/System"))?.value

        guard case .failed(let message) = model.state else {
            return XCTFail("unexpected state: \(model.state)")
        }
        XCTAssertTrue(message.contains("protected"), message)
    }

    func testOnlyOneScanRunsAtATime() async {
        let model = ScanModel()
        let first = model.start(home: home)
        XCTAssertTrue(model.isScanning)
        XCTAssertNil(model.start(home: home))
        await first?.value
        XCTAssertFalse(model.isScanning)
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
        for name in [".Trash", "cache", "Library/Application Support/Sweep"] {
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
        let journal = home.appending(path: "Library/Application Support/Sweep/journal.jsonl")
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
