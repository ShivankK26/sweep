import Foundation
import Observation
import OSLog
import SweepEngine

/// One look at how busy the Mac was, for the curves. `nil` is not known.
struct StatsPoint {
    let at: ContinuousClock.Instant
    var cpu: Double?
    /// How much of the memory is spoken for, 0 to 100.
    var pressure: Double?
    var received: Double?
    var sent: Double?
}

extension StatsPoint {
    init(_ report: StatsReport, at: ContinuousClock.Instant) {
        self.init(
            at: at, cpu: report.cpuPercent, pressure: report.memory?.takenPercent,
            received: report.network.map { Double($0.receivedPerSecond) },
            sent: report.network.map { Double($0.sentPerSecond) })
    }
}

extension MemoryTotals {
    /// 0 to 100, the opposite of what the system could still hand out.
    var takenPercent: Double? {
        availablePercent.map { 100 - Double(min($0, 100)) }
    }
}

/// How busy the Mac is, for the menu bar and its screen. Samples often only while
/// someone can see it.
@MainActor
@Observable
final class StatsModel {
    enum Place {
        case panel
        case screen
    }

    nonisolated static let whileSeen = Duration.seconds(2)
    /// Often enough to have a curve and a fresh number when the panel opens.
    nonisolated static let whileHidden = Duration.seconds(30)
    /// How far the curves go back.
    nonisolated static let span = Duration.seconds(5 * 60)
    nonisolated static let settingKey = "showsMenuBarExtra"

    private(set) var report: StatsReport?
    /// Oldest first. Reaches back at least `span` if there is that much.
    private(set) var points: [StatsPoint] = []

    /// Sweep's own setting. SwiftUI turns it off too, when the user drags the icon
    /// out of the menu bar.
    var showsMenuBarExtra: Bool {
        didSet {
            guard showsMenuBarExtra != oldValue else { return }
            defaults.set(showsMenuBarExtra, forKey: Self.settingKey)
            watch()
        }
    }

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let sample: @Sendable () -> StatsReport
    @ObservationIgnored private var seenIn: Set<Place> = []
    @ObservationIgnored private var watching: Task<Void, Never>?
    @ObservationIgnored private let log = Logger(
        subsystem: "io.github.shivankk26.sweep", category: "stats")

    init(defaults: UserDefaults = .standard, sample: (@Sendable () -> StatsReport)? = nil) {
        self.defaults = defaults
        if let sample {
            self.sample = sample
        } else {
            // Remembers the last sample, because use is measured between two.
            let monitor = StatsMonitor()
            self.sample = { monitor.sample() }
        }
        showsMenuBarExtra = Self.showsMenuBarExtra(in: defaults)
        watch()
    }

    /// On unless the user turned it off.
    nonisolated static func showsMenuBarExtra(in defaults: UserDefaults = .standard) -> Bool {
        defaults.object(forKey: settingKey) as? Bool ?? true
    }

    /// The time between two samples, or `nil` when nobody needs any.
    var interval: Duration? {
        if !seenIn.isEmpty { return Self.whileSeen }
        return showsMenuBarExtra ? Self.whileHidden : nil
    }

    func setSeen(_ isSeen: Bool, in place: Place) {
        let before = interval
        if isSeen { seenIn.insert(place) } else { seenIn.remove(place) }
        if interval != before { watch() }
    }

    private func watch() {
        watching?.cancel()
        watching = nil
        guard let interval else {
            log.debug("Not sampling")
            return
        }
        log.debug("Sampling every \(interval.components.seconds) s")
        // Someone who looks wants to see something now. Nobody else is in a hurry.
        let delay = report == nil || !seenIn.isEmpty ? .zero : interval
        watching = Task { [weak self] in
            // The tolerance lets macOS wake up once for several programs.
            try? await Task.sleep(for: delay, tolerance: delay / 5)
            while !Task.isCancelled {
                await self?.refresh()
                try? await Task.sleep(for: interval, tolerance: interval / 5)
            }
        }
    }

    func refresh() async {
        // The engine blocks, so it must not run on the main thread.
        let report = await Task.detached(priority: .utility) { [sample] in sample() }.value
        // Its successor may already have a newer one.
        guard !Task.isCancelled else { return }
        record(report, at: .now)
    }

    func record(_ report: StatsReport, at now: ContinuousClock.Instant) {
        self.report = report
        points.append(StatsPoint(report, at: now))
        // Keeps one older point, so that the curve begins at the edge.
        if let first = points.lastIndex(where: { now - $0.at >= Self.span }), first > 0 {
            points.removeSubrange(..<first)
        }
    }
}

/// Short texts for numbers. A dash is "not known", which is not the same as 0.
enum StatsText {
    static let unknown = "–"

    static func percent(_ value: Double?) -> String {
        guard let value else { return unknown }
        return "\(Int(min(max(value, 0), 100).rounded()))%"
    }

    /// Decimal units, as in Activity Monitor. Always at least kB, or the text would
    /// jump around all the time. `ByteCountFormatStyle` cannot do that.
    static func rate(_ bytesPerSecond: UInt64?) -> String {
        guard let bytesPerSecond else { return unknown }
        let (value, unit, digits) =
            switch Double(bytesPerSecond) {
            case ..<999_500: (Double(bytesPerSecond) / 1e3, "kB", 0)
            case ..<999_950_000: (Double(bytesPerSecond) / 1e6, "MB", 1)  // not localized: a unit
            default: (Double(bytesPerSecond) / 1e9, "GB", 1)  // not localized: a unit
            }
        return "\(value.formatted(.number.precision(.fractionLength(digits)))) \(unit)/s"
    }

    /// Decimal units, like Finder.
    static func disk(_ bytes: UInt64?) -> String {
        guard let bytes else { return unknown }
        return Int64(clamping: bytes).formatted(.byteCount(style: .file, spellsOutZero: false))
    }
}
