import AppKit
import SweepEngine
import SwiftUI

/// Installed apps and where to get newer versions. Sweep installs nothing.
struct UpdatesView: View {
    @Environment(UpdatesModel.self) private var updates

    var body: some View {
        Group {
            switch updates.state {
            case .loading:
                ProgressView("Looking for apps…")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .failed(let message):
                FailureView(message: message) { await updates.refresh() }
            case .loaded(let list):
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 14) {
                        OnlineCard(list: list)
                        if list.apps.isEmpty {
                            Text("There are no apps in the Applications folders.")
                                .foregroundStyle(.secondary)
                        }
                        ForEach(list.groups) { GroupCard(group: $0) }
                    }
                    .padding(16)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color.purple.opacity(0.06).gradient)
        .task { await updates.refresh() }
    }
}

/// The switch for going online, what that means, and how the last check went.
private struct OnlineCard: View {
    let list: AppVersionList
    @Environment(UpdatesModel.self) private var updates

    var body: some View {
        @Bindable var updates = updates
        Card {
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: Screen.updates.symbol)
                    .font(.title2)
                    .foregroundStyle(.purple)
                    .frame(width: 28)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.title3.bold()).accessibilityAddTraits(.isHeader)
                    Text(subtitle).font(.subheadline).foregroundStyle(.secondary)
                }
                Spacer()
                if updates.isChecking { ProgressView().controlSize(.small).accessibilityLabel("Working") }
                Button("Check Now") { Task { await updates.check() } }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                    .disabled(!updates.mayGoOnline || updates.isChecking)
            }
            Divider()
            Toggle("Let Sweep go online to look for new versions", isOn: $updates.mayGoOnline)
                .toggleStyle(.switch)
                .disabled(updates.isChecking)
            Text(
                "Off by default. Sweep then goes online only when you press Check Now. Apple gets the bundle ids of your App Store apps, and an app's developer gets a request for its update feed, as from the app itself. Homebrew sends its list of all apps and does not learn which ones you have. Nothing else leaves your Mac."
            )
            .font(.caption)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            ForEach(updates.problem.map { [$0] + list.problems } ?? list.problems, id: \.self) {
                Label($0.revealingHiddenCharacters, systemImage: "exclamationmark.circle")
                    .font(.caption)
                    .foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var title: String {
        guard list.checkedAtUnixMs != nil else { return localized("\(counted(list.apps.count, .app)) installed") }
        let available = list.apps.count { $0.kind == .available }
        return available == 0 ? localized("No newer versions found") : counted(available, .newerVersion)
    }

    private var subtitle: String {
        guard let checked = list.checkedAtUnixMs else {
            return localized("Sweep has not looked for new versions yet.")
        }
        return localized("Last checked \(timeAgo(checked)). Sweep downloads and installs nothing.")
    }
}

private struct GroupCard: View {
    let group: UpdateGroup
    @State private var isOpen: Bool

    init(group: UpdateGroup) {
        self.group = group
        _isOpen = State(initialValue: group.kind == .available || group.kind == .notChecked)
    }

    var body: some View {
        Card {
            Button {
                isOpen.toggle()
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: group.kind.symbol)
                        .foregroundStyle(group.kind.color)
                        .accessibilityHidden(true)
                    Text(group.kind.title).font(.headline)
                    Spacer()
                    Text(group.apps.count.formatted()).monospacedDigit().foregroundStyle(.secondary)
                    Image(systemName: "chevron.right")
                        .rotationEffect(.degrees(isOpen ? 90 : 0))
                        .foregroundStyle(.secondary)
                        .accessibilityHidden(true)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityDisclosure(isOpen, hides: "Hides the apps", shows: "Shows the apps")
            if isOpen {
                ForEach(group.apps, id: \.path) { app in
                    Divider()
                    AppVersionRow(app: app)
                }
            }
        }
    }
}

private struct AppVersionRow: View {
    let app: AppVersion

    private var name: String { app.name.revealingHiddenCharacters }

    var body: some View {
        HStack(spacing: 10) {
            AppIcon(path: app.path, side: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text(app.name.revealingHiddenCharacters).lineLimit(1).truncationMode(.middle)
                Text(detail.revealingHiddenCharacters)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                if let command = app.newest?.command {
                    Text(command)
                        .font(.caption.monospaced())
                        .textSelection(.enabled)
                }
            }
            .help(app.path.revealingHiddenCharacters)
            Spacer()
            if let newest = app.newest { actions(newest) }
        }
    }

    private var detail: String {
        let version = app.version ?? localized("Version unknown")
        return switch app.state {
        case .available(let newest):
            localized("\(version) → \(newest.version), says \(newest.source)")
        case .unknown(let reason): localized("\(version). Reason: \(reason)")
        case .upToDate, .notChecked, .madeByApple: version
        }
    }

    @ViewBuilder
    private func actions(_ newest: NewestVersion) -> some View {
        if let command = newest.command {
            Button("Copy Command", systemImage: "doc.on.doc") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(command, forType: .string)
            }
            .help("Run it in Terminal. Sweep does not run it.")
            .accessibilityLabel("Copy the command that updates \(name)")
        }
        if let store = newest.storeUrl.flatMap(URL.init(string:)) {
            Button("Open in App Store") { NSWorkspace.shared.open(store) }
                .accessibilityLabel("Open \(name) in the App Store")
        } else if let page = newest.page.flatMap(URL.init(string:)), page.scheme == "https" {
            Button("Open Download Page") { NSWorkspace.shared.open(page) }
                .accessibilityLabel("Open the download page of \(name)")
                .help(page.absoluteString)
        } else if newest.command == nil {
            Button("Reveal in Finder") {
                NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: app.path)])
            }
            .help("Open the app and use its own menu to update it.")
            .accessibilityLabel("Reveal \(name) in Finder")
        }
    }
}

extension UpdateGroup.Kind {
    fileprivate var color: Color {
        switch self {
        case .available: .blue
        case .upToDate: .green
        case .unknown: .orange
        case .notChecked, .madeByApple: .gray
        }
    }
}
