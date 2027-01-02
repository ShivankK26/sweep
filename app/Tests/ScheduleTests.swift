import AppKit
import SweepEngine
import XCTest

/// With a made-up engine, except for the last test.
@MainActor
final class ScheduleModelTests: XCTestCase {
    /// Stands in for the engine. Used off the main thread, like the real one.
    private final class Fake: @unchecked Sendable {
        private let lock = NSLock()
        private var _log: [String] = []
        private var _saved: CheckSchedule
        private var _due = false
        private var _refuses = false
        private var _warning: DiskFound?
        private var _summary = ScheduleModelTests.summary()

        init(_ saved: CheckSchedule) { _saved = saved }

        func add(_ call: String) { lock.withLock { _log.append(call) } }
        var log: [String] { lock.withLock { _log } }
        var saved: CheckSchedule {
            get { lock.withLock { _saved } }
            set { lock.withLock { _saved = newValue } }
        }
        var isDue: Bool {
            get { lock.withLock { _due } }
            set { lock.withLock { _due = newValue } }
        }
        var refuses: Bool {
            get { lock.withLock { _refuses } }
            set { lock.withLock { _refuses = newValue } }
        }
        var warning: DiskFound? {
            get { lock.withLock { _warning } }
            set { lock.withLock { _warning = newValue } }
        }
        var summary: CheckSummary {
            get { lock.withLock { _summary } }
            set { lock.withLock { _summary = newValue } }
        }

        var status: ScheduleStatus {
            let next: UInt64? = saved.frequency == .off ? nil : 4_000_000_000_000
            return ScheduleStatus(schedule: saved, nextRunUnixMs: next, lastSummary: nil)
        }
    }

    private struct Refused: LocalizedError {
        var errorDescription: String? { "choose at least one check" }
    }

    nonisolated private static let schedule = CheckSchedule(
        frequency: .off, hour: 10, minute: 0, weekday: 0, dayOfMonth: 1, smartScan: true,
        diskSpace: true, memoryPressure: false, malware: false, lowDiskBytes: 20_000_000_000)

    nonisolated private static func disk(low: Bool) -> DiskFound {
        DiskFound(
            totalBytes: 500_000_000_000, freeBytes: low ? 3_000_000_000 : 90_000_000_000,
            purgeableBytes: nil, limitBytes: 20_000_000_000, isLow: low)
    }

    nonisolated fileprivate static func summary(
        space: UInt64? = nil, diskIsLow: Bool? = nil, pressure: MemoryPressure? = nil,
        suspicious: [String]? = nil, problems: [String] = []
    ) -> CheckSummary {
        CheckSummary(
            finishedUnixMs: 1_800_000_000_000,
            smartScan: space.map {
                SpaceFound(
                    reclaimableBytes: $0, items: $0 == 0 ? 0 : 2, safestBytes: 0, partial: false)
            },
            diskSpace: diskIsLow.map(disk(low:)),
            memoryPressure: pressure.map {
                MemoryFound(totalBytes: 100, usedBytes: 50, pressure: $0)
            },
            malware: suspicious.map {
                MalwareFound(
                    knownThreats: 0, suspicious: UInt64($0.count), toReview: 3, names: $0,
                    checkedItems: 9, gaps: 1)
            },
            problems: problems)
    }

    private let fake = Fake(ScheduleModelTests.schedule)

    private func model(mayNotify: Bool = true) -> ScheduleModel {
        ScheduleModel(
            calls: ScheduleEngine(
                status: { [fake] in fake.status },
                set: { [fake] in
                    if fake.refuses { throw Refused() }
                    fake.add("set \($0.frequency) \($0.hour)")
                    fake.saved = $0
                    return fake.status
                },
                takeDue: { [fake] in
                    defer { fake.isDue = false }
                    return fake.isDue
                },
                check: { [fake] in
                    fake.add("check \($0)")
                    return fake.summary
                },
                takeDiskWarning: { [fake] in
                    defer { fake.warning = nil }
                    return fake.warning
                }),
            askToNotify: { [fake] in
                fake.add("ask")
                return mayNotify
            },
            notify: { [fake] in fake.add("notify \($0.screen.rawValue)") })
    }

    func testAsksForNotificationsOnlyWhenTurnedOn() async throws {
        let model = model(mayNotify: false)
        await model.screenAppeared()
        XCTAssertFalse(model.isOn)
        XCTAssertNil(model.nextRun)
        model.change { $0.hour = 9 }
        await model.waitUntilSaved()
        XCTAssertEqual(fake.log, ["set off 9"], "no question while it is off")

        model.change { $0.frequency = .weekly }
        await model.waitUntilSaved()
        XCTAssertEqual(fake.log.suffix(2), ["set weekly 9", "ask"])
        XCTAssertEqual(model.canNotify, false)
        XCTAssertNotNil(model.nextRun)
        model.change { $0.hour = 8 }
        await model.waitUntilSaved()
        XCTAssertEqual(fake.log.last, "set weekly 8", "and not again for every change")
    }

    func testTheLastOfSeveralChangesWins() async {
        let model = model()
        await model.load()
        for hour in UInt8(1)...5 { model.change { $0.hour = hour } }
        await model.load()
        XCTAssertEqual(model.schedule?.hour, 5, "an old answer does not take it back")
        await model.waitUntilSaved()
        XCTAssertEqual(fake.saved.hour, 5)
        XCTAssertEqual(model.schedule, fake.saved)
    }

    func testARefusedChangeGoesBack() async {
        let model = model()
        await model.load()
        fake.refuses = true
        model.change { $0.smartScan = false }
        await model.waitUntilSaved()
        XCTAssertEqual(model.schedule, Self.schedule)
        XCTAssertEqual(model.failure, "Choose at least one check")
    }

    func testADueCheckRunsOnceAndTellsTheUser() async {
        let model = model()
        await model.look()
        XCTAssertEqual(fake.log, [], "nothing is due")

        fake.isDue = true
        fake.summary = Self.summary(space: 3_000_000_000, diskIsLow: false)
        await model.look()
        await model.look()
        XCTAssertEqual(fake.log, ["check true", "notify smartScan"])
        XCTAssertNotNil(model.summary)

        fake.isDue = true
        fake.summary = Self.summary(space: 1000, diskIsLow: false, pressure: .warning)
        await model.look()
        XCTAssertEqual(fake.log.last, "check true", "nothing worth an interruption")
    }

    func testCheckNowTellsNobody() async {
        let model = model()
        fake.summary = Self.summary(diskIsLow: true)
        await model.checkNow()
        XCTAssertEqual(fake.log, ["check false"])
        XCTAssertEqual(model.summary?.lines.map(\.needsAttention), [true])
    }

    func testTheDiskIsWatchedBetweenRuns() async {
        let model = model()
        fake.warning = Self.disk(low: true)
        await model.look()
        await model.look()
        XCTAssertEqual(fake.log, ["notify smartScan"])
    }

    func testTheMostImportantThingComesFirst() throws {
        let all = Self.summary(
            space: 3_000_000_000, diskIsLow: true, pressure: .critical, suspicious: ["Bad"])
        let notice = try XCTUnwrap(CheckNotice(all))
        XCTAssertEqual(notice.screen, .securityAudit)
        XCTAssertTrue(notice.body.hasPrefix("Bad. Nothing was removed. "), notice.body)
        XCTAssertTrue(notice.body.contains("Your disk is almost full. "), notice.body)
        XCTAssertEqual(CheckNotice(Self.summary(pressure: .critical))?.screen, .memory)
        XCTAssertNil(CheckNotice(Self.summary(space: 0, diskIsLow: false, suspicious: [])))
        XCTAssertNil(CheckNotice(Self.summary(problems: ["it broke"])))

        XCTAssertEqual(all.lines.count, 4)
        let malware = Self.summary(suspicious: []).lines[0]
        XCTAssertEqual(
            malware.detail, "Nothing suspicious found. 1 place could not be read completely.")
        XCTAssertEqual(Self.summary(problems: ["it broke"]).lines[0].detail, "it broke")
        for symbol in all.lines.map(\.symbol) + ["calendar.badge.clock", "info.circle"] {
            XCTAssertNotNil(
                NSImage(systemSymbolName: symbol, accessibilityDescription: nil), symbol)
        }
    }

    func testLooksAgainInTime() {
        let now = Date.now
        XCTAssertEqual(ScheduleModel.untilNextLook(nextRun: nil, now: now), ScheduleModel.pause)
        for (seconds, expected) in [(3600.0, 300), (60, 60), (0, 1), (-500, 1)] {
            let pause = ScheduleModel.untilNextLook(
                nextRun: now.addingTimeInterval(seconds), now: now)
            XCTAssertEqual(pause.components.seconds, Int64(expected), "\(seconds)")
        }
    }

    func testDaysAndTimes() {
        var calendar = Calendar(identifier: .gregorian)
        calendar.locale = Locale(identifier: "en_US")
        XCTAssertEqual(ScheduleText.weekday(0, calendar: calendar), "Monday")
        XCTAssertEqual(ScheduleText.weekday(6, calendar: calendar), "Sunday")
        let time = ScheduleText.date(hour: 23, minute: 5, calendar: calendar)
        XCTAssertEqual(calendar.component(.hour, from: time), 23)
        XCTAssertEqual(calendar.component(.minute, from: time), 5)
        let limits = ScheduleText.limits(including: 7_000_000_000)
        XCTAssertTrue(limits.contains(7_000_000_000) && limits == limits.sorted())
    }

    func testADamagedScheduleCanBeReplaced() async throws {
        let home = FileManager.default.temporaryDirectory
            .appending(path: "sweep-schedule-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: home) }
        let folder = home.appending(path: "Library/Application Support/Undust")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data("{".utf8).write(to: folder.appending(path: "schedule.json"))
        let model = ScheduleModel(
            calls: ScheduleEngine(home: home), askToNotify: { true }, notify: { _ in })
        await model.look()
        XCTAssertNil(model.schedule)
        XCTAssertNotNil(model.failure)
        await model.startOver()
        XCTAssertNil(model.failure)
        XCTAssertEqual(model.schedule, defaultSchedule())
    }

    /// The real engine, in a home folder of its own.
    func testARealCheckChangesNothing() async throws {
        let home = FileManager.default.temporaryDirectory
            .appending(path: "sweep-schedule-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: home) }
        let cache = home.appending(path: "Library/Developer/Xcode/DerivedData/App-1")
        try FileManager.default.createDirectory(at: cache, withIntermediateDirectories: true)
        try Data(count: 50_000).write(to: cache.appending(path: "x"))

        let model = ScheduleModel(
            calls: ScheduleEngine(home: home), askToNotify: { true }, notify: { _ in })
        await model.load()
        model.change {
            $0.frequency = .daily
            $0.memoryPressure = true
        }
        await model.waitUntilSaved()
        XCTAssertNil(model.failure)
        let next = try XCTUnwrap(model.nextRun)
        XCTAssertTrue(next > .now && next < .now.addingTimeInterval(2 * 24 * 3600))
        XCTAssertEqual(Calendar.current.component(.hour, from: next), 10, "local time")

        await model.look()
        XCTAssertNil(model.summary, "not due yet")
        await model.checkNow()
        let summary = try XCTUnwrap(model.summary, model.failure ?? "")
        XCTAssertGreaterThan(try XCTUnwrap(summary.smartScan).reclaimableBytes, 40_000)
        XCTAssertNotNil(summary.memoryPressure)
        XCTAssertGreaterThan(try XCTUnwrap(summary.diskSpace).totalBytes, 0)
        XCTAssertEqual(summary.problems, [])
        XCTAssertTrue(
            FileManager.default.fileExists(atPath: cache.appending(path: "x").path))
    }
}

/// The texts come from the catalog, which the tests have a copy of.
final class LocalizedTests: XCTestCase {
    func testPlurals() {
        XCTAssertEqual(counted(0, .item), "0 items")
        XCTAssertEqual(counted(1, .item), "1 item")
        XCTAssertEqual(counted(2, .process), "2 processes")
        XCTAssertEqual(counted(1, .process), "1 process")
        XCTAssertEqual(counted(1, .knownThreat), "1 known threat")
        XCTAssertEqual(counted(1, .smallerItem), "1 smaller item")
        XCTAssertEqual(counted(12_345, .file), "\(12_345.formatted()) files")
    }

    func testTextsWithValues() {
        XCTAssertEqual(localized("Restored \(1) of \(counted(2, .item))."), "Restored 1 of 2 items.")
    }
}

/// What VoiceOver says about pictures.
@MainActor
final class SpokenChartTests: XCTestCase {
    func testACurveInWords() {
        let start = ContinuousClock.now
        let points = [20.0, 3, 41].enumerated().map {
            StatsPoint(at: start + .seconds($0.offset), cpu: $0.element)
        }
        let spoken = Sparkline.spoken(points, \.cpu) { StatsText.percent($0) }
        XCTAssertEqual(spoken, "In the last 5 minutes from 3% to 41%")
        XCTAssertEqual(Sparkline.spoken(points, \.sent) { "\($0)" }, "", "nothing is known")
        XCTAssertEqual(Sparkline.spoken([points[0]], \.cpu) { "\($0)" }, "", "no curve yet")
    }
}
