import Foundation
import Observation
import SweepEngine
import UserNotifications

/// What Free Up Memory needs from the engine. The calls block. Tests bring their own.
struct FreeMemoryEngine: Sendable {
    let plan: @Sendable () throws -> FreeUpPlan
    /// Ends the candidates with these ids. The second value allows commands of Xcode.
    let free: @Sendable ([String], Bool) throws -> FreeUpResult
    /// Ends what Sweep selects by itself, without a preview.
    let quick: @Sendable () throws -> FreeUpResult

    init(
        plan: @escaping @Sendable () throws -> FreeUpPlan,
        free: @escaping @Sendable ([String], Bool) throws -> FreeUpResult,
        quick: @escaping @Sendable () throws -> FreeUpResult
    ) {
        self.plan = plan
        self.free = free
        self.quick = quick
    }

    /// The monitor has to be the one that watches all the time: only that one knows what
    /// is idle.
    init(
        monitor: MemoryMonitor, home: URL = FileManager.default.homeDirectoryForCurrentUser
    ) {
        let home = home.path(percentEncoded: false)
        self.init(
            plan: { try monitor.planFreeUp(home: home) },
            free: { try monitor.freeUp(home: home, ids: $0, userAgreedToCommands: $1) },
            quick: { try monitor.freeUpQuickly(home: home) })
    }
}

/// Free Up Memory: look, choose and end, or in one go. Nothing of it can be undone.
@MainActor
@Observable
final class FreeMemoryModel {
    enum State {
        case idle
        /// macOS may be asking the user something.
        case looking
        /// The user chooses from the plan. Nothing ends before that.
        case choosing(FreeUpPlan)
        case freeing
        case finished(FreeUpOutcome)
        case failed(String)
    }

    nonisolated static let settingKey = "freesMemoryAutomatically"

    private(set) var state = State.idle
    /// Ids of candidates.
    private(set) var selection: Set<String> = []
    /// Simulators are shut down with a command of Xcode, and only if the user ticks this.
    var agreesToCommands = false

    /// Whether Sweep acts by itself when the memory runs out. Off unless the user turned
    /// it on.
    var isAutomatic: Bool {
        didSet {
            guard isAutomatic != oldValue else { return }
            defaults.set(isAutomatic, forKey: Self.settingKey)
            guard isAutomatic else { return }
            Task { canNotify = await askToNotify() }
        }
    }
    /// `false` if macOS does not let Sweep tell the user. `nil` if that is not known.
    private(set) var canNotify: Bool?
    /// What happened the last time Sweep acted by itself.
    private(set) var automaticOutcome: FreeUpOutcome?

    @ObservationIgnored private let calls: FreeMemoryEngine
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let askToNotify: @Sendable () async -> Bool
    @ObservationIgnored private let notify: @Sendable (FreeUpOutcome) -> Void
    @ObservationIgnored private var trigger = AutomaticTrigger()

    init(
        calls: FreeMemoryEngine, defaults: UserDefaults = .standard,
        askToNotify: @escaping @Sendable () async -> Bool = Notifier.askForPermission,
        notify: @escaping @Sendable (FreeUpOutcome) -> Void = Notifier.tell
    ) {
        self.calls = calls
        self.defaults = defaults
        self.askToNotify = askToNotify
        self.notify = notify
        isAutomatic = defaults.bool(forKey: Self.settingKey)
    }

    /// While something ends, nothing else may start.
    var isBusy: Bool {
        switch state {
        case .looking, .freeing: true
        default: false
        }
    }

    // MARK: With a preview

    /// Looks for what could go. Changes nothing.
    func look() async {
        guard !isBusy else { return }
        state = .looking
        agreesToCommands = false
        let result = await engine(calls.plan)
        switch result {
        case .success(let plan):
            selection = Set(plan.candidates.filter(\.preselected).map(\.id))
            state = .choosing(plan)
        case .failure(let error):
            state = .failed(error.plainMessage)
        }
    }

    func select(_ candidate: FreeUpCandidate, _ isSelected: Bool) {
        if isSelected {
            selection.insert(candidate.id)
        } else {
            selection.remove(candidate.id)
        }
    }

    var selected: [FreeUpCandidate] {
        guard case .choosing(let plan) = state else { return [] }
        return plan.candidates.filter { selection.contains($0.id) }
    }

    /// Whether the button works.
    var canFree: Bool {
        !selected.isEmpty && (agreesToCommands || !selected.contains(where: \.needsCommand))
    }

    /// Ends exactly what the user selected in the preview.
    func freeSelected() async {
        guard canFree else { return }
        let ids = selected.map(\.id)
        let agrees = agreesToCommands
        await end { [calls] in try calls.free(ids, agrees) }
    }

    func dismiss() {
        guard !isBusy else { return }
        state = .idle
        selection = []
        agreesToCommands = false
    }

    // MARK: Without one

    /// For the menu bar, and for people who do not want to choose.
    func quick() async {
        await end(calls.quick)
    }

    /// Takes every new report. Acts only if the user turned that on.
    func observe(_ pressure: MemoryPressure?, at now: ContinuousClock.Instant = .now) async {
        // Not in the middle of a choice of the user either.
        let isFree = switch state {
        case .idle, .finished, .failed: true
        case .looking, .choosing, .freeing: false
        }
        guard isAutomatic, isFree, trigger.fires(pressure, at: now) else { return }
        await end(calls.quick)
        // The user knows about the rest, and nothing happened then.
        guard case .finished(let outcome) = state, outcome.endedAnything else { return }
        automaticOutcome = outcome
        notify(outcome)
    }

    private func end(_ work: @escaping @Sendable () throws -> FreeUpResult) async {
        guard !isBusy else { return }
        state = .freeing
        let result = await engine(work)
        selection = []
        agreesToCommands = false
        state = switch result {
        case .success(let result): .finished(FreeUpOutcome(result))
        case .failure(let error): .failed(error.plainMessage)
        }
    }
}

/// Fires when the memory pressure is critical, and then not again for a while.
struct AutomaticTrigger {
    static let pause = Duration.seconds(30 * 60)

    private var last: ContinuousClock.Instant?

    mutating func fires(_ pressure: MemoryPressure?, at now: ContinuousClock.Instant) -> Bool {
        guard pressure == .critical else { return false }
        if let last, now - last < Self.pause { return false }
        last = now
        return true
    }
}

/// How it went, in words.
struct FreeUpOutcome: Sendable {
    let title: String
    /// What still runs, and what could not be opened again.
    let problems: [FreedProcess]
    let before: MemoryTotals
    let after: MemoryTotals?
    let endedAnything: Bool
    let isGood: Bool

    init(_ result: FreeUpResult) {
        let ended = result.processes.filter(\.ended)
        var parts: [String] = []
        if result.processes.isEmpty && result.stopped == nil {
            parts.append(
                localized("There was nothing to end. Sweep only ends by itself what it has seen idle for 15 minutes.")
            )
        } else if ended.isEmpty {
            parts.append(localized("Nothing ended."))
        } else {
            let names = ended.map(\.name.revealingHiddenCharacters).formatted()
            let bytes = memorySize(ended.reduce(0) { $0 + $1.footprintBytes })
            parts.append(localized("Ended \(names), which used \(bytes)."))
        }
        if let stopped = result.stopped { parts.append(localized("Stopped early: \(stopped).")) }
        title = parts.joined(separator: " ")
        problems = result.processes.filter { $0.problem != nil }
        before = result.before
        after = result.after
        endedAnything = !ended.isEmpty
        isGood = problems.isEmpty && result.stopped == nil
    }
}

/// Messages of macOS, for when Sweep acts by itself.
enum Notifier {
    /// The name of the screen that a click opens, see `NotificationClicks`.
    static let screenKey = "screen"

    static func askForPermission() async -> Bool {
        let center = UNUserNotificationCenter.current()
        return (try? await center.requestAuthorization(options: [.alert])) ?? false
    }

    static func tell(_ notice: CheckNotice) {
        let content = UNMutableNotificationContent()
        content.title = notice.title
        content.body = notice.body
        content.userInfo = [screenKey: notice.screen.rawValue]
        // One at a time: the latest check replaces the one before.
        let request = UNNotificationRequest(
            identifier: "scheduled-check", content: content, trigger: nil)
        UNUserNotificationCenter.current().add(request, withCompletionHandler: nil)
    }

    static func tell(_ outcome: FreeUpOutcome) {
        let content = UNMutableNotificationContent()
        content.title = localized("Sweep freed up memory")
        content.body = outcome.title
        content.userInfo = [screenKey: Screen.memory.rawValue]
        let request = UNNotificationRequest(
            identifier: UUID().uuidString, content: content, trigger: nil)
        UNUserNotificationCenter.current().add(request, withCompletionHandler: nil)
    }
}

extension FreeUpKind {
    /// In the order in which they are shown.
    static let all: [FreeUpKind] = [.stopServer, .quitHelper, .shutDownSimulator, .restartApp]

    var title: String {
        switch self {
        case .restartApp: localized("Growing apps")
        case .stopServer: localized("Idle servers")
        case .quitHelper: localized("Helpers left behind")
        case .shutDownSimulator: localized("Booted simulators")
        }
    }

    /// What Sweep would do.
    var effect: String {
        switch self {
        case .restartApp:
            localized("Quits the app and opens it again. Its windows may not come back as they were.")
        case .stopServer: localized("Ends the server like Ctrl-C does. Start it again when you need it.")
        case .quitHelper: localized("Ends the helper. Its app starts it again when it needs it.")
        case .shutDownSimulator: localized("Shuts it down with Xcode's simctl. Apps that run in it stop.")
        }
    }

    var symbol: String {
        switch self {
        case .restartApp: "arrow.clockwise"
        case .stopServer: "moon.zzz"
        case .quitHelper: "link"
        case .shutDownSimulator: "iphone"
        }
    }
}

/// Binary units, like Activity Monitor: a Mac with 16 GB has 16 GB.
func memorySize(_ bytes: UInt64) -> String {
    Int64(clamping: bytes).formatted(.byteCount(style: .memory, spellsOutZero: false))
}
