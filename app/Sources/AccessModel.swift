import Foundation
import Observation
import SweepEngine

/// Whether macOS lets Sweep look everywhere, and what the user decided about it.
@MainActor
@Observable
final class AccessModel {
    /// What the main window shows.
    enum Stage {
        /// The first answer takes a moment. Showing nothing avoids a flash of the
        /// wrong screen.
        case checking
        case onboarding
        case main
    }

    /// `nil` until the first check is done.
    private(set) var status: FullDiskAccess?
    /// The user chose partial mode, or already allowed access once. Remembered, so
    /// that the onboarding only comes back when the user asks for it.
    private(set) var isOnboardingDone: Bool
    private var wantsOnboarding = false

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let probe: @Sendable () -> FullDiskAccess
    @ObservationIgnored private var running: Task<Void, Never>?

    /// Sweep's own setting. The engine and the rules never see it.
    static let doneKey = "accessOnboardingDone"

    init(
        defaults: UserDefaults = .standard,
        probe: @escaping @Sendable () -> FullDiskAccess = AccessModel.askMacOS
    ) {
        self.defaults = defaults
        self.probe = probe
        isOnboardingDone = defaults.bool(forKey: Self.doneKey)
    }

    private nonisolated static func askMacOS() -> FullDiskAccess {
        #if DEBUG
            // For screenshots of the onboarding on a Mac that has access. Only this
            // model believes it, not the engine.
            if ProcessInfo.processInfo.environment["UNDUST_PRETEND_NO_ACCESS"] != nil {  // not localized: a variable
                return .notGranted
            }
        #endif
        return fullDiskAccess(
            home: FileManager.default.homeDirectoryForCurrentUser.path(percentEncoded: false))
    }

    var stage: Stage {
        switch status {
        case nil: .checking
        case .granted: .main
        case .notGranted, .unknown: wantsOnboarding || !isOnboardingDone ? .onboarding : .main
        }
    }

    /// Whether to say in the main window that something may be missing.
    var showsBanner: Bool {
        stage == .main && status != .granted
    }

    /// Asks macOS again. Only looks, and never shows a prompt.
    @discardableResult
    func check() -> Task<Void, Never> {
        if let running { return running }
        let task = Task {
            // The engine blocks, so it must not run on the main thread.
            let status = await Task.detached(priority: .userInitiated) { [probe] in probe() }.value
            running = nil
            self.status = status
            if status == .granted { finishOnboarding() }
        }
        running = task
        return task
    }

    func continueInPartialMode() {
        finishOnboarding()
    }

    /// For the banner's button.
    func showOnboarding() {
        wantsOnboarding = true
    }

    private func finishOnboarding() {
        wantsOnboarding = false
        guard !isOnboardingDone else { return }
        isOnboardingDone = true
        defaults.set(true, forKey: Self.doneKey)
    }

    /// Privacy & Security > Full Disk Access.
    static let settingsURL = URL(
        string: "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")!
}

/// The promises of the engine's path guard (`guard.rs`), in plain words.
enum NeverTouched {
    static let places: [(symbol: String, text: String)] = [
        ("gearshape.2", localized("macOS itself and its databases")),
        ("key", localized("Passwords, keychains and SSH keys")),
        ("doc", localized("Desktop, Documents, Movies, Music and Pictures")),
        ("icloud", localized("iCloud Drive and other cloud folders")),
        ("envelope", localized("Mail, Messages, calendars and browser profiles")),
    ]
}
