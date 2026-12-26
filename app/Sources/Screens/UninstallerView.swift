import AppKit
import SweepEngine
import SwiftUI

/// Apps with the files they leave behind. Moves things to the Trash only after a
/// confirmation.
struct UninstallerView: View {
    private enum Part: Hashable {
        case apps, orphans
    }

    @Environment(UninstallerModel.self) private var model
    @State private var part = Part.apps

    var body: some View {
        @Bindable var model = model
        VStack(spacing: 0) {
            Picker("Show", selection: $part) {
                Text("Installed Apps").tag(Part.apps)
                Text("Leftovers of Removed Apps").tag(Part.orphans)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(12)
            if let outcome = model.outcome {
                OutcomeCard(outcome: outcome)
                    .padding(.horizontal, 16)
                    .padding(.bottom, 12)
            }
            switch part {
            case .apps: AppsView()
            case .orphans: OrphansView()
            }
        }
        .background(Color.purple.opacity(0.06).gradient)
        .task { await model.refresh() }
        .sheet(item: $model.request) { request in
            ConfirmSheet(request: request)
        }
    }
}

private struct AppsView: View {
    @Environment(UninstallerModel.self) private var model

    var body: some View {
        switch model.apps {
        case .loading:
            ProgressView("Looking for apps…")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .failed(let message):
            FailureView(message: message) { await model.refresh() }
        case .loaded(let found):
            HStack(spacing: 0) {
                list(found).frame(minWidth: 220, maxWidth: 300)
                Divider()
                detail.frame(minWidth: 300, maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }

    private func list(_ found: InstalledApps) -> some View {
        @Bindable var model = model
        return VStack(spacing: 0) {
            TextField("Search", text: $model.search, prompt: Text("Search apps"))
                .textFieldStyle(.roundedBorder)
                .padding(.horizontal, 12)
                .padding(.bottom, 8)
            List(
                selection: Binding {
                    model.selectedApp
                } set: { path in
                    Task { await model.select(path) }
                }
            ) {
                ForEach(model.shownApps, id: \.path) { app in
                    AppRow(app: app, size: model.sizes[app.path])
                }
                if model.shownApps.isEmpty {
                    Text(model.search.isEmpty ? "No apps found" : "No app has this name")
                        .foregroundStyle(.secondary)
                }
                if !found.unreadable.isEmpty {
                    Section("Not checked") {
                        ForEach(found.unreadable, id: \.path) { place in
                            PathLabel(path: place.path, detail: place.problem)
                        }
                    }
                }
            }
            .scrollContentBackground(.hidden)
        }
    }

    @ViewBuilder
    private var detail: some View {
        if model.selectedApp == nil {
            ContentUnavailableView(
                "Select an app", systemImage: Screen.uninstaller.symbol,
                description: Text("See which files belong to it before you remove anything."))
        } else {
            switch model.leftovers {
            case .loading:
                ProgressView("Looking for its files…")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .failed(let message):
                FailureView(message: message) { await model.select(model.selectedApp) }
            case .loaded(let found):
                AppDetailView(found: found)
            }
        }
    }
}

struct AppIcon: View {
    let path: String
    let side: CGFloat

    var body: some View {
        Image(nsImage: NSWorkspace.shared.icon(forFile: path))
            .resizable()
            .frame(width: side, height: side)
            .accessibilityHidden(true)
    }
}

private struct AppRow: View {
    let app: InstalledApp
    let size: AppSize?

    var body: some View {
        HStack(spacing: 8) {
            AppIcon(path: app.path, side: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(app.name.revealingHiddenCharacters).lineLimit(1).truncationMode(.middle)
                Text(size?.text ?? localized("Measuring…"))
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
            if let blocked = app.blocked {
                Image(systemName: "lock")
                    .foregroundStyle(.secondary)
                    .help(blocked.revealingHiddenCharacters)
                    .accessibilityLabel("Cannot be uninstalled")
            }
        }
        .opacity(app.blocked == nil ? 1 : Faded.opacity)
        .accessibilityElement(children: .combine)
    }
}

private struct AppDetailView: View {
    let found: AppLeftovers
    @Environment(UninstallerModel.self) private var model

    private var app: InstalledApp { found.app }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                header
                ForEach(found.groups) { group in
                    Card {
                        Text(group.location).font(.headline).accessibilityAddTraits(.isHeader)
                        LeftoverRows(items: group.items)
                    }
                }
                if found.items.isEmpty && !app.madeByApple {
                    Card {
                        Text("Sweep found no files that belong to this app.")
                            .foregroundStyle(.secondary)
                    }
                }
                UnreadableCard(places: found.unreadable)
            }
            .padding(16)
        }
    }

    private var header: some View {
        Card {
            HStack(alignment: .top, spacing: 14) {
                AppIcon(path: app.path, side: 56)
                VStack(alignment: .leading, spacing: 3) {
                    Text(app.name.revealingHiddenCharacters).font(.title3.bold())
                    Text(
                        [app.version.map { localized("Version \($0)") }, found.appSize.text]
                            .compactMap { $0 }.joined(separator: " · ").revealingHiddenCharacters
                    )
                    .foregroundStyle(.secondary)
                    Group {
                        if let id = app.bundleId { Text(id) }
                        if let team = app.teamId { Text("Team ID \(team)") }
                    }
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
                }
                Spacer()
                Button("Uninstall…") { Task { await model.askToUninstall() } }
                    .buttonStyle(.borderedProminent)
                    .disabled(app.blocked != nil || model.isBusy)
            }
            if let blocked = app.blocked {
                Label(
                    "Sweep cannot uninstall this app: \(blocked.revealingHiddenCharacters).",
                    systemImage: "lock"
                )
                .foregroundStyle(.orange)
                .fixedSize(horizontal: false, vertical: true)
            } else if !found.items.isEmpty {
                let chosen = model.chosenLeftovers
                let bytes = chosen.reduce(found.appSize.reclaimableBytes) {
                    $0 + $1.size.reclaimableBytes
                }
                Text(
                    "The app and \(chosen.count) of \(counted(found.items.count, .leftover)) selected, \(fileSize(bytes)). Only files with the exact bundle id are selected for you."
                )
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

private struct LeftoverRows: View {
    let items: [AppLeftover]
    @Environment(UninstallerModel.self) private var model

    var body: some View {
        ForEach(items, id: \.path) { item in
            Divider()
            HStack(alignment: .top, spacing: 10) {
                Toggle(
                    "Select",
                    isOn: Binding {
                        model.isChosen(item)
                    } set: { isChosen in
                        model.choose(item, isChosen)
                    }
                )
                .labelsHidden()
                .toggleStyle(.checkbox)
                .disabled(item.blocked != nil || model.isBusy)
                .accessibilityLabel("Select \(item.path)")
                VStack(alignment: .leading, spacing: 2) {
                    PathLabel(path: item.path, detail: item.blocked)
                    Text(item.reason.revealingHiddenCharacters)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    if !item.sharedWith.isEmpty {
                        Label(
                            "May also be used by \(item.sharedWith.joined(separator: ", ").revealingHiddenCharacters)",
                            systemImage: "person.2"
                        )
                        .font(.caption)
                        .foregroundStyle(.orange)
                    }
                }
                Spacer()
                Text(item.size.text).monospacedDigit().foregroundStyle(.secondary)
                Badge(
                    item.confidence.title, symbol: item.confidence.symbol,
                    color: item.confidence.color)
            }
            .opacity(item.blocked == nil ? 1 : Faded.opacity)
        }
    }
}

private struct OrphansView: View {
    @Environment(UninstallerModel.self) private var model

    var body: some View {
        Group {
            switch model.orphans {
            case .loading:
                ProgressView("Looking for files of removed apps…")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .failed(let message):
                FailureView(message: message) { await model.findOrphans() }
            case .loaded(let found):
                list(found)
            }
        }
        .task { await model.findOrphans() }
    }

    private func list(_ found: OrphanList) -> some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                Card {
                    HStack {
                        Label(
                            found.groups.isEmpty
                                ? "Sweep found no files of apps that are gone."
                                : "No installed app has these bundle ids. They may still belong to a command line tool, so check them. Nothing is selected for you.",
                            systemImage: "info.circle"
                        )
                        .fixedSize(horizontal: false, vertical: true)
                        Spacer()
                        if !found.groups.isEmpty {
                            Button("Remove Selected…") {
                                Task { await model.askToRemoveOrphans() }
                            }
                            .disabled(model.chosenOrphans.isEmpty || model.isBusy)
                        }
                    }
                }
                ForEach(found.groups, id: \.bundleId) { group in
                    Card {
                        Text(group.bundleId).font(.headline).accessibilityAddTraits(.isHeader)
                        LeftoverRows(items: group.items)
                    }
                }
                UnreadableCard(places: found.unreadable)
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 16)
        }
    }
}

private struct UnreadableCard: View {
    let places: [UnreadablePlace]

    var body: some View {
        if !places.isEmpty {
            Card {
                Text("Not checked").font(.headline).accessibilityAddTraits(.isHeader)
                Text("Sweep could not look here, so something may be missing.")
                    .foregroundStyle(.secondary)
                ForEach(places, id: \.path) { place in
                    PathLabel(path: place.path, detail: place.problem)
                }
            }
        }
    }
}

struct FailureView: View {
    let message: String
    let retry: () async -> Void

    var body: some View {
        ContentUnavailableView {
            Label("That did not work", systemImage: "exclamationmark.circle")
        } description: {
            Text(message.revealingHiddenCharacters)
        } actions: {
            Button("Try Again") { Task { await retry() } }
        }
    }
}

private struct OutcomeCard: View {
    let outcome: RemovalOutcome
    @Environment(UninstallerModel.self) private var model

    var body: some View {
        Card {
            HStack {
                Label(
                    outcome.message.revealingHiddenCharacters,
                    systemImage: outcome.isComplete
                        ? "checkmark.circle.fill" : "exclamationmark.circle"
                )
                .foregroundStyle(outcome.isComplete ? .green : .orange)
                .fixedSize(horizontal: false, vertical: true)
                Spacer()
                if outcome.sessionID != nil {
                    Button("Undo", systemImage: "arrow.uturn.backward") {
                        Task { await model.undo() }
                    }
                    .disabled(model.isBusy)
                }
                Button("Dismiss", systemImage: "xmark") { model.dismissOutcome() }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.plain)
                    .help("Dismiss")
            }
            if outcome.sessionID != nil {
                Text("The space returns once you empty the Trash. After that, Sweep cannot undo this.")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
            if outcome.isAppStuck {
                Text(
                    "macOS may have stopped it. Check System Settings > Privacy & Security > App Management."
                )
                .font(.subheadline)
                .foregroundStyle(.secondary)
            }
            ForEach(outcome.kept, id: \.path) { item in
                PathLabel(path: item.path, detail: item.reason)
            }
        }
        .announced(outcome.message)
    }
}

private struct ConfirmSheet: View {
    let request: RemovalRequest
    @Environment(UninstallerModel.self) private var model
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) {
                if let app = request.app { AppIcon(path: app.path, side: 40) }
                Text(request.title.revealingHiddenCharacters).font(.title3.bold())
            }
            Text(
                "Sweep moves \(counted(request.preview.paths.count, .item)), \(request.preview.size.text), to the Trash. You can undo that until you empty it."
            )
            .fixedSize(horizontal: false, vertical: true)
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(request.preview.paths, id: \.self) { path in
                        PathLabel(path: path)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(10)
            }
            .frame(minHeight: 60, maxHeight: 240)
            .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 10))
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Move to Trash") { Task { await model.remove(request) } }
                    .buttonStyle(.borderedProminent)
            }
        }
        .padding(20)
        .frame(width: 480)
    }
}

extension MatchConfidence {
    fileprivate var color: Color {
        switch self {
        case .exact: .green
        case .related: .yellow
        case .nameOnly: .orange
        }
    }
}
