import Foundation
import Observation
import SweepEngine

/// Whether Sweep may read browser profiles. The Privacy screen asks, and the security
/// audit goes by the same answer.
enum BrowserConsent {
    static let key = "mayReadBrowserProfiles"

    /// `false` until the user agrees.
    static func isGiven(_ defaults: UserDefaults = .standard) -> Bool {
        defaults.bool(forKey: key)
    }
}

/// What apps may do, browser extensions, and traces that can be tidied up.
@MainActor
@Observable
final class PrivacyModel {
    enum State<Value> {
        case loading
        case ready(Value)
        case failed(String)

        var value: Value? {
            if case .ready(let value) = self { value } else { nil }
        }
    }

    private(set) var permissions = State<PermissionList>.loading
    private(set) var extensions = State<BrowserExtensionList>.loading
    private(set) var traces = State<PrivacyTraceList>.loading

    /// What the user is asked to confirm. Always a single item, and nothing moves before
    /// that.
    var request: TraceRequest?
    /// Checking, moving or restoring right now.
    private(set) var isWorking = false
    private(set) var outcome: ActionOutcome?

    private(set) var mayReadProfiles: Bool

    @ObservationIgnored private let home: String
    @ObservationIgnored private let defaults: UserDefaults

    init(
        home: URL = FileManager.default.homeDirectoryForCurrentUser,
        defaults: UserDefaults = .standard
    ) {
        self.home = home.path(percentEncoded: false)
        self.defaults = defaults
        mayReadProfiles = BrowserConsent.isGiven(defaults)
    }

    func refreshPermissions() async {
        let result = await engine { [home] in try appPermissions(home: home) }
        #if DEBUG
            // For screenshots on a Mac that has access, like in AccessModel.
            if ProcessInfo.processInfo.environment["UNDUST_PRETEND_NO_ACCESS"] != nil,  // not localized: a variable
                case .success(var list) = result
            {
                for index in list.permissions.indices { list.permissions[index].clients = [] }
                list.gaps = [AuditGap(what: "Permissions", problem: "Sweep pretends")]  // not localized: only for debugging
                permissions = .ready(list)
                return
            }
        #endif
        permissions = State(result)
    }

    func refreshExtensions() async {
        let allowed = mayReadProfiles
        let result = await engine { [home] in
            try browserExtensions(home: home, mayReadBrowserProfiles: allowed)
        }
        // The user may have changed their mind meanwhile.
        guard allowed == mayReadProfiles else { return }
        extensions = State(result)
    }

    func refreshTraces() async {
        let allowed = mayReadProfiles
        let result = await engine { [home] in
            try privacyTraces(home: home, mayReadBrowserProfiles: allowed)
        }
        guard allowed == mayReadProfiles else { return }
        traces = State(result)
    }

    /// Taking the consent back also takes away what Sweep read with it.
    func letReadProfiles(_ allowed: Bool) async {
        mayReadProfiles = allowed
        defaults.set(allowed, forKey: BrowserConsent.key)
        extensions = .loading
        await refreshExtensions()
        await refreshTraces()
    }

    /// Checks one trace, then asks the user to confirm. Changes nothing.
    func askToRemove(_ trace: PrivacyTrace) async {
        guard !isWorking, trace.canBeRemoved else { return }
        isWorking = true
        outcome = nil
        let result = await engine { [home] in
            try TraceRequest(planTraceRemoval(home: home, id: trace.id))
        }
        isWorking = false
        switch result {
        case .success(let request): self.request = request
        case .failure(let error): outcome = ActionOutcome(message: error.plainMessage)
        }
    }

    /// Moves exactly what the user saw in the request.
    func remove(_ request: TraceRequest) async {
        guard !isWorking else { return }
        isWorking = true
        self.request = nil
        let result = await engine { [home] in try removeTrace(home: home, plan: request.plan) }
        outcome = switch result {
        case .success(let result): ActionOutcome(result)
        case .failure(let error): ActionOutcome(message: error.plainMessage)
        }
        await refreshTraces()
        isWorking = false
    }

    /// Puts back what was just moved to the Trash.
    func undo() async {
        guard !isWorking, let outcome else { return }
        isWorking = true
        self.outcome = await outcome.undo(home: home) ?? outcome
        await refreshTraces()
        isWorking = false
    }

    func dismissOutcome() {
        outcome = nil
    }
}

extension PrivacyModel.State {
    @MainActor
    fileprivate init(_ result: Result<Value, any Error>) {
        self = switch result {
        case .success(let value): .ready(value)
        case .failure(let error): .failed(error.plainMessage)
        }
    }
}

struct TraceRequest: Identifiable, Sendable {
    fileprivate let plan: TraceRemovalPlan
    let trace: PrivacyTrace
    let bytes: UInt64
    let id = UUID()

    fileprivate init(_ plan: TraceRemovalPlan) {
        self.plan = plan
        trace = plan.trace()
        bytes = plan.reclaimableBytes()
    }
}

extension PrivacyTrace {
    /// The engine decides, and checks again before anything happens.
    var canBeRemoved: Bool { keptBecause == nil }

    var sizeText: String {
        guard let allocatedBytes else { return localized("Not measured") }
        let size = fileSize(allocatedBytes)
        return problem == nil ? size : localized("at least \(size)")
    }
}

extension PrivacyTraceKind {
    var symbol: String {
        switch self {
        case .downloads: "arrow.down.circle"
        case .shellHistory: "terminal"
        case .thumbnails: "photo.on.rectangle"
        case .browserHistory: "clock"
        case .browserCookies: "person.crop.circle"
        }
    }
}

extension PermissionList {
    /// Whether macOS showed none of its lists. Then an empty screen would be a lie.
    var isUnknown: Bool {
        !gaps.isEmpty && permissions.allSatisfy(\.clients.isEmpty)
    }
}

extension AppPermission {
    var allowed: [PermissionClient] {
        clients.filter { $0.decision == .allowed || $0.decision == .limited }
    }

    /// Asked for it, but may not.
    var others: [PermissionClient] {
        clients.filter { $0.decision != .allowed && $0.decision != .limited }
    }
}

extension BrowserExtension {
    var sizeText: String {
        complete ? fileSize(allocatedBytes) : localized("at least \(fileSize(allocatedBytes))")
    }

    var stateText: String {
        switch enabled {
        case true?: localized("On")
        case false?: localized("Off")
        case nil: localized("On or off is unknown")
        }
    }
}

extension BrowserProfile {
    var title: String { profile.map { "\(browser), \($0)" } ?? browser }

    /// Where the user finds the extensions if the browser does not open the page itself.
    var hint: String {
        switch browserId {
        case "com.apple.Safari": localized("In Safari: Settings > Extensions")
        case "org.mozilla.firefox": localized("In Firefox: Add-ons and Themes (Shift-Command-A)")
        default: localized("In \(browser): Extensions > Manage Extensions")
        }
    }
}
