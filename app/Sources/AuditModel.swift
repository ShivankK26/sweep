import Foundation
import Observation
import SweepEngine

/// The latest security audit.
@MainActor
@Observable
final class AuditModel {
    enum State {
        case idle
        case running
        case finished(AuditSummary)
        case failed(String)
    }

    private(set) var state = State.idle
    @ObservationIgnored private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    var isRunning: Bool {
        if case .running = state { true } else { false }
    }

    /// Starts a read-only audit unless one is already running.
    @discardableResult
    func start(home: URL = FileManager.default.homeDirectoryForCurrentUser) -> Task<Void, Never>? {
        guard !isRunning else { return nil }
        state = .running
        let browsers = BrowserConsent.isGiven(defaults)
        return Task {
            // The engine blocks, so it must not run on the main thread.
            let result = await Task.detached(priority: .userInitiated) {
                Result {
                    try securityAudit(
                        home: home.path(percentEncoded: false), mayReadBrowserProfiles: browsers)
                }
            }.value
            state = switch result {
            case .success(let summary): .finished(summary)
            case .failure(EngineError.Audit(let message)): .failed(message)
            case .failure(let error): .failed(error.localizedDescription)
            }
        }
    }
}

struct AuditGroup {
    let kind: AuditKind
    let items: [AuditItem]
}

extension AuditSummary {
    /// The items by kind, without empty groups. `nil` means every severity.
    func groups(_ severity: AuditSeverity?) -> [AuditGroup] {
        AuditKind.inOrder.compactMap { kind in
            let matching = items.filter { item in
                item.kind == kind && (severity == nil || item.severity == severity)
            }
            return matching.isEmpty ? nil : AuditGroup(kind: kind, items: matching)
        }
    }

    func count(_ severity: AuditSeverity) -> Int {
        items.count(where: { $0.severity == severity })
    }
}

extension AuditSeverity {
    static let inOrder: [AuditSeverity] = [.warning, .review, .info]

    var title: String {
        switch self {
        case .warning: localized("Warning")
        case .review: localized("Review")
        case .info: localized("Info")
        }
    }

    var symbol: String {
        switch self {
        case .warning: "exclamationmark.triangle.fill"
        case .review: "eye.fill"
        case .info: "checkmark.circle.fill"
        }
    }
}

extension AuditKind {
    static let inOrder: [AuditKind] = [
        .loginItem, .launchAgent, .launchDaemon, .systemExtension, .kernelExtension,
        .browserExtension,
    ]

    var title: String {
        switch self {
        case .loginItem: localized("Login Items")
        case .launchAgent: localized("Launch Agents")
        case .launchDaemon: localized("Launch Daemons")
        case .systemExtension: localized("System Extensions")
        case .kernelExtension: localized("Kernel Extensions")
        case .browserExtension: localized("Browser Extensions")
        }
    }

    var detail: String {
        switch self {
        case .loginItem: localized("Apps that open when you log in")
        case .launchAgent: localized("Run in the background while you are logged in")
        case .launchDaemon: localized("Run in the background for the whole Mac")
        case .systemExtension: localized("Add network, security or driver features")
        case .kernelExtension: localized("Run inside the core of macOS")
        case .browserExtension: localized("Work on the pages you open")
        }
    }
}

extension String {
    /// Other programs choose the names in an audit. This shows characters that are
    /// invisible or that change the direction of text, so that no name can pose as
    /// another one.
    var revealingHiddenCharacters: String {
        var out = UnicodeScalarView()
        for scalar in unicodeScalars {
            switch scalar.properties.generalCategory {
            case .control, .format, .lineSeparator, .paragraphSeparator: out.append("\u{FFFD}")
            default: out.append(scalar)
            }
        }
        return String(out)
    }
}
