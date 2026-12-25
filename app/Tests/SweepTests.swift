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
