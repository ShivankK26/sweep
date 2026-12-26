import AppKit
import SweepEngine
import SwiftUI

/// Past cleanups by day. Restores items only after a confirmation.
struct HistoryView: View {
    @Environment(HistoryModel.self) private var history

    var body: some View {
        @Bindable var history = history
        Group {
            switch history.state {
            case .loading:
                ProgressView()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .loaded(let overview) where overview.sessions.isEmpty:
                ContentUnavailableView {
                    Label("No cleanups yet", systemImage: Screen.history.symbol)
                } description: {
                    Text("Every cleanup shows up here, also those with the sweep command.")
                    Text("What Sweep moves to the Trash can be restored until you empty it.")
                    if overview.damagedLines > 0 { DamagedNote(lines: overview.damagedLines) }
                }
            case .loaded(let overview):
                HistoryListView(overview: overview)
            case .failed(let message):
                ContentUnavailableView {
                    Label("The history is not available", systemImage: "exclamationmark.circle")
                } description: {
                    Text(message.revealingHiddenCharacters)
                } actions: {
                    Button("Try Again") { Task { await history.refresh() } }
                }
            }
        }
        .task { await history.refresh() }
        // The user may have emptied the Trash in Finder.
        .onReceive(
            NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)
        ) { _ in
            Task { await history.refresh() }
        }
        .sheet(item: $history.request) { request in
            RestoreSheet(request: request)
        }
    }
}

private struct HistoryListView: View {
    let overview: HistoryOverview
    @Environment(HistoryModel.self) private var history

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                TotalsCard(overview: overview)
                if let outcome = history.outcome {
                    OutcomeCard(outcome: outcome)
                }
                ForEach(overview.days()) { day in
                    Text(day.title)
                        .font(.headline)
                        .padding(.top, 6)
                        .accessibilityAddTraits(.isHeader)
                    ForEach(day.sessions, id: \.id) { session in
                        SessionCard(session: session)
                    }
                }
            }
            .padding(16)
        }
        .background(Color.blue.opacity(0.06).gradient)
    }
}

private struct TotalsCard: View {
    let overview: HistoryOverview

    var body: some View {
        Card {
            HStack(spacing: 32) {
                figure(localized("Cleanups"), "\(overview.sessions.count)")
                figure(localized("Can be restored"), fileSize(overview.restorableBytes))
                if let freed = overview.freedBytes {
                    figure(localized("Freed by commands"), fileSize(freed))
                }
            }
            Label(
                "Space from items in the Trash returns only once you empty the Trash. After that, Sweep cannot restore them.",
                systemImage: "info.circle"
            )
            .font(.subheadline)
            .foregroundStyle(.secondary)
            if overview.damagedLines > 0 { DamagedNote(lines: overview.damagedLines) }
        }
    }

    private func figure(_ title: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(title).font(.caption).foregroundStyle(.secondary)
            Text(value).font(.title3).monospacedDigit()
        }
        .accessibilityElement(children: .combine)
    }
}

private struct DamagedNote: View {
    let lines: UInt64

    var body: some View {
        Label(
            "\(counted(Int(lines), .line)) of the history could not be read. What they recorded is missing here, but may still be in the Trash.",
            systemImage: "exclamationmark.triangle"
        )
        .font(.subheadline)
        .foregroundStyle(.secondary)
    }
}

private struct OutcomeCard: View {
    let outcome: RestoreOutcome
    @Environment(HistoryModel.self) private var history

    var body: some View {
        Card {
            HStack {
                Label(
                    outcome.message.revealingHiddenCharacters,
                    systemImage: outcome.isComplete ? "checkmark.circle.fill" : "exclamationmark.circle"
                )
                .foregroundStyle(outcome.isComplete ? .green : .orange)
                Spacer()
                Button("Dismiss", systemImage: "xmark") { history.dismissOutcome() }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.plain)
                    .help("Dismiss")
            }
            ForEach(outcome.problems, id: \.id) { item in
                PathLabel(path: item.originalPath, detail: item.message)
            }
        }
        .announced(outcome.message)
    }
}

private struct SessionCard: View {
    let session: HistorySession
    @Environment(HistoryModel.self) private var history

    private var isExpanded: Bool { history.expanded.contains(session.id) }

    var body: some View {
        Card {
            HStack(spacing: 10) {
                Button {
                    Task { await history.toggle(session) }
                } label: {
                    header.contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityDisclosure(isExpanded, hides: "Hides the items", shows: "Shows the items")
                if session.restorableItems > 0 {
                    Button("Restore…") {
                        Task { await history.askToRestore(session, onlySelected: false) }
                    }
                    .disabled(history.isRestoring)
                    .accessibilityLabel("Restore \(session.title)")
                }
            }
            if isExpanded, let detail = history.details[session.id] {
                items(detail)
            }
        }
        // Nothing can be done about these any more.
        .opacity(session.isUndoable ? 1 : Faded.opacity)
    }

    private var header: some View {
        HStack(spacing: 10) {
            Image(systemName: "chevron.right")
                .rotationEffect(.degrees(isExpanded ? 90 : 0))
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            Image(
                systemName: session.isUndoable
                    ? "trash" : session.processes > 0 ? "memorychip" : "terminal")
                .frame(width: 24)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(session.title.revealingHiddenCharacters).lineLimit(1)
                Text("\(session.date.formatted(date: .omitted, time: .shortened)) · \(session.summary)")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            Badge(session.badge, color: session.restorableItems > 0 ? .green : .gray)
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private func items(_ detail: HistoryDetail) -> some View {
        ForEach(detail.items, id: \.id) { item in
            Divider()
            ItemRow(item: item)
        }
        ForEach(detail.commands, id: \.id) { command in
            Divider()
            CommandRow(command: command)
        }
        ForEach(detail.processes, id: \.id) { process in
            Divider()
            ProcessRow(process: process)
        }
        if session.restorableItems > 0 {
            let selected = history.selectedItems(of: session.id).count
            HStack {
                Spacer()
                Button(selected == 0 ? "Restore Selected…" : "Restore \(selected) Selected…") {
                    Task { await history.askToRestore(session, onlySelected: true) }
                }
                .disabled(selected == 0 || history.isRestoring)
            }
        }
    }
}

private struct ItemRow: View {
    let item: HistoryItem
    @Environment(HistoryModel.self) private var history

    var body: some View {
        HStack(spacing: 10) {
            Toggle(
                "Select",
                isOn: Binding {
                    history.selection.contains(item.id)
                } set: { isSelected in
                    history.select(item, isSelected)
                }
            )
            .labelsHidden()
            .toggleStyle(.checkbox)
            .disabled(!item.restorable)
            .accessibilityLabel("Select \(item.originalPath)")
            PathLabel(path: item.originalPath, detail: item.detail)
            Spacer()
            Text(fileSize(item.allocatedBytes)).monospacedDigit().foregroundStyle(.secondary)
            Badge(item.status.title, symbol: item.status.symbol, color: item.status.color)
        }
    }
}

private struct CommandRow: View {
    let command: HistoryCommand

    var body: some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(command.command.revealingHiddenCharacters).monospaced()
                Text(command.error?.revealingHiddenCharacters ?? localized("It deleted right away."))
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            Text(command.freedBytes.map { localized("Freed \(fileSize($0))") } ?? localized("Freed space unknown"))
                .monospacedDigit()
                .foregroundStyle(.secondary)
            Badge(localized("Not undoable"), color: .gray)
        }
        .accessibilityElement(children: .combine)
    }
}

private struct ProcessRow: View {
    let process: HistoryProcess

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: process.kind.symbol)
                .frame(width: 24)
                .accessibilityHidden(true)
            TitleAndDetail(
                title: process.name,
                detail: process.error ?? (process.kind == .restartApp ? localized("Restarted") : localized("Ended")))
            Spacer()
            Text(process.footprintBytes.map { localized("Used \(memorySize($0))") } ?? localized("Memory unknown"))
                .monospacedDigit()
                .foregroundStyle(.secondary)
            Badge(localized("Not undoable"), color: .gray)
        }
        .accessibilityElement(children: .combine)
    }
}

/// The name, then the folder. Other programs choose their names, so hidden
/// characters are shown.
struct PathLabel: View {
    let path: String
    var detail: String?

    var body: some View {
        let shown = path as NSString
        VStack(alignment: .leading, spacing: 2) {
            Text(shown.lastPathComponent.revealingHiddenCharacters)
                .lineLimit(1)
                .truncationMode(.middle)
            Text(
                ((shown.deletingLastPathComponent as NSString).abbreviatingWithTildeInPath)
                    .revealingHiddenCharacters
            )
            .font(.caption)
            .foregroundStyle(.secondary)
            .lineLimit(1)
            .truncationMode(.middle)
            if let detail {
                Text(detail.revealingHiddenCharacters).font(.caption).foregroundStyle(.orange)
            }
        }
        .help(path.revealingHiddenCharacters)
        .accessibilityElement(children: .combine)
    }
}

struct Badge: View {
    let title: String
    let symbol: String?
    let color: Color

    init(_ title: String, symbol: String? = nil, color: Color) {
        self.title = title
        self.symbol = symbol
        self.color = color
    }

    var body: some View {
        HStack(spacing: 4) {
            if let symbol {
                Image(systemName: symbol)
                    .foregroundStyle(color == .gray ? .secondary : color)
                    .accessibilityHidden(true)
            }
            // Not in the color: blue or red on itself is hard to read.
            Text(title).foregroundStyle(color == .gray ? .secondary : .primary)
        }
        .font(.caption)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(color.opacity(0.25), in: .capsule)
        .fixedSize()
    }
}

extension HistoryItemStatus {
    fileprivate var color: Color {
        switch self {
        case .inTrash: .green
        case .blocked: .orange
        case .restored: .blue
        case .gone: .gray
        case .unknown: .yellow
        }
    }
}

private struct RestoreSheet: View {
    let request: RestoreRequest
    @Environment(HistoryModel.self) private var history
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Restore \(counted(request.items.count, .item))?").font(.title3.bold()).accessibilityAddTraits(.isHeader)
            Text(
                "Sweep moves them from the Trash back to where they were. They will use \(fileSize(request.bytes)) there, as before."
            )
            .fixedSize(horizontal: false, vertical: true)
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(request.items, id: \.id) { item in
                        PathLabel(path: item.originalPath, detail: item.detail)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(10)
            }
            .frame(minHeight: 60, maxHeight: 220)
            .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 10))
            Text("Nothing is ever replaced. If something else is in an old place by now, the item stays in the Trash.")
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Restore") { Task { await history.restore(request) } }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 460)
    }
}
