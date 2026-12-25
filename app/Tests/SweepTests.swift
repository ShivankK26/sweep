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
