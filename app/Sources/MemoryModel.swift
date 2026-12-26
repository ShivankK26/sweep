import Foundation
import Observation
import SweepEngine

/// The latest look at the memory, shared by all screens.
@MainActor
@Observable
final class MemoryModel {
    private(set) var report: MemoryReport?
    /// Why there is no newer report.
    private(set) var failure: String?

    /// Remembers earlier samples, which is how it notices growing and idle processes.
    @ObservationIgnored let monitor = MemoryMonitor()
    /// Gets every new report.
    @ObservationIgnored var onReport: (@MainActor (MemoryReport) -> Void)?
    @ObservationIgnored private var watching: Task<Void, Never>?

    /// From the start of the app, because Free Up Memory has to know what was idle for a
    /// while. One look takes a few milliseconds.
    func startWatching() {
        watch(every: .seconds(30), firstAfter: .seconds(5))
    }

    func screenAppeared() {
        watch(every: .seconds(3), firstAfter: .zero)
    }

    /// Slows down but keeps going: growth only shows over many minutes.
    func screenDisappeared() {
        watch(every: .seconds(30), firstAfter: .seconds(30))
    }

    private func watch(every interval: Duration, firstAfter delay: Duration) {
        watching?.cancel()
        watching = Task { [weak self] in
            try? await Task.sleep(for: delay)
            while !Task.isCancelled {
                await self?.refresh()
                try? await Task.sleep(for: interval)
            }
        }
    }

    func refresh() async {
        // The engine blocks, so it must not run on the main thread.
        let result = await Task.detached(priority: .utility) { [monitor] in
            Result { try monitor.sample() }
        }.value
        switch result {
        case .success(let report):
            self.report = report
            failure = nil
            onReport?(report)
        case .failure(EngineError.Memory(let message)):
            failure = message
        case .failure(let error):
            failure = error.localizedDescription
        }
    }
}

extension MemoryPressure {
    var title: String {
        switch self {
        case .normal: localized("Normal")
        case .warning: localized("High")
        case .critical: localized("Critical")
        }
    }

    var detail: String {
        switch self {
        case .normal: localized("Your Mac has enough memory for what it is doing.")
        case .warning: localized("Your Mac is compressing memory or moving it to disk to make room.")
        case .critical: localized("Your Mac is short of memory, and apps may slow down.")
        }
    }
}

extension MemorySuspectKind {
    var title: String {
        switch self {
        case .growing: localized("Keeps growing")
        case .orphanedHelper: localized("Left behind")
        case .idleDevServer: localized("Idle server")
        case .bootedSimulator: localized("Booted simulator")
        }
    }

    var symbol: String {
        switch self {
        case .growing: "chart.line.uptrend.xyaxis"
        case .orphanedHelper: "link"
        case .idleDevServer: "moon.zzz"
        case .bootedSimulator: "iphone"
        }
    }
}
