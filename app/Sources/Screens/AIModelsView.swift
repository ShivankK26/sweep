import AppKit
import SweepEngine
import SwiftUI

/// AI models by app. Removes only what the user picked and confirmed.
struct AIModelsView: View {
    @Environment(AIModelsModel.self) private var models

    var body: some View {
        @Bindable var models = models
        Group {
            switch models.state {
            case .loading:
                ProgressView("Looking for AI models…")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .ready(let stores) where !stores.contains(where: \.found):
                ContentUnavailableView {
                    Label("No AI models", systemImage: Screen.aiModels.symbol)
                } description: {
                    Text("Sweep looks for models of \(stores.map(\.app).formatted()).")
                    Text("None of them is on this Mac.")
                } actions: {
                    Button("Look Again") { Task { await models.refresh() } }
                }
            case .ready(let stores):
                VStack(spacing: 0) {
                    StoresView(stores: stores)
                    if stores.contains(where: { !$0.models.isEmpty }) { SelectionBar() }
                }
            case .failed(let message):
                ContentUnavailableView {
                    Label("Sweep could not look for models", systemImage: "exclamationmark.circle")
                } description: {
                    Text(message.revealingHiddenCharacters)
                } actions: {
                    Button("Try Again") { Task { await models.refresh() } }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color.purple.opacity(0.06).gradient)
        .toolbar {
            Button("Look Again", systemImage: "arrow.clockwise") {
                Task { await models.refresh() }
            }
            .disabled(models.isWorking)
        }
        .task { await models.refresh() }
        .sheet(item: $models.request) { request in
            RemoveModelsSheet(request: request)
        }
    }
}

private struct StoresView: View {
    let stores: [AiModelStore]
    @Environment(AIModelsModel.self) private var models

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                if let outcome = models.outcome {
                    ActionOutcomeCard(
                        outcome: outcome, isBusy: models.isWorking,
                        undo: { await models.undo() }, dismiss: models.dismissOutcome)
                }
                ForEach(stores.filter(\.found), id: \.ruleId) { StoreCard(store: $0) }
                let missing = stores.filter { !$0.found }.map(\.app)
                if !missing.isEmpty {
                    Label(
                        "Not found on this Mac: \(missing.formatted())", systemImage: "questionmark.app")
                        .foregroundStyle(.secondary)
                }
                Text(
                    "macOS does not note every time a file is opened, so a model may have been used later than shown here."
                )
                .font(.caption)
                .foregroundStyle(.secondary)
            }
            .padding(16)
        }
    }
}

private struct StoreCard: View {
    let store: AiModelStore

    var body: some View {
        Card {
            HStack(spacing: 12) {
                Image(systemName: "brain")
                    .font(.title2)
                    .foregroundStyle(.purple)
                    .frame(width: 28)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(store.app).font(.title3.bold())
                    Text(
                        store.undoable
                            ? "Models go to the Trash, so you can put them back."
                            : "\(store.app) deletes its models itself, right away and for good."
                    )
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                }
                Spacer()
                if !store.undoable { Badge(localized("Not undoable"), color: .orange) }
                Text(fileSize(store.allocatedBytes)).font(.headline).monospacedDigit()
            }
            if store.models.isEmpty {
                Text("It is here, but has no models.").foregroundStyle(.secondary)
            }
            ForEach(store.models, id: \.id) { model in
                Divider()
                ModelRow(model: model)
            }
            ForEach(store.notLookedAt, id: \.self) { gap in
                Label(gap.revealingHiddenCharacters, systemImage: "eye.slash")
                    .font(.caption)
                    .foregroundStyle(.orange)
            }
        }
    }
}

private struct ModelRow: View {
    let model: AiModel
    @Environment(AIModelsModel.self) private var models

    var body: some View {
        HStack(spacing: 10) {
            Toggle(
                "Select",
                isOn: Binding {
                    models.selection.contains(model.id)
                } set: { isSelected in
                    models.select(model, isSelected)
                }
            )
            .labelsHidden()
            .toggleStyle(.checkbox)
            .disabled(!model.canBeRemoved || models.isWorking)
            .accessibilityLabel("Select \(model.name)")
            VStack(alignment: .leading, spacing: 2) {
                Text(model.name.revealingHiddenCharacters)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text(model.usage).font(.caption).foregroundStyle(.secondary)
                if let why = model.keptBecause {
                    Label("Stays: \(why.revealingHiddenCharacters)", systemImage: "lock")
                        .font(.caption)
                        .foregroundStyle(.orange)
                }
            }
            .help(model.path.revealingHiddenCharacters)
            Spacer()
            if let kind = model.kindTitle { Badge(kind, color: .gray) }
            VStack(alignment: .trailing, spacing: 1) {
                Text(model.sizeText).monospacedDigit()
                if let shared = model.sharedText {
                    Text(shared).font(.caption).foregroundStyle(.secondary)
                }
            }
            Button("Reveal in Finder", systemImage: "folder") {
                NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: model.path)])
            }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .help("Reveal in Finder")
            .accessibilityLabel("Reveal \(model.path.fileName) in Finder")
        }
    }
}

private struct SelectionBar: View {
    @Environment(AIModelsModel.self) private var models

    var body: some View {
        let selected = models.selectedModels
        HStack(spacing: 14) {
            VStack(alignment: .leading, spacing: 2) {
                Text(
                    selected.isEmpty
                        ? "Nothing selected" : "\(counted(selected.count, .model)) selected"
                )
                .font(.headline)
                Text("Sweep never selects a model for you. Some cannot be downloaded again.")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            if models.isWorking { ProgressView().controlSize(.small).accessibilityLabel("Working") }
            Button("Remove…") { Task { await models.askToRemove() } }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .keyboardShortcut(.defaultAction)
                .disabled(selected.isEmpty || models.isWorking)
        }
        .padding(14)
        .glassCard()
        .padding(12)
    }
}

private struct RemoveModelsSheet: View {
    let request: ModelRequest
    @Environment(AIModelsModel.self) private var models
    @Environment(\.dismiss) private var dismiss
    @State private var userAgreed = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(request.title).font(.title3.bold())
            if !request.folders.isEmpty {
                Text(
                    "\(fileSize(request.folderBytes)) go to the Trash. \(CleanupOutcome.spaceNote) Until then you can put everything back in History & Undo."
                )
                list {
                    ForEach(request.folders, id: \.path) { folder in
                        HStack {
                            PathLabel(path: folder.path, detail: folder.model == nil ? localized("Only these models use it") : nil)
                            Spacer()
                            Text(fileSize(folder.reclaimableBytes))
                                .monospacedDigit()
                                .foregroundStyle(.secondary)
                        }
                    }
                }
            }
            if !request.commands.isEmpty {
                Label(
                    "These do not go to the Trash. They are deleted right away, and nothing can undo it.",
                    systemImage: "exclamationmark.triangle"
                )
                .foregroundStyle(.orange)
                list {
                    ForEach(request.commands, id: \.command) { command in
                        HStack {
                            Text(command.command).font(.callout.monospaced()).textSelection(.enabled)
                            Spacer()
                            Text(command.sizeText).monospacedDigit().foregroundStyle(.secondary)
                        }
                    }
                }
                Text("Models that you made yourself cannot be downloaded again.")
                    .font(.subheadline)
                Toggle("I understand that this cannot be undone", isOn: $userAgreed)
            }
            if !request.staying.isEmpty {
                Text("Not now:").font(.subheadline)
                ForEach(request.staying, id: \.path) { item in
                    PathLabel(path: item.path, detail: item.reason)
                }
            }
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button(request.action, role: request.commands.isEmpty ? nil : .destructive) {
                    Task { await models.remove(request, userAgreed: userAgreed) }
                }
                .buttonStyle(.borderedProminent)
                .disabled(!request.commands.isEmpty && !userAgreed)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(20)
        .frame(width: 520)
    }

    private func list(@ViewBuilder content: () -> some View) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) { content() }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(10)
        }
        .frame(height: 120)
        .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 10))
    }
}

extension ModelCommand {
    fileprivate var sizeText: String {
        guard let reclaimableBytes else { return localized("Size unknown") }
        return upperBound ? localized("up to \(fileSize(reclaimableBytes))") : fileSize(reclaimableBytes)
    }
}

/// How a removal went, with a way back if there is one.
struct ActionOutcomeCard: View {
    let outcome: ActionOutcome
    let isBusy: Bool
    let undo: () async -> Void
    let dismiss: () -> Void

    var body: some View {
        Card {
            HStack {
                Label(
                    outcome.message.revealingHiddenCharacters,
                    systemImage: outcome.isGood ? "checkmark.circle.fill" : "exclamationmark.circle"
                )
                .foregroundStyle(outcome.isGood ? .green : .orange)
                .fixedSize(horizontal: false, vertical: true)
                Spacer()
                if outcome.sessionID != nil {
                    Button("Undo", systemImage: "arrow.uturn.backward") { Task { await undo() } }
                        .disabled(isBusy)
                }
                Button("Dismiss", systemImage: "xmark", action: dismiss)
                    .labelStyle(.iconOnly)
                    .buttonStyle(.plain)
                    .help("Dismiss")
            }
            ForEach(outcome.stayed, id: \.path) { item in
                PathLabel(path: item.path, detail: item.reason)
            }
        }
        .announced(outcome.message)
    }
}
