import Foundation
import Observation
import SweepEngine

/// The latest scan, shared by all screens.
@MainActor
@Observable
final class ScanModel {
    enum State {
        case idle
        case scanning
        case finished(ScanSummary)
        case failed(String)
    }

    private(set) var state = State.idle

    var isScanning: Bool {
        if case .scanning = state { true } else { false }
    }

    /// Starts a read-only scan of `home` unless one is already running.
    @discardableResult
    func start(home: URL = FileManager.default.homeDirectoryForCurrentUser) -> Task<Void, Never>? {
        guard !isScanning else { return nil }
        state = .scanning
        return Task {
            // The engine blocks, so it must not run on the main thread.
            let result = await Task.detached(priority: .userInitiated) {
                Result { try scanSummary(home: home.path(percentEncoded: false)) }
            }.value
            state = switch result {
            case .success(let summary): .finished(summary)
            case .failure(let error): .failed(Self.message(for: error))
            }
        }
    }

    private static func message(for error: Error) -> String {
        switch error {
        case EngineError.Catalog(let message), EngineError.Scan(let message): message
        default: error.localizedDescription
        }
    }
}

extension SafetyTier {
    var title: String {
        switch self {
        case .safest: "Safest"
        case .checkFirst: "Check first"
        case .personal: "Personal"
        case .keep: "Keep"
        }
    }

    var detail: String {
        switch self {
        case .safest: "Rebuildable and not in use"
        case .checkFirst: "Probably fine, but check it"
        case .personal: "Your data, for review only"
        case .keep: "Sweep will not touch this"
        }
    }
}
