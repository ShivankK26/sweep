import Foundation
import Observation
import OSLog
import SweepEngine

/// What the schedule needs from the engine. The calls block. Tests bring their own.
struct ScheduleEngine: Sendable {
    let status: @Sendable () throws -> ScheduleStatus
    let set: @Sendable (CheckSchedule) throws -> ScheduleStatus
    /// Whether a run has to start now. Says so once.
    let takeDue: @Sendable () throws -> Bool
    /// Only looks. The value says whether it was the schedule and not the user.
    let check: @Sendable (Bool) throws -> CheckSummary
    /// The disk, if the user has to know now that it is almost full.
    let takeDiskWarning: @Sendable () throws -> DiskFound?
}

extension ScheduleEngine {
    init(home: URL = FileManager.default.homeDirectoryForCurrentUser) {
        let home = home.path(percentEncoded: false)
        self.init(
            status: { try scheduleStatus(home: home) },
            set: { try setSchedule(home: home, schedule: $0) },
            takeDue: { try takeDueCheck(home: home) },
            check: { try ScheduledCheck(home: home).run(remember: $0) },
            takeDiskWarning: { try SweepEngine.takeDiskWarning(home: home) })
    }
}

/// Checks that run by themselves while the app is open. They look and tell the user, and
/// never clean anything: the engine has no function for that here.
@MainActor
@Observable
final class ScheduleModel {
    /// How often to ask whether something is due. Also the most that a run can be late
    /// after the Mac woke up.
    nonisolated static let pause = Duration.seconds(5 * 60)
    /// The app has better things to do right after it started.
    nonisolated static let firstLook = Duration.seconds(20)

    /// `nil` until it was read.
    private(set) var schedule: CheckSchedule?
    /// `nil` if the schedule is off.
    private(set) var nextRun: Date?
    /// What the latest check found, whoever started it.
    private(set) var summary: CheckSummary?
    private(set) var isChecking = false
    /// Why the schedule could not be read or changed, or a check did not end.
    private(set) var failure: String?
    /// `false` if macOS does not let Sweep tell the user. `nil` if that is not known.
    private(set) var canNotify: Bool?

    @ObservationIgnored private let calls: ScheduleEngine
    @ObservationIgnored private let askToNotify: @Sendable () async -> Bool
    @ObservationIgnored private let notify: @Sendable (CheckNotice) -> Void
    @ObservationIgnored private var watching: Task<Void, Never>?
    /// Changes are saved one after the other.
    @ObservationIgnored private var saving: Task<Void, Never>?
    @ObservationIgnored private var unsaved = 0
    /// Of the user. An answer from before the latest one is out of date.
    @ObservationIgnored private var changes = 0
    @ObservationIgnored private let log = Logger(
        subsystem: "io.github.shivankk26.sweep", category: "schedule")

    init(
        calls: ScheduleEngine = ScheduleEngine(),
        askToNotify: @escaping @Sendable () async -> Bool = Notifier.askForPermission,
        notify: @escaping @Sendable (CheckNotice) -> Void = Notifier.tell
    ) {
        self.calls = calls
        self.askToNotify = askToNotify
        self.notify = notify
    }

    var isOn: Bool { schedule.map { $0.frequency != .off } ?? false }

    // MARK: Watching the clock

    /// From the start of the app. The clock that this waits for goes on while the Mac
    /// sleeps, so a run that was missed starts soon after it woke up.
    func startWatching() {
        watching?.cancel()
        watching = Task { [weak self] in
            try? await Task.sleep(for: Self.firstLook)
            while !Task.isCancelled {
                await self?.look()
                let pause = Self.untilNextLook(nextRun: self?.nextRun, now: .now)
                try? await Task.sleep(for: pause, tolerance: pause / 10)
            }
        }
    }

    /// Not later than the next run, and at least a second.
    nonisolated static func untilNextLook(nextRun: Date?, now: Date) -> Duration {
        guard let nextRun else { return pause }
        return min(pause, .seconds(max(1, nextRun.timeIntervalSince(now))))
    }

    /// Runs what is due, or only looks at the disk. Reads the schedule again, because the
    /// command line can change it too.
    func look() async {
        guard !isChecking else { return }
        switch await quietly(calls.takeDue) {
        case .success(true): await run(isScheduled: true)
        case .success(false):
            if case .success(let disk?) = await quietly(calls.takeDiskWarning) {
                notify(CheckNotice(disk))
            }
        case .failure(let error):
            log.error("Cannot use the schedule: \(error.plainMessage, privacy: .private)")
        }
        await load()
    }

    /// For the button. Tells nobody, because the user sees the result.
    func checkNow() async {
        guard !isChecking else { return }
        // With what the user has just chosen.
        await saving?.value
        await run(isScheduled: false)
    }

    private func run(isScheduled: Bool) async {
        isChecking = true
        failure = nil
        let result = await quietly { [calls] in try calls.check(isScheduled) }
        isChecking = false
        switch result {
        case .success(let summary):
            self.summary = summary
            if isScheduled, let notice = CheckNotice(summary) { notify(notice) }
        case .failure(let error):
            failure = error.plainMessage
        }
    }

    // MARK: The user's choice

    func load() async {
        let before = changes
        let result = await quietly(calls.status)
        // The end of saving shows the result.
        guard before == changes, unsaved == 0 else { return }
        show(result)
    }

    /// Asks macOS only if there is a schedule. It shows a question at most once.
    func screenAppeared() async {
        await load()
        if isOn { canNotify = await askToNotify() }
    }

    /// Saves right away. What the engine refuses goes back to what it was.
    func change(_ change: (inout CheckSchedule) -> Void) {
        guard var schedule else { return }
        let wasOn = isOn
        change(&schedule)
        guard schedule != self.schedule else { return }
        self.schedule = schedule
        failure = nil
        let turnedOn = !wasOn && isOn
        changes += 1
        unsaved += 1
        let mine = changes
        let previous = saving
        saving = Task { [schedule] in
            await previous?.value
            let result = await quietly { [calls] in try calls.set(schedule) }
            unsaved -= 1
            // A later change is on the screen already.
            if mine == changes {
                switch result {
                case .success: show(result)
                case .failure(let error):
                    await load()
                    failure = error.plainMessage
                }
            }
            if turnedOn, isOn { canNotify = await askToNotify() }
        }
    }

    /// If the file with the schedule cannot be read. The engine refuses to replace one of
    /// a newer Sweep.
    func startOver() async {
        guard schedule == nil else { return }
        failure = nil
        show(await quietly { [calls] in try calls.set(defaultSchedule()) })
    }

    /// For tests.
    func waitUntilSaved() async {
        await saving?.value
    }

    private func show(_ result: Result<ScheduleStatus, any Error>) {
        switch result {
        case .success(let status):
            schedule = status.schedule
            nextRun = status.nextRunUnixMs.map(Date.init(unixMs:))
            if let last = status.lastSummary,
                last.finishedUnixMs > summary?.finishedUnixMs ?? 0
            {
                summary = last
            }
        case .failure(let error): failure = error.plainMessage
        }
    }

    /// The engine blocks, and nobody waits for this.
    private func quietly<T: Sendable>(
        _ work: @escaping @Sendable () throws -> T
    ) async -> Result<T, any Error> {
        await Task.detached(priority: .utility) { Result { try work() } }.value
    }
}

extension Date {
    /// For a time from the engine.
    init(unixMs: UInt64) {
        self.init(timeIntervalSince1970: Double(unixMs) / 1000)
    }
}

/// A notification: what a check found that the user should know, and where to see more.
struct CheckNotice: Equatable, Sendable {
    /// Less than this is not worth an interruption.
    static let worthSaying: UInt64 = 500_000_000

    let title: String
    let body: String
    let screen: Screen

    /// `nil` if there is nothing to say. The most important thing comes first.
    init?(_ summary: CheckSummary) {
        var findings: [(title: String, detail: String, screen: Screen)] = []
        if let malware = summary.malware, malware.knownThreats + malware.suspicious > 0 {
            findings.append(
                (
                    localized("Something looks like malware"),
                    localized(
                        "\(malware.names.formatted().revealingHiddenCharacters). Nothing was removed."),
                    .securityAudit
                ))
        }
        if let disk = summary.diskSpace, disk.isLow {
            let notice = CheckNotice(disk)
            findings.append((notice.title, notice.body, notice.screen))
        }
        if let memory = summary.memoryPressure, memory.pressure == .critical {
            findings.append(
                (localized("Your Mac is short of memory"), MemoryPressure.critical.detail, .memory))
        }
        if let space = summary.smartScan, space.reclaimableBytes >= Self.worthSaying {
            findings.append(
                (
                    localized("Up to \(fileSize(space.reclaimableBytes)) could be cleaned"),
                    localized("Nothing was cleaned. You choose what goes."), .smartScan
                ))
        }
        guard let first = findings.first else { return nil }
        title = first.title
        body = ([first.detail] + findings.dropFirst().map { "\($0.title)." })
            .joined(separator: " ")
        screen = first.screen
    }

    init(_ disk: DiskFound) {
        title = localized("Your disk is almost full")
        body = localized("Only \(fileSize(disk.freeBytes)) are free. See what takes up space.")
        screen = .smartScan
    }
}
