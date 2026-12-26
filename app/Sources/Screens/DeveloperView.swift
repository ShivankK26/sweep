import AppKit
import SweepEngine
import SwiftUI

/// Tools that clean up by themselves, and caches by app. Changes something only after a
/// confirmation.
struct DeveloperView: View {
    @Environment(DeveloperModel.self) private var developer

    var body: some View {
        @Bindable var developer = developer
        Group {
            switch developer.state {
            case .idle:
                ContentUnavailableView {
                    Label("Developer", systemImage: Screen.developer.symbol)
                } description: {
                    Text(Screen.developer.plan)
                    Text("Sweep only looks, and asks installed tools what they would clean.")
                } actions: {
                    Button("Look for Developer Files") { developer.start() }
                        .buttonStyle(.borderedProminent)
                        .keyboardShortcut(.defaultAction)
                }
            case .scanning:
                ScanningView()
            case .ready(let overview):
                OverviewView(overview: overview)
            case .failed(let message):
                ContentUnavailableView {
                    Label("The scan did not finish", systemImage: "exclamationmark.circle")
                } description: {
                    Text(message.revealingHiddenCharacters)
                } actions: {
                    Button("Try Again") { developer.start() }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color.orange.opacity(0.05).gradient)
        // The user may have quit an app that was in the way.
        .onReceive(
            NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)
        ) { _ in
            Task { await developer.refresh() }
        }
        .sheet(item: $developer.request) { request in
            CleanSheet(request: request) { await developer.clean(request) }
        }
        .sheet(isPresented: isAskingAboutCommand) {
            if let command = developer.command {
                CommandSheet(command: command) { await developer.run(command, userAgreed: $0) }
            }
        }
    }

    private var isAskingAboutCommand: Binding<Bool> {
        Binding {
            developer.command != nil
        } set: { isShown in
            if !isShown { developer.command = nil }
        }
    }
}

private struct ScanningView: View {
    @Environment(DeveloperModel.self) private var developer

    var body: some View {
        VStack(spacing: 14) {
            ProgressView(value: developer.progress?.fraction ?? 0) {
                Text(developer.progress?.title ?? localized("Starting…"))
            }
            .frame(width: 320)
            Button("Cancel") { developer.cancel() }
                .keyboardShortcut(.cancelAction)
        }
        .padding(24)
    }
}

private struct OverviewView: View {
    let overview: DeveloperOverview
    @Environment(DeveloperModel.self) private var developer

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 14) {
                    if let outcome = developer.outcome {
                        ActionOutcomeCard(
                            outcome: outcome, isBusy: developer.isBusy,
                            undo: { await developer.undo() }, dismiss: developer.dismissOutcome)
                    }
                    ToolsCard(overview: overview)
                    Text("Caches, \(fileSize(overview.reclaimableBytes))")
                        .font(.headline)
                        .padding(.top, 6)
                        .accessibilityAddTraits(.isHeader)
                    if overview.groups.isEmpty {
                        Card {
                            Label("No developer caches", systemImage: "sparkles").font(.headline).accessibilityAddTraits(.isHeader)
                            Text("Sweep knows caches of Xcode, Gradle, Docker, JetBrains, Cargo and Yarn, and found none.")
                                .foregroundStyle(.secondary)
                        }
                    }
                    ForEach(overview.groups, id: \.app) { CachesCard(group: $0) }
                    GapsCard(overview: overview)
                }
                .padding(16)
            }
            if overview.allItems.contains(where: \.selectable) { SelectionBar() }
        }
        .toolbar {
            Button("Scan Again", systemImage: "arrow.clockwise") { developer.start() }
                .disabled(developer.isBusy)
        }
    }
}

// MARK: Owner commands

private struct ToolsCard: View {
    let overview: DeveloperOverview

    var body: some View {
        Card {
            HStack(spacing: 12) {
                Image(systemName: "terminal")
                    .font(.title2)
                    .foregroundStyle(.orange)
                    .frame(width: 28)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Tools that clean up by themselves").font(.title3.bold()).accessibilityAddTraits(.isHeader)
                    Text("They delete right away, not to the Trash. Nothing can undo that.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Badge(localized("Not undoable"), color: .orange)
            }
            if overview.installedTools.isEmpty {
                Text("None of the tools that Sweep knows is installed.")
                    .foregroundStyle(.secondary)
            }
            ForEach(overview.installedTools, id: \.entry.ruleId) { tool in
                Divider()
                ToolRow(tool: tool)
            }
            if !overview.missingTools.isEmpty {
                Divider()
                Text("Not installed: \(overview.missingTools.formatted())")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
        }
    }
}

private struct ToolRow: View {
    let tool: DeveloperCommand
    @Environment(DeveloperModel.self) private var developer
    @State private var isOpen = false

    private var check: DeveloperModel.Check? { developer.checks[tool.entry.ruleId] }

    private var plan: OwnerCommand? {
        if case .ready(let command) = check { command } else { nil }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                Button {
                    isOpen.toggle()
                } label: {
                    HStack(spacing: 10) {
                        Chevron(isOpen: isOpen)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(tool.entry.app)
                            Text(tool.entry.command ?? "").font(.caption.monospaced())
                                .foregroundStyle(.secondary)
                            status
                        }
                        Spacer()
                        Text(sizeText).monospacedDigit()
                    }
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityDisclosure(isOpen, hides: "Hides the details", shows: "Shows the details")
                button
            }
            if isOpen { details.padding(.leading, 22) }
        }
    }

    private var sizeText: String {
        if case .nothingToClean = check { return "" }
        guard let plan else { return tool.worthAsking ? tool.entry.sizeText : "" }
        guard let bytes = plan.reclaimableBytes else { return localized("Size unknown") }
        return plan.upperBound ? localized("up to \(fileSize(bytes))") : fileSize(bytes)
    }

    @ViewBuilder
    private var status: some View {
        switch check {
        case nil:
            if !tool.worthAsking { note(localized("There is nothing to clean.")) }
        case .nothingToClean: note(localized("There is nothing to clean."))
        case .asking: note(localized("Asking what it would clean…"))
        case .ready(let command):
            note(command.toolVersion.map { localized("Version \($0), ready") } ?? localized("Ready"))
        case .running: note(localized("Cleaning…"))
        case .done(let text): note(text, symbol: "checkmark.circle", color: .green)
        case .blocked(let why): note(localized("Cannot run now: \(why)"), symbol: "lock", color: .orange)
        case .failed(let why): note(why, symbol: "exclamationmark.circle", color: .orange)
        }
    }

    @ViewBuilder
    private func note(_ text: String, symbol: String? = nil, color: Color = .secondary) -> some View {
        HStack(spacing: 4) {
            if let symbol { Image(systemName: symbol).accessibilityHidden(true) }
            Text(text.revealingHiddenCharacters)
        }
        .font(.caption)
        .foregroundStyle(color)
    }

    @ViewBuilder
    private var button: some View {
        switch check {
        case .asking, .running:
            ProgressView().controlSize(.small).accessibilityLabel("Working")
        case .ready:
            Button("Run…") { developer.askToRun(tool) }
                .disabled(developer.isBusy)
                .accessibilityLabel("Run the cleanup of \(tool.entry.app)")
        case .blocked, .failed:
            Button("Check Again") { Task { await developer.askAgain(tool) } }
                .disabled(developer.isBusy)
        case .done, .nothingToClean, nil:
            EmptyView()
        }
    }

    @ViewBuilder
    private var details: some View {
        Text(tool.entry.explanation)
            .font(.subheadline)
            .fixedSize(horizontal: false, vertical: true)
        if let warning = tool.entry.warning {
            Label(warning, systemImage: "exclamationmark.triangle")
                .font(.subheadline)
                .fixedSize(horizontal: false, vertical: true)
        }
        if let plan {
            if let dryRun = plan.dryRun {
                Text("What the tool says it would do:").font(.subheadline)
                DryRunView(dryRun: dryRun)
            } else {
                Text("This tool cannot say in advance what exactly it will delete.")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
        }
    }
}

// MARK: Caches

private struct CachesCard: View {
    let group: DeveloperCaches

    var body: some View {
        Card {
            HStack(spacing: 12) {
                if group.allItems.contains(where: \.selectable) {
                    CachesToggle(name: localized("all of \(group.app)"), items: group.allItems)
                }
                Image(systemName: group.symbol)
                    .font(.title2)
                    .foregroundStyle(.orange)
                    .frame(width: 28)
                    .accessibilityHidden(true)
                Text(group.app).font(.title3.bold()).accessibilityAddTraits(.isHeader)
                Spacer()
                VStack(alignment: .trailing, spacing: 1) {
                    Text(fileSize(group.reclaimableBytes)).font(.headline).monospacedDigit()
                    Text(counted(Int(group.items), .item))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            ForEach(group.entries, id: \.entry.ruleId) { cache in
                Divider()
                CacheRow(cache: cache)
            }
        }
    }
}

/// Selects some items at once. Shows a dash if only a part is selected.
private struct CachesToggle: View {
    let name: String
    let items: [CleanupItem]
    @Environment(DeveloperModel.self) private var developer

    var body: some View {
        let amount = developer.amountSelected(of: items)
        // Two sources that disagree are what makes a checkbox show a dash.
        let sources = [amount != .none, amount == .all].map { isOn in
            Binding {
                isOn
            } set: { isOn in
                developer.select(items, isOn)
            }
        }
        Toggle("Select \(name)", sources: sources, isOn: \.self)
            .labelsHidden()
            .toggleStyle(.checkbox)
            .disabled(!items.contains(where: \.selectable) || developer.isBusy)
            .accessibilityLabel("Select \(name)")
    }
}

/// What one rule found, with its items when opened.
private struct CacheRow: View {
    /// Of a long list, until the user asks for the rest.
    private static let firstItems = 25

    let cache: DeveloperCache
    @State private var isOpen = false
    @State private var showsAll = false

    private var entry: CleanupEntry { cache.entry }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                if cache.actionable { CachesToggle(name: entry.explanation, items: entry.items) }
                Button {
                    isOpen.toggle()
                } label: {
                    header.contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityDisclosure(isOpen, hides: "Hides the items", shows: "Shows the items")
            }
            if isOpen { details.padding(.leading, 24) }
        }
    }

    private var header: some View {
        HStack(spacing: 10) {
            Chevron(isOpen: isOpen)
            VStack(alignment: .leading, spacing: 2) {
                Text(entry.explanation).fixedSize(horizontal: false, vertical: true)
                if cache.actionable, let blocked = entry.blockedBecause {
                    Label("Stays: \(blocked.revealingHiddenCharacters)", systemImage: "lock")
                        .font(.caption)
                        .foregroundStyle(.orange)
                }
            }
            Spacer()
            Badge(cache.tier.title, symbol: cache.tier.symbol, color: cache.tier.color)
            Text(entry.sizeText).monospacedDigit()
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private var details: some View {
        if let warning = entry.warning {
            Label(warning, systemImage: "exclamationmark.triangle")
                .font(.subheadline)
                .fixedSize(horizontal: false, vertical: true)
        }
        if cache.actionable, !entry.rebuildNotes.isEmpty {
            Label("Afterwards: \(entry.rebuildNotes)", systemImage: "arrow.clockwise")
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        ForEach(showsAll ? entry.items : Array(entry.items.prefix(Self.firstItems)), id: \.path) {
            item in
            HStack(spacing: 10) {
                if cache.actionable { CachesToggle(name: item.path, items: [item]) }
                PathLabel(path: item.path, detail: item.keptBecause)
                Spacer()
                VStack(alignment: .trailing, spacing: 1) {
                    Text(
                        item.complete
                            ? fileSize(item.reclaimableBytes)
                            : localized("at least \(fileSize(item.reclaimableBytes))")
                    )
                    .monospacedDigit()
                    if let changed = item.changedUnixMs {
                        Text("Changed \(timeAgo(changed))").font(.caption)
                    }
                }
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
        if !showsAll, entry.items.count > Self.firstItems {
            Button("Show All \(entry.items.count) Items") { showsAll = true }
        }
    }
}

/// What the scan could not look at. Always missing from the sizes.
private struct GapsCard: View {
    let overview: DeveloperOverview

    var body: some View {
        if !overview.skippedAreas.isEmpty || overview.unmeasuredPlaces > 0 {
            Card {
                Label("Not looked at", systemImage: "eye.slash").font(.headline).accessibilityAddTraits(.isHeader)
                if !overview.skippedAreas.isEmpty {
                    Text(
                        "Sweep has no Full Disk Access, so it skipped: \(overview.skippedAreas.formatted())."
                    )
                }
                if overview.unmeasuredPlaces > 0 {
                    Text(
                        "\(counted(Int(overview.unmeasuredPlaces), .place)) could not be read completely."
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
    @Environment(DeveloperModel.self) private var developer

    var body: some View {
        let items = developer.selectedItems
        let bytes = items.reduce(UInt64(0)) { $0 + $1.reclaimableBytes }
        HStack(spacing: 14) {
            VStack(alignment: .leading, spacing: 2) {
                Text(
                    items.isEmpty
                        ? "Nothing selected"
                        : "\(counted(items.count, .item)) selected, \(fileSize(bytes))"
                )
                .font(.headline)
                .monospacedDigit()
                Text("Caches go to the Trash. \(CleanupOutcome.spaceNote)")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            if developer.isBusy { ProgressView().controlSize(.small).accessibilityLabel("Working") }
            Button("Move to Trash…") { Task { await developer.askToClean() } }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .keyboardShortcut(.defaultAction)
                .disabled(items.isEmpty || developer.isBusy)
        }
        .padding(14)
        .glassCard()
        .padding(12)
    }
}
