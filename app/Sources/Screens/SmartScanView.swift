import AppKit
import SweepEngine
import SwiftUI

/// Scan, choose, confirm, clean. Moves things to the Trash only after a confirmation.
struct SmartScanView: View {
    /// To show the history after a cleanup.
    @Binding var screen: Screen?
    @Environment(ScanModel.self) private var scan

    var body: some View {
        @Bindable var scan = scan
        Group {
            switch scan.state {
            case .idle: StartView()
            case .scanning: WorkingView(title: localized("Scanning"), stop: localized("Cancel"))
            case .choosing: ChoiceView()
            case .cleaning: WorkingView(title: localized("Cleaning"), stop: localized("Stop"))
            case .finished(let outcome): OutcomeView(outcome: outcome, screen: $screen)
            case .failed(let message):
                ContentUnavailableView {
                    Label("The scan did not finish", systemImage: "exclamationmark.circle")
                } description: {
                    Text(message.revealingHiddenCharacters)
                } actions: {
                    Button("Try Again") { scan.start() }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color.teal.opacity(0.06).gradient)
        // The user may have quit an app that was in the way.
        .onReceive(
            NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)
        ) { _ in
            Task { await scan.refresh() }
        }
        .sheet(item: $scan.request) { request in
            CleanSheet(request: request) { await scan.clean(request) }
        }
        .sheet(isPresented: isAskingAboutCommand) {
            if let command = scan.command {
                CommandSheet(command: command) { await scan.run(command, userAgreed: $0) }
            }
        }
    }

    private var isAskingAboutCommand: Binding<Bool> {
        Binding {
            scan.command != nil
        } set: { isShown in
            if !isShown { scan.command = nil }
        }
    }
}

// MARK: Start and progress

private struct StartView: View {
    @Environment(ScanModel.self) private var scan
    @ScaledMetric private var side = 168

    var body: some View {
        VStack(spacing: 18) {
            Text("Smart Scan").font(.largeTitle.bold()).accessibilityAddTraits(.isHeader)
            Text("See what takes up space, sorted by how safe it is to remove.")
                .foregroundStyle(.secondary)
            Button {
                scan.start()
            } label: {
                VStack(spacing: 8) {
                    Image(systemName: Screen.smartScan.symbol)
                        .font(.system(size: 40, weight: .light))
                        .accessibilityHidden(true)
                    Text("Scan").font(.title2.weight(.semibold))
                }
                .frame(width: side, height: side)
                .background(Color.teal.opacity(0.18), in: .circle)
                .overlay(Circle().strokeBorder(Color.teal.opacity(0.6), lineWidth: 2))
                .contentShape(.circle)
            }
            .buttonStyle(.plain)
            .keyboardShortcut(.defaultAction)
            .padding(.vertical, 10)
            Label(
                "A scan only looks. Nothing is cleaned until you choose it and confirm.",
                systemImage: "checkmark.shield"
            )
            .font(.subheadline)
            .foregroundStyle(.secondary)
        }
        .multilineTextAlignment(.center)
        .padding(24)
    }
}

private struct WorkingView: View {
    let title: String
    let stop: String
    @Environment(ScanModel.self) private var scan
    @State private var isStopping = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ScaledMetric private var side = 168

    var body: some View {
        let fraction = scan.progress?.fraction ?? 0
        VStack(spacing: 18) {
            ZStack {
                Circle().stroke(.quaternary, lineWidth: 10)
                Circle()
                    .trim(from: 0, to: fraction)
                    .stroke(Color.teal, style: StrokeStyle(lineWidth: 10, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: fraction)
                VStack(spacing: 4) {
                    Text("\(Int(fraction * 100)) %").font(.largeTitle).monospacedDigit()
                    if let bytes = scan.progress?.reclaimableBytes, bytes > 0 {
                        Text(fileSize(bytes))
                            .monospacedDigit()
                            .foregroundStyle(.secondary)
                    }
                }
            }
            .frame(width: side, height: side)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(title)
            .accessibilityValue("\(Int(fraction * 100)) percent")
            VStack(spacing: 4) {
                Text(scan.progress?.title ?? localized("Starting…")).font(.headline)
                Text(current)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            Button(isStopping ? localized("Stopping…") : stop) {
                isStopping = true
                scan.cancel()
            }
            .keyboardShortcut(.cancelAction)
            .disabled(isStopping)
        }
        .padding(24)
    }

    /// Never empty, so that the layout does not jump.
    private var current: String {
        let text = scan.progress?.current ?? " "
        return (text as NSString).abbreviatingWithTildeInPath.revealingHiddenCharacters
    }
}

// MARK: Choosing

private struct ChoiceView: View {
    @Environment(ScanModel.self) private var scan

    var body: some View {
        if let preview = scan.preview {
            VStack(spacing: 0) {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 14) {
                        if let notice = scan.notice {
                            Card {
                                Label(
                                    notice.revealingHiddenCharacters,
                                    systemImage: "exclamationmark.circle"
                                )
                                .foregroundStyle(.orange)
                            }
                        }
                        if !preview.offersSomething { NothingCard() }
                        ForEach(preview.tiers.filter { !$0.groups.isEmpty }, id: \.tier) { tier in
                            TierCard(tier: tier)
                        }
                        GapsCard(preview: preview)
                    }
                    .padding(16)
                }
                if preview.offersSomething { SelectionBar() }
            }
            .announced(
                preview.offersSomething
                    ? localized("Scan finished. Choose what to clean.")
                    : localized("Scan finished. Nothing to clean."))
            .toolbar {
                Button("Scan Again", systemImage: "arrow.clockwise") { scan.start() }
                    .disabled(scan.isBusy)
            }
        }
    }
}

private struct NothingCard: View {
    var body: some View {
        Card {
            Label("Nothing to clean", systemImage: "sparkles").font(.title3.bold()).accessibilityAddTraits(.isHeader)
            Text("Sweep found no caches or logs that it could remove for you.")
                .foregroundStyle(.secondary)
        }
    }
}

/// One tier. Those that Sweep never cleans start closed.
private struct TierCard: View {
    let tier: CleanupTier
    @State private var isOpen: Bool

    init(tier: CleanupTier) {
        self.tier = tier
        _isOpen = State(initialValue: tier.actionable)
    }

    var body: some View {
        Card {
            Button {
                isOpen.toggle()
            } label: {
                HStack(spacing: 12) {
                    Chevron(isOpen: isOpen)
                    Image(systemName: tier.tier.symbol)
                        .font(.title2)
                        .foregroundStyle(tier.tier.color)
                        .frame(width: 28)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(tier.tier.title).font(.title3.bold())
                        Text(tier.tier.detail).font(.subheadline).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Amount(bytes: tier.reclaimableBytes, items: tier.items)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityDisclosure(isOpen, hides: "Hides what was found", shows: "Shows what was found")
            if isOpen {
                ForEach(tier.groups, id: \.category) { group in
                    Divider()
                    GroupRow(group: group, isActionable: tier.actionable)
                    ForEach(group.entries, id: \.ruleId) { entry in
                        EntryRow(entry: entry, isActionable: tier.actionable)
                            .padding(.leading, 24)
                    }
                }
            }
        }
    }
}

struct Chevron: View {
    let isOpen: Bool

    var body: some View {
        Image(systemName: "chevron.right")
            .rotationEffect(.degrees(isOpen ? 90 : 0))
            .foregroundStyle(.secondary)
            .frame(width: 12)
            .accessibilityHidden(true)
    }
}

private struct Amount: View {
    let bytes: UInt64
    let items: UInt64

    var body: some View {
        VStack(alignment: .trailing, spacing: 1) {
            Text(fileSize(bytes)).font(.headline).monospacedDigit()
            Text(counted(Int(items), .item)).font(.caption).foregroundStyle(.secondary)
        }
    }
}

/// Selects some items at once. Shows a dash if only a part is selected.
private struct ItemsToggle: View {
    let name: String
    let items: [CleanupItem]
    @Environment(ScanModel.self) private var scan

    var body: some View {
        let amount = scan.amountSelected(of: items)
        // Two sources that disagree are what makes a checkbox show a dash.
        let sources = [amount != .none, amount == .all].map { isOn in
            Binding {
                isOn
            } set: { isOn in
                scan.select(items, isOn)
            }
        }
        Toggle("Select \(name)", sources: sources, isOn: \.self)
            .labelsHidden()
            .toggleStyle(.checkbox)
            .disabled(!items.contains(where: \.selectable) || scan.isBusy)
            .accessibilityLabel("Select \(name)")
    }
}

private struct GroupRow: View {
    let group: CleanupGroup
    let isActionable: Bool

    var body: some View {
        HStack(spacing: 10) {
            if isActionable {
                ItemsToggle(name: localized("all in \(group.category.title)"), items: group.allItems)
            }
            Label(group.category.title, systemImage: group.category.symbol)
                .font(.headline)
                .accessibilityAddTraits(.isHeader)
            Spacer()
            Text(fileSize(group.reclaimableBytes))
                .monospacedDigit()
                .foregroundStyle(.secondary)
        }
    }
}

/// What one rule found, with its items when opened.
private struct EntryRow: View {
    /// Of a long list, until the user asks for the rest.
    private static let firstItems = 25

    let entry: CleanupEntry
    let isActionable: Bool
    @Environment(ScanModel.self) private var scan
    @State private var isOpen = false
    @State private var showsAll = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                if isActionable {
                    if entry.command == nil {
                        ItemsToggle(name: entry.app, items: entry.items)
                    } else {
                        Image(systemName: "terminal")
                            .foregroundStyle(.secondary)
                            .frame(width: 14)
                            .accessibilityHidden(true)
                    }
                }
                Button {
                    isOpen.toggle()
                } label: {
                    header.contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityDisclosure(isOpen, hides: "Hides the details", shows: "Shows the details")
                if entry.command != nil { commandButton }
            }
            if let note = scan.commandNotes[entry.ruleId] {
                Label(
                    note.text.revealingHiddenCharacters,
                    systemImage: note.isDone ? "checkmark.circle" : "exclamationmark.circle"
                )
                .font(.subheadline)
                .foregroundStyle(note.isDone ? .green : .orange)
                .fixedSize(horizontal: false, vertical: true)
            }
            if isOpen { details.padding(.leading, 24) }
        }
    }

    private var header: some View {
        HStack(spacing: 10) {
            Chevron(isOpen: isOpen)
            VStack(alignment: .leading, spacing: 2) {
                Text(entry.app)
                Text(entry.explanation)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                if isActionable, let blocked = entry.blockedBecause {
                    Label("Stays: \(blocked.revealingHiddenCharacters)", systemImage: "lock")
                        .font(.caption)
                        .foregroundStyle(.orange)
                }
            }
            Spacer()
            if entry.command != nil { Badge(localized("Not undoable"), color: .orange) }
            Text(entry.sizeText).monospacedDigit()
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private var commandButton: some View {
        if scan.busyCommand == entry.ruleId {
            ProgressView().controlSize(.small).accessibilityLabel("Working")
        } else {
            Button("Check…") { Task { await scan.askToRun(entry) } }
                .disabled(scan.isBusy || scan.commandNotes[entry.ruleId]?.isDone == true)
                .help("Asks the tool what it would delete. Nothing is deleted yet.")
                .accessibilityLabel("Check \(entry.app)")
        }
    }

    @ViewBuilder
    private var details: some View {
        if let warning = entry.warning {
            Label(warning, systemImage: "exclamationmark.triangle")
                .font(.subheadline)
                .fixedSize(horizontal: false, vertical: true)
        }
        if isActionable, !entry.rebuildNotes.isEmpty {
            Label("Afterwards: \(entry.rebuildNotes)", systemImage: "arrow.clockwise")
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        if let command = entry.command {
            Text(command).font(.callout.monospaced()).textSelection(.enabled)
        }
        ForEach(showsAll ? entry.items : Array(entry.items.prefix(Self.firstItems)), id: \.path) {
            item in
            ItemRow(item: item, isSelectable: isActionable && entry.command == nil)
        }
        if !showsAll, entry.items.count > Self.firstItems {
            Button("Show All \(entry.items.count) Items") { showsAll = true }
        }
    }
}

private struct ItemRow: View {
    let item: CleanupItem
    let isSelectable: Bool

    var body: some View {
        HStack(spacing: 10) {
            if isSelectable { ItemsToggle(name: item.path, items: [item]) }
            PathLabel(path: item.path, detail: item.keptBecause)
            Spacer()
            Text(item.complete ? fileSize(item.reclaimableBytes) : localized("at least \(fileSize(item.reclaimableBytes))"))
                .monospacedDigit()
                .foregroundStyle(.secondary)
            Button("Reveal in Finder", systemImage: "folder") {
                NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: item.path)])
            }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .help("Reveal in Finder")
            .accessibilityLabel("Reveal \(item.path.fileName) in Finder")
        }
    }
}

/// What the scan could not look at. Always missing from the sizes.
private struct GapsCard: View {
    let preview: CleanupPreview
    @Environment(AccessModel.self) private var access

    var body: some View {
        if !preview.skippedAreas.isEmpty || preview.unmeasuredPlaces > 0 {
            Card {
                Label("Not looked at", systemImage: "eye.slash").font(.headline).accessibilityAddTraits(.isHeader)
                if !preview.skippedAreas.isEmpty {
                    Text(
                        "\(counted(preview.skippedAreas.count, .area)) skipped, because Sweep has no Full Disk Access: \(preview.skippedAreas.joined(separator: ", "))."
                    )
                    if access.status == .granted {
                        Text("Sweep has access now. Scan again to include this.")
                    }
                }
                if preview.unmeasuredPlaces > 0 {
                    Text(
                        "\(counted(Int(preview.unmeasuredPlaces), .place)) could not be read completely."
                    )
                }
                Text("This is missing from the sizes above, and Sweep never cleans it.")
                    .foregroundStyle(.secondary)
            }
            .fixedSize(horizontal: false, vertical: true)
        }
    }
}

private struct SelectionBar: View {
    @Environment(ScanModel.self) private var scan

    var body: some View {
        let count = scan.selection.count
        HStack(spacing: 14) {
            VStack(alignment: .leading, spacing: 2) {
                Text(
                    count == 0
                        ? "Nothing selected"
                        : "\(counted(count, .item)) selected, \(fileSize(scan.selectedBytes))"
                )
                .font(.headline)
                .monospacedDigit()
                Text(
                    count == 0
                        ? "Select what you want to clean. You can look at every item first."
                        : "They go to the Trash. \(CleanupOutcome.spaceNote)"
                )
                .font(.subheadline)
                .foregroundStyle(.secondary)
            }
            Spacer()
            Button("Clean…") { Task { await scan.askToClean() } }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .keyboardShortcut(.defaultAction)
                .disabled(count == 0 || scan.isBusy)
        }
        .padding(14)
        .glassCard()
        .padding(12)
    }
}

// MARK: Confirming

struct CleanSheet: View {
    let request: CleanupRequest
    let clean: () async -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Move \(counted(request.items.count, .item)) to the Trash?")
                .font(.title3.bold())
            Text(
                "They use \(fileSize(request.bytes)). \(CleanupOutcome.spaceNote) Until then you can put everything back in History & Undo."
            )
            .fixedSize(horizontal: false, vertical: true)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 8) {
                    ForEach(request.items, id: \.path) { item in
                        HStack {
                            PathLabel(path: item.path)
                            Spacer()
                            Text(fileSize(item.reclaimableBytes))
                                .monospacedDigit()
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                .padding(10)
            }
            .frame(minHeight: 60, maxHeight: 260)
            .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 10))
            Text("Sweep checks each item again. What changed or is in use stays where it is.")
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Move to Trash") { Task { await clean() } }
                    .buttonStyle(.borderedProminent)
            }
        }
        .padding(20)
        .frame(width: 500)
    }
}

/// For owner commands, which delete right away.
struct CommandSheet: View {
    let command: OwnerCommand
    /// Takes whether the user agreed.
    let run: (Bool) async -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var userAgreed = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Let \(command.app) delete this for good?").font(.title3.bold()).accessibilityAddTraits(.isHeader)
            Label(
                "This does not go to the Trash. It is deleted right away, and nothing can undo it.",
                systemImage: "exclamationmark.triangle"
            )
            .foregroundStyle(.orange)
            .fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: 6) {
                Text(command.command).font(.callout.monospaced()).textSelection(.enabled)
                Text([sizeText, command.toolVersion.map { localized("version \($0)") }]
                    .compactMap { $0 }.joined(separator: ", ").revealingHiddenCharacters)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                Text("Afterwards: \(command.rebuildNotes)")
                if let warning = command.warning { Text(warning) }
            }
            .fixedSize(horizontal: false, vertical: true)
            if let dryRun = command.dryRun {
                Text("What the tool says it would do:").font(.subheadline)
                DryRunView(dryRun: dryRun)
            } else {
                Text("This tool cannot say in advance what exactly it will delete.")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
            Toggle("I understand that this cannot be undone", isOn: $userAgreed)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Delete for Good", role: .destructive) {
                    Task { await run(userAgreed) }
                }
                .disabled(!userAgreed)
            }
        }
        .padding(20)
        .frame(width: 500)
    }

    private var sizeText: String {
        guard let bytes = command.reclaimableBytes else { return localized("Size unknown") }
        return command.upperBound ? localized("Up to \(fileSize(bytes))") : fileSize(bytes)
    }
}

struct DryRunView: View {
    let dryRun: DryRunOutput

    var body: some View {
        ScrollView {
            Text(text)
                .font(.caption.monospaced())
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(10)
        }
        .frame(minHeight: 40, maxHeight: 180)
        .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 10))
    }

    private var text: String {
        var lines = dryRun.lines.map(\.revealingHiddenCharacters)
        if lines.isEmpty { lines = ["(nothing)"] }
        if dryRun.moreLines > 0 { lines.append(localized("… and \(dryRun.moreLines) more lines")) }
        return lines.joined(separator: "\n")
    }
}

// MARK: Result

private struct OutcomeView: View {
    let outcome: CleanupOutcome
    @Binding var screen: Screen?
    @Environment(ScanModel.self) private var scan

    var body: some View {
        ScrollView {
            VStack(spacing: 18) {
                Image(systemName: outcome.isComplete ? "checkmark.circle" : "exclamationmark.circle")
                    .font(.system(size: 56, weight: .light))
                    .foregroundStyle(outcome.isComplete ? .green : .orange)
                    .accessibilityHidden(true)
                VStack(spacing: 6) {
                    Text(outcome.title).font(.largeTitle.bold())
                    Text(outcome.detail).foregroundStyle(.secondary)
                }
                if outcome.movedAnything {
                    Label(CleanupOutcome.spaceNote, systemImage: "info.circle")
                        .font(.headline)
                        .padding(14)
                        .glassCard()
                    Text("Until then you can put everything back in History & Undo.")
                        .foregroundStyle(.secondary)
                }
                HStack {
                    if outcome.movedAnything {
                        Button("Open Trash", systemImage: "trash") { openTrash() }
                        Button("History & Undo", systemImage: Screen.history.symbol) {
                            screen = .history
                        }
                    }
                    Button("Done") { scan.finish() }
                        .buttonStyle(.borderedProminent)
                        .keyboardShortcut(.defaultAction)
                }
                .controlSize(.large)
                if let stopped = outcome.result.stopped {
                    Card {
                        Label(
                            "Stopped early: \(stopped.revealingHiddenCharacters).",
                            systemImage: "stop.circle")
                    }
                }
                if !outcome.result.stayed.isEmpty {
                    Card {
                        Text("Stayed in place").font(.headline).accessibilityAddTraits(.isHeader)
                        ForEach(outcome.result.stayed, id: \.path) { item in
                            PathLabel(path: item.path, detail: item.reason)
                        }
                    }
                }
            }
            .multilineTextAlignment(.center)
            .padding(24)
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
            .announced("\(outcome.title). \(outcome.detail)")
        }
    }

    /// In Finder, which may look into it without Full Disk Access.
    private func openTrash() {
        let home = FileManager.default.homeDirectoryForCurrentUser
        NSWorkspace.shared.open(home.appending(path: ".Trash", directoryHint: .isDirectory))
    }
}

extension SafetyTier {
    var color: Color {
        switch self {
        case .safest: .green
        case .checkFirst: .yellow
        case .personal: .blue
        case .keep: .gray
        }
    }
}
