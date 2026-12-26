import SweepEngine
import XCTest

/// With a made-up engine, except for the last test. No test may end a process.
@MainActor
final class FreeMemoryModelTests: XCTestCase {
    /// Remembers what the model asked for. Used off the main thread, like the engine.
    private final class Calls: @unchecked Sendable {
        private let lock = NSLock()
        private var log: [String] = []
        func add(_ call: String) { lock.withLock { log.append(call) } }
        var all: [String] { lock.withLock { log } }
    }

    private struct Broken: Error {}

    private let calls = Calls()
    private var suite = ""
    private var defaults: UserDefaults!

    override func setUp() async throws {
        suite = "sweep-tests-\(UUID().uuidString)"
        defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
    }

    override func tearDown() async throws {
        defaults.removePersistentDomain(forName: suite)
    }

    nonisolated private static func totals(
        _ pressure: MemoryPressure? = .normal
    ) -> MemoryTotals {
        MemoryTotals(
            totalBytes: 100, usedBytes: 50, appBytes: 30, wiredBytes: 10, compressedBytes: 10,
            cachedBytes: 20, freeBytes: 20, otherBytes: 10, activeBytes: 0, inactiveBytes: 0,
            pressure: pressure, availablePercent: 40, swapUsedBytes: 5)
    }

    nonisolated private static func candidate(
        _ id: String, _ kind: FreeUpKind, preselected: Bool = false
    ) -> FreeUpCandidate {
        FreeUpCandidate(
            id: id, kind: kind, name: id, app: "App", footprintBytes: 1 << 20, reason: "It is idle.",
            preselected: preselected, notPreselectedBecause: nil,
            needsCommand: kind == .shutDownSimulator)
    }

    nonisolated private static func result(
        _ names: [String], problem: String? = nil
    ) -> FreeUpResult {
        FreeUpResult(
            before: totals(.critical), after: totals(),
            processes: names.map {
                FreedProcess(
                    id: $0, kind: .stopServer, name: $0, footprintBytes: 1 << 20,
                    ended: problem == nil, problem: problem)
            }, stopped: nil)
    }

    private func model(quick: [String] = ["vite"]) -> FreeMemoryModel {
        let plan = FreeUpPlan(
            candidates: [
                Self.candidate("server-1", .stopServer, preselected: true),
                Self.candidate("app-2", .restartApp),
                Self.candidate("simulator-3", .shutDownSimulator),
            ], leftAlone: [], watchedSeconds: 900, noPurge: "No helper yet")
        let engine = FreeMemoryEngine(
            plan: { [calls] in
                calls.add("plan")
                return plan
            },
            free: { [calls] ids, agreed in
                calls.add("free \(ids.sorted().joined(separator: " ")) \(agreed)")
                return Self.result(ids)
            },
            quick: { [calls] in
                calls.add("quick")
                return Self.result(quick)
            })
        return FreeMemoryModel(
            calls: engine, defaults: defaults,
            askToNotify: { [calls] in
                calls.add("ask to notify")
                return false
            },
            notify: { [calls] in calls.add("notify: \($0.title)") })
    }

    func testThePreviewComesFirstAndOnlyTheSelectionEnds() async throws {
        let model = model()
        XCTAssertFalse(model.canFree)
        await model.freeSelected()
        XCTAssertEqual(calls.all, [], "nothing ends without a preview")

        await model.look()
        guard case .choosing(let plan) = model.state else { return XCTFail("\(model.state)") }
        XCTAssertEqual(model.selection, ["server-1"], "what the engine selected, and no more")
        model.select(plan.candidates[0], false)
        XCTAssertFalse(model.canFree)
        model.select(plan.candidates[1], true)
        await model.freeSelected()
        XCTAssertEqual(calls.all, ["plan", "free app-2 false"])
        guard case .finished(let outcome) = model.state else { return XCTFail("\(model.state)") }
        XCTAssertTrue(outcome.isGood && outcome.endedAnything)
        XCTAssertTrue(outcome.title.hasPrefix("Ended app-2"), outcome.title)
        XCTAssertEqual(outcome.before.pressure, .critical)
        XCTAssertEqual(outcome.after?.pressure, .normal)
        model.dismiss()
        guard case .idle = model.state else { return XCTFail("\(model.state)") }
    }

    func testASimulatorNeedsATick() async throws {
        let model = model()
        await model.look()
        guard case .choosing(let plan) = model.state else { return XCTFail("\(model.state)") }
        model.select(plan.candidates[2], true)
        XCTAssertFalse(model.canFree)
        await model.freeSelected()
        XCTAssertEqual(calls.all, ["plan"])
        model.agreesToCommands = true
        await model.freeSelected()
        XCTAssertEqual(calls.all, ["plan", "free server-1 simulator-3 true"])
        XCTAssertFalse(model.agreesToCommands, "the tick is only for this time")
    }

    func testActingAloneIsOffUntilTheUserTurnsItOn() async {
        let model = model()
        XCTAssertFalse(model.isAutomatic)
        await model.observe(.critical)
        XCTAssertEqual(calls.all, [])

        model.isAutomatic = true
        for _ in 0..<100 where model.canNotify == nil {
            try? await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertEqual(model.canNotify, false)
        XCTAssertTrue(self.model().isAutomatic, "it is remembered")

        let start = ContinuousClock.now
        await model.observe(.normal, at: start)
        await model.observe(.warning, at: start)
        await model.observe(nil, at: start)
        XCTAssertEqual(calls.all, ["ask to notify"])
        await model.observe(.critical, at: start)
        await model.observe(.critical, at: start + .seconds(60))
        XCTAssertEqual(calls.all.filter { $0 == "quick" }.count, 1, "not again so soon")
        XCTAssertEqual(calls.all.filter { $0.hasPrefix("notify: Ended vite") }.count, 1)
        XCTAssertNotNil(model.automaticOutcome)
        await model.observe(.critical, at: start + AutomaticTrigger.pause)
        XCTAssertEqual(calls.all.filter { $0 == "quick" }.count, 2)
    }

    func testActingAloneDoesNotInterruptTheUserOrReportNothing() async {
        let model = model(quick: [])
        model.isAutomatic = true
        await model.look()
        await model.observe(.critical)
        XCTAssertFalse(calls.all.contains("quick"), "the user is choosing")
        guard case .choosing = model.state else { return XCTFail("\(model.state)") }
        model.dismiss()
        await model.observe(.critical)
        XCTAssertTrue(calls.all.contains("quick"))
        XCTAssertFalse(calls.all.contains { $0.hasPrefix("notify") }, "nothing happened")
        XCTAssertNil(model.automaticOutcome)
    }

    func testProblemsAreShown() async {
        let outcome = FreeUpOutcome(Self.result(["vite"], problem: "it still runs"))
        XCTAssertFalse(outcome.isGood || outcome.endedAnything)
        XCTAssertEqual(outcome.title, "Nothing ended.")
        XCTAssertEqual(outcome.problems.map(\.problem), ["it still runs"])

        let broken = FreeMemoryEngine(
            plan: { throw Broken() }, free: { _, _ in throw Broken() }, quick: { throw Broken() })
        let model = FreeMemoryModel(
            calls: broken, defaults: defaults, askToNotify: { true }, notify: { _ in })
        await model.quick()
        guard case .failed = model.state else { return XCTFail("\(model.state)") }
    }

    func testEveryKindHasARealSymbol() {
        for symbol in FreeUpKind.all.map(\.symbol) + ["wind", "bell.slash"] {
            XCTAssertNotNil(
                NSImage(systemSymbolName: symbol, accessibilityDescription: nil), symbol)
        }
    }

    /// Through UniFFI. Nothing is selected before Sweep has watched for 15 minutes, so
    /// this cannot end anything on the Mac of whoever runs the tests.
    func testTheRealEngineEndsNothingRightAfterTheStart() async throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let model = FreeMemoryModel(
            calls: FreeMemoryEngine(monitor: MemoryMonitor(), home: folder), defaults: defaults,
            askToNotify: { true }, notify: { _ in })
        await model.quick()
        guard case .finished(let outcome) = model.state else { return XCTFail("\(model.state)") }
        XCTAssertFalse(outcome.endedAnything)
        XCTAssertTrue(outcome.isGood)
        XCTAssertNotNil(outcome.after)
    }
}
