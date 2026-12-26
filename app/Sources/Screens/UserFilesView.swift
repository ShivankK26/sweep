import AppKit
import SweepEngine
import SwiftUI

/// Duplicates and large files of the user. Moves only what they picked and confirmed.
struct UserFilesView: View {
    @Environment(UserFilesModel.self) private var model

    var body: some View {
        @Bindable var model = model
        VStack(spacing: 0) {
            SearchBar()
            Group {
                switch model.kind {
                case .duplicates:
                    StateView(state: model.duplicates) { DuplicatesList(result: $0) }
                case .large:
                    StateView(state: model.large) { LargeList(result: $0) }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(Color.purple.opacity(0.06).gradient)
        .sheet(item: $model.request) { request in
            MoveSheet(request: request)
        }
    }
}

/// Asks for folders. macOS then lets Sweep look into them, also without Full Disk Access.
@MainActor
private func askForFolders(message: String, several: Bool = false) -> [URL] {
    let panel = NSOpenPanel()
    panel.canChooseFiles = false
    panel.canChooseDirectories = true
    panel.allowsMultipleSelection = several
    panel.message = message
    panel.prompt = localized("Choose")
    return panel.runModal() == .OK ? panel.urls : []
}

/// What to look for, and where.
private struct SearchBar: View {
    @Environment(UserFilesModel.self) private var model

    var body: some View {
        @Bindable var model = model
        VStack(spacing: 10) {
            Picker("Show", selection: $model.kind) {
                ForEach(UserFilesModel.Kind.allCases) { Text($0.title).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            HStack(spacing: 10) {
                Button("Choose Folders…", systemImage: "folder.badge.plus") { choose() }
                Text(places.revealingHiddenCharacters)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(model.folders.map(\.path).joined(separator: "\n"))
                Spacer()
                filters
                Button("Search") { model.start() }
                    .buttonStyle(.borderedProminent)
                    .disabled(model.folders.isEmpty)
            }
            .disabled(model.isSearching || model.isWorking)
        }
        .padding(12)
    }

    private var places: String {
        model.folders.isEmpty
            ? localized("No folder chosen") : model.folders.map(\.lastPathComponent).formatted()
    }

    @ViewBuilder
    private var filters: some View {
        @Bindable var model = model
        switch model.kind {
        case .duplicates:
            sizes($model.duplicateMinBytes, UserFilesModel.duplicateSizes)
        case .large:
            sizes($model.largeMinBytes, UserFilesModel.largeSizes)
            Picker("Last use", selection: $model.unusedDays) {
                ForEach(UserFilesModel.ages, id: \.self) { Text(ageTitle($0)).tag($0) }
            }
            .labelsHidden()
            .fixedSize()
        }
    }

    private func sizes(
        _ value: Binding<UInt64>, _ choices: [UInt64]
    ) -> some View {
        Picker("Size", selection: value) {
            ForEach(choices, id: \.self) { Text("At least \(fileSize($0))").tag($0) }
        }
        .labelsHidden()
        .fixedSize()
    }

    private func choose() {
        model.choose(askForFolders(message: localized("Where should Sweep look?"), several: true))
    }
}

private struct StateView<Value, Content: View>: View {
    let state: UserFilesModel.State<Value>
    @ViewBuilder let content: (Value) -> Content
    @Environment(UserFilesModel.self) private var model

    var body: some View {
        switch state {
        case .idle:
            ContentUnavailableView {
                Label(model.kind.title, systemImage: model.kind.symbol)
            } description: {
                Text(model.kind.explanation)
                Text("Looking changes nothing. Sweep asks before it moves anything.")
            } actions: {
                if model.folders.isEmpty {
                    Button("Look in Your Home Folder") {
                        model.choose([model.home])
                        model.start()
                    }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                } else {
                    Button("Search") { model.start() }
                        .keyboardShortcut(.defaultAction)
                }
            }
        case .searching(let progress):
            VStack(spacing: 14) {
                if progress.totalBytes > 0 {
                    ProgressView(value: progress.share).frame(width: 260)
                    Text(
                        "Comparing files: \(fileSize(progress.comparedBytes)) of \(fileSize(progress.totalBytes))"
                    )
                    .monospacedDigit()
                } else {
                    ProgressView()
                    Text("\(progress.items.formatted()) files and folders so far").monospacedDigit()
                }
                Button("Cancel") { model.cancel() }
                    .keyboardShortcut(.cancelAction)
            }
            .foregroundStyle(.secondary)
        case .failed(let message):
            ContentUnavailableView {
                Label("Sweep could not look there", systemImage: "exclamationmark.circle")
            } description: {
                Text(message.revealingHiddenCharacters)
            } actions: {
                Button("Try Again") { model.start() }
            }
        case .ready(let value):
            VStack(spacing: 0) {
                content(value)
                SelectionBar()
            }
        }
    }
}

/// A list, with how the last move went on top of it.
private struct ResultList<Content: View>: View {
    @ViewBuilder let content: Content
    @Environment(UserFilesModel.self) private var model

    private static var top: String { "top" }

    var body: some View {
        ScrollViewReader { reader in
            ScrollView {
                // In here, because the card can be higher than the window.
                VStack(alignment: .leading, spacing: 14) {
                    if let outcome = model.outcome {
                        ActionOutcomeCard(
                            outcome: outcome, isBusy: model.isWorking,
                            undo: { await model.undo() }, dismiss: model.dismissOutcome)
                    }
                    LazyVStack(alignment: .leading, spacing: 14) { content }
                }
                .padding(.horizontal, 16)
                .padding(.bottom, 16)
                .id(Self.top)
            }
            .onChange(of: model.outcome?.message) { _, message in
                if message != nil { reader.scrollTo(Self.top, anchor: .top) }
            }
        }
    }
}

private struct DuplicatesList: View {
    let result: DuplicateResult
    @Environment(UserFilesModel.self) private var model

    var body: some View {
        let sets = model.shownSets
        ResultList {
            Card {
                HStack {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(sets.isEmpty ? localized("No duplicates") : counted(sets.count, .setOfEqualFiles))
                            .font(.headline)
                        Text(summary(sets))
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer()
                    if !sets.isEmpty { SelectMenu() }
                }
            }
            ForEach(sets, id: \.hash) { SetCard(group: $0) }
            NotesCard(notes: result.notes)
        }
    }

    private func summary(_ sets: [DuplicateSet]) -> String {
        var parts: [String] = []
        if !sets.isEmpty {
            let bytes = sets.reduce(0) { $0 + $1.reclaimableBytes }
            parts.append(localized("At least \(fileSize(bytes)) to gain if one copy of each stays."))
        }
        if result.sharingAlready > 0 {
            parts.append(
                localized("\(counted(Int(result.sharingAlready), .moreSet)) with shared storage, where there is nothing to gain.")
            )
        }
        return parts.isEmpty ? localized("Every file here is different.") : parts.joined(separator: " ")
    }
}

private struct SelectMenu: View {
    @Environment(UserFilesModel.self) private var model

    var body: some View {
        Menu("Select Copies") {
            Button("Keep the Newest") { model.selectCopies(keeping: .newest) }
            Button("Keep the Oldest") { model.selectCopies(keeping: .oldest) }
            Button("Keep Those in a Folder…") {
                let folders = askForFolders(message: localized("Copies in this folder stay."))
                if let folder = folders.first {
                    model.selectCopies(keeping: .inFolder(path: folder.path(percentEncoded: false)))
                }
            }
            Divider()
            Button("Select Nothing") { model.selectNothing() }
        }
        .fixedSize()
        .disabled(model.isWorking)
    }
}

private struct SetCard: View {
    let group: DuplicateSet

    var body: some View {
        Card {
            HStack {
                Text(group.name.revealingHiddenCharacters)
                    .font(.headline)
                    .accessibilityAddTraits(.isHeader)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer()
                Text("\(group.files.count) × \(fileSize(group.logicalBytes))")
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                Badge(localized("\(fileSize(group.reclaimableBytes)) to gain"), color: .green)
            }
            ForEach(group.files, id: \.file.path) { duplicate in
                Divider()
                FileRow(
                    file: duplicate.file, group: group,
                    detail: duplicate.file.modifiedUnixMs.map { localized("Changed \(timeAgo($0))") }
                        ?? localized("Last change unknown")
                ) {
                    if group.sharesStorage(duplicate) {
                        Badge(localized("Shares storage: copy \(duplicate.copy + 1)"), symbol: "link", color: .gray)
                    }
                }
            }
        }
    }
}

private struct LargeList: View {
    let result: LargeResult
    @Environment(UserFilesModel.self) private var model

    var body: some View {
        let files = model.shownFiles
        ResultList {
            Card {
                Text(result.matchingFiles == 0 ? localized("No such files") : counted(Int(result.matchingFiles), .file))
                    .font(.headline)
                Text(
                    "\(fileSize(result.matchingBytes)) on the disk. macOS does not note every use of a file, and a backup can count as one."
                )
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
                if result.matchingFiles > result.files.count {
                    Text("These are the \(result.files.count) largest.").foregroundStyle(.secondary)
                }
            }
            if !files.isEmpty {
                LazyVStack(alignment: .leading, spacing: 10) {
                    ForEach(files, id: \.file.path) { large in
                        if large.file.path != files.first?.file.path { Divider() }
                        FileRow(file: large.file, group: nil, detail: large.usage) {
                            Text(fileSize(large.file.allocatedBytes)).monospacedDigit()
                        }
                    }
                }
                .padding(14)
                .glassCard()
            }
            NotesCard(notes: result.notes)
        }
    }
}

private struct FileRow<Extra: View>: View {
    let file: UserFile
    let group: DuplicateSet?
    let detail: String
    @ViewBuilder let extra: Extra
    @Environment(UserFilesModel.self) private var model

    var body: some View {
        HStack(spacing: 10) {
            Toggle(
                "Select",
                isOn: Binding {
                    model.isSelected(file)
                } set: { isSelected in
                    model.select(file, isSelected, in: group)
                }
            )
            .labelsHidden()
            .toggleStyle(.checkbox)
            .disabled(!model.canSelect(file, in: group) || model.isWorking)
            .help(help)
            .accessibilityLabel("Select \(file.path)")
            VStack(alignment: .leading, spacing: 2) {
                PathLabel(path: file.path, detail: file.keptBecause.map { localized("Stays: \($0)") })
                Text(detail).font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            extra
            Button("Reveal in Finder", systemImage: "folder") {
                NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: file.path)])
            }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .help("Reveal in Finder")
            .accessibilityLabel("Reveal \(file.path.fileName) in Finder")
        }
    }

    private var help: String {
        if let why = file.keptBecause { return why.revealingHiddenCharacters }
        return model.canSelect(file, in: group) ? "" : localized("One copy has to stay")
    }
}

/// What the list does not include. Shows nothing if that is nothing.
private struct NotesCard: View {
    let notes: SearchNotes

    var body: some View {
        if !notes.leftOut.isEmpty || !notes.unreadable.isEmpty || notes.cloudOnly > 0 {
            Card {
                Text("Not looked at").font(.headline).accessibilityAddTraits(.isHeader)
                if notes.cloudOnly > 0 {
                    Text(
                        "\(counted(Int(notes.cloudOnly), .file)) only in the cloud. Reading them would download them."
                    )
                    .foregroundStyle(.secondary)
                }
                if !notes.leftOut.isEmpty {
                    DisclosureGroup(
                        "\(counted(notes.leftOut.count, .folder)) that programs or apps manage"
                    ) {
                        ForEach(notes.leftOut.prefix(100), id: \.self) { PathLabel(path: $0) }
                    }
                }
                ForEach(notes.unreadable.prefix(20), id: \.path) { place in
                    PathLabel(path: place.path, detail: place.reason)
                }
            }
        }
    }
}

private struct SelectionBar: View {
    @Environment(UserFilesModel.self) private var model

    var body: some View {
        let selected = model.selectedFiles
        HStack(spacing: 14) {
            VStack(alignment: .leading, spacing: 2) {
                Text(
                    selected.isEmpty
                        ? "Nothing selected" : "\(counted(selected.count, .file)) selected"
                )
                .font(.headline)
                Text(
                    selected.isEmpty
                        ? "These are your own files, so you decide."
                        : "At least \(fileSize(selected.reduce(0) { $0 + $1.reclaimableBytes }))"
                )
                .font(.subheadline)
                .foregroundStyle(.secondary)
            }
            Spacer()
            if model.isWorking { ProgressView().controlSize(.small).accessibilityLabel("Working") }
            Button("Move to Trash…") { Task { await model.askToMove() } }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                // Only asks. The question itself is not answered by Return.
                .keyboardShortcut(.defaultAction)
                .disabled(selected.isEmpty || model.isWorking)
        }
        .padding(14)
        .glassCard()
        .padding(12)
    }
}

private struct MoveSheet: View {
    let request: UserFilesRequest
    @Environment(UserFilesModel.self) private var model
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(request.title).font(.title3.bold()).accessibilityAddTraits(.isHeader)
            Text(
                "\(fileSize(request.reclaimableBytes)) come back. \(CleanupOutcome.spaceNote) Until then you can put everything back in History & Undo."
            )
            .fixedSize(horizontal: false, vertical: true)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 8) {
                    ForEach(request.files, id: \.path) { file in
                        HStack(alignment: .top) {
                            VStack(alignment: .leading, spacing: 2) {
                                PathLabel(path: file.path)
                                if let copy = file.stayingCopy {
                                    Text(
                                        "A copy stays: \((copy as NSString).abbreviatingWithTildeInPath.revealingHiddenCharacters)"
                                    )
                                    .font(.caption)
                                    .foregroundStyle(.green)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                                }
                            }
                            Spacer()
                            Text(fileSize(file.allocatedBytes))
                                .monospacedDigit()
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                .padding(10)
            }
            .frame(height: 220)
            .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 10))
            if request.files.contains(where: { $0.stayingCopy != nil }) {
                Text("A program or project may need its copy exactly where it is.")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
            if !request.synced.isEmpty {
                let names = request.synced.map { ($0 as NSString).lastPathComponent }
                Label(
                    "iCloud Drive seems to sync your \(names.formatted()) folder. These files will also disappear from your other devices.",
                    systemImage: "icloud"
                )
                .foregroundStyle(.orange)
                .fixedSize(horizontal: false, vertical: true)
            }
            if !request.staying.isEmpty {
                Text("Not now:").font(.subheadline)
                ScrollView {
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(request.staying, id: \.path) { item in
                            PathLabel(path: item.path, detail: item.reason)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 90)
            }
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                // Return does not confirm: these are the user's own files.
                Button("Move to Trash") { Task { await model.move(request) } }
                    .buttonStyle(.borderedProminent)
            }
        }
        .padding(20)
        .frame(width: 520)
    }
}

extension UserFilesModel.Kind {
    fileprivate var explanation: String {
        switch self {
        case .duplicates: localized("Find files with exactly the same content in folders you choose.")
        case .large: localized("Find large files, and files you have not used for a long time.")
        }
    }
}
