import Foundation
import Observation
import SweepEngine

/// Installed apps and which have a newer version. Goes online only if the user turned
/// that on, and only when they ask for a check.
@MainActor
@Observable
final class UpdatesModel {
    enum State {
        case loading
        case loaded(AppVersionList)
        case failed(String)
    }

    typealias Look = @Sendable (_ home: String) throws -> AppVersionList

    private(set) var state = State.loading
    private(set) var isChecking = false
    /// Why the last check did not work. The list then shows the one before.
    private(set) var problem: String?

    /// Sweep's own setting. Off until the user changes it.
    var mayGoOnline: Bool {
        didSet { defaults.set(mayGoOnline, forKey: Self.onlineKey) }
    }

    nonisolated static let onlineKey = "looksForUpdatesOnline"

    @ObservationIgnored private let home: String
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let look: Look
    @ObservationIgnored private let checkOnline: Look

    init(
        home: URL = FileManager.default.homeDirectoryForCurrentUser,
        defaults: UserDefaults = .standard,
        look: @escaping Look = { try appVersions(home: $0) },
        checkOnline: @escaping Look = { try checkAppVersionsOnline(home: $0) }
    ) {
        self.home = home.path(percentEncoded: false)
        self.defaults = defaults
        self.look = look
        self.checkOnline = checkOnline
        mayGoOnline = defaults.bool(forKey: Self.onlineKey)
    }

    var list: AppVersionList? {
        if case .loaded(let list) = state { list } else { nil }
    }

    /// Looks at the installed apps again. Stays offline.
    func refresh() async {
        guard !isChecking else { return }
        let result = await engine { [home, look] in try look(home) }
        // A check that started in the meantime knows more.
        guard !isChecking else { return }
        show(result)
    }

    /// Goes online, but only with the user's consent.
    func check() async {
        guard mayGoOnline, !isChecking else { return }
        isChecking = true
        problem = nil
        let result = await engine { [home, checkOnline] in try checkOnline(home) }
        isChecking = false
        if case .failure(let error) = result, list != nil {
            problem = error.plainMessage
        } else {
            show(result)
        }
    }

    private func show(_ result: Result<AppVersionList, any Error>) {
        state = switch result {
        case .success(let list): .loaded(list)
        case .failure(let error): .failed(error.plainMessage)
        }
    }
}

struct UpdateGroup: Identifiable {
    enum Kind: CaseIterable {
        case available, unknown, notChecked, upToDate, madeByApple

        var title: String {
            switch self {
            case .available: localized("Newer version available")
            case .unknown: localized("Nobody could say")
            case .notChecked: localized("Not checked yet")
            case .upToDate: localized("Up to date")
            case .madeByApple: localized("Made by Apple, not checked")
            }
        }

        var symbol: String {
            switch self {
            case .available: "arrow.down.circle.fill"
            case .unknown: "questionmark.circle"
            case .notChecked: "circle.dashed"
            case .upToDate: "checkmark.circle.fill"
            case .madeByApple: "apple.logo"
            }
        }
    }

    let kind: Kind
    let apps: [AppVersion]

    var id: Kind { kind }
}

extension AppVersion {
    var kind: UpdateGroup.Kind {
        switch state {
        case .available: .available
        case .upToDate: .upToDate
        case .unknown: .unknown
        case .notChecked: .notChecked
        case .madeByApple: .madeByApple
        }
    }

    /// Set only if there is something to do.
    var newest: NewestVersion? {
        if case .available(let newest) = state { newest } else { nil }
    }
}

extension AppVersionList {
    /// What needs attention comes first. Without empty groups.
    var groups: [UpdateGroup] {
        UpdateGroup.Kind.allCases.compactMap { kind in
            let matching = apps.filter { $0.kind == kind }
            return matching.isEmpty ? nil : UpdateGroup(kind: kind, apps: matching)
        }
    }
}
