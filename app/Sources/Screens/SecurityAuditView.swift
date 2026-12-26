import AppKit
import SweepEngine
import SwiftUI

/// What starts by itself, and the malware scan.
struct SecurityAuditView: View {
    private enum Part: Hashable {
        case startup, malware
    }

    @State private var part = Part.startup

    var body: some View {
        VStack(spacing: 0) {
            Picker("Show", selection: $part) {
                Text("Startup Items").tag(Part.startup)
                Text("Malware Scan").tag(Part.malware)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(12)
            switch part {
            case .startup: StartupAuditView().frame(maxWidth: .infinity, maxHeight: .infinity)
            case .malware: MalwareView()
            }
        }
    }
}

private struct StartupAuditView: View {
    @Environment(AuditModel.self) private var audit

    var body: some View {
        switch audit.state {
        case .idle:
            ContentUnavailableView {
                Label("Security Audit", systemImage: Screen.securityAudit.symbol)
            } description: {
                Text(Screen.securityAudit.plan)
                Text("Sweep only looks. It does not judge what the programs do.")
            } actions: {
                Button("Start Audit") { audit.start() }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
            }
        case .running:
            ProgressView("Checking what starts by itself…")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .finished(let summary):
            AuditResultsView(summary: summary)
                .toolbar {
                    Button("Audit Again", systemImage: "arrow.clockwise") { audit.start() }
                }
        case .failed(let message):
            ContentUnavailableView {
                Label("The audit did not finish", systemImage: "exclamationmark.circle")
            } description: {
                Text(message)
            } actions: {
                Button("Try Again") { audit.start() }
            }
        }
    }
}

private struct AuditResultsView: View {
    let summary: AuditSummary

    @State private var severity: AuditSeverity?
    @State private var selection: String?

    private var groups: [AuditGroup] { summary.groups(severity) }

    /// Only what the filter shows, so that the two sides always fit together.
    private var selected: AuditItem? {
        groups.lazy.flatMap(\.items).first { $0.id == selection }
    }

    var body: some View {
        VStack(spacing: 0) {
            Picker("Show", selection: $severity) {
                Text("All (\(summary.items.count))").tag(AuditSeverity?.none)
                ForEach(AuditSeverity.inOrder, id: \.self) { severity in
                    Text("\(severity.title) (\(summary.count(severity)))")
                        .tag(AuditSeverity?.some(severity))
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(.horizontal, 12)
            .padding(.bottom, 12)

            HStack(spacing: 0) {
                list.frame(minWidth: 260, maxWidth: .infinity)
                Divider()
                detail.frame(minWidth: 280, maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }

    private var list: some View {
        List(selection: $selection) {
            ForEach(groups, id: \.kind) { group in
                Section {
                    ForEach(group.items, id: \.id, content: AuditRow.init)
                } header: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(group.kind.title)
                        Text(group.kind.detail).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            if groups.isEmpty {
                Text("Nothing here").foregroundStyle(.secondary)
            }
            if !summary.gaps.isEmpty {
                Section("Not checked completely") {
                    ForEach(summary.gaps, id: \.what) { gap in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(gap.what)
                            Text(gap.problem.revealingHiddenCharacters)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
        .scrollContentBackground(.hidden)
        // The most serious one, because the engine sorts them that way.
        .onAppear { selection = selection ?? summary.items.first?.id }
    }

    @ViewBuilder
    private var detail: some View {
        if let selected {
            AuditDetailView(item: selected).id(selected.id)
        } else {
            ContentUnavailableView(
                "Select an item", systemImage: Screen.securityAudit.symbol,
                description: Text("See who signed it and why it is listed."))
        }
    }
}

private struct AuditRow: View {
    let item: AuditItem

    var body: some View {
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text(item.name.revealingHiddenCharacters).lineLimit(1).truncationMode(.middle)
                Text(item.signature?.trust ?? item.reasons.first?.text ?? "")
                    .lineLimit(1)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        } icon: {
            Image(systemName: item.severity.symbol)
                .foregroundStyle(item.severity.color)
                .accessibilityLabel(item.severity.title)
        }
        .opacity(item.enabled == false ? Faded.opacity : 1)
    }
}

private struct AuditDetailView: View {
    let item: AuditItem

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                card {
                    Label {
                        Text(item.severity.title)
                    } icon: {
                        Image(systemName: item.severity.symbol).foregroundStyle(item.severity.color)
                    }
                    .font(.headline)
                    Text(item.name.revealingHiddenCharacters)
                        .font(.title3.bold())
                        .textSelection(.enabled)
                    ForEach(Array(item.reasons.enumerated()), id: \.offset) { _, reason in
                        Text(reason.text.revealingHiddenCharacters)
                    }
                    Text(item.recommendation).foregroundStyle(.secondary)
                    HStack {
                        if let path = item.reveal {
                            Button("Reveal in Finder", systemImage: "folder") { reveal(path) }
                        }
                        if let program = item.program, item.programExists == true,
                            program != item.reveal
                        {
                            Button("Reveal Program") { reveal(program) }
                        }
                    }
                }
                if item.kind != .browserExtension {
                    card {
                        Text("Signature").font(.headline).accessibilityAddTraits(.isHeader)
                        if let signature = item.signature {
                            row(localized("Signed by"), signature.trust)
                            row(localized("Certificate"), signature.signer)
                            row(localized("Team ID"), signature.teamId)
                            row(localized("Identifier"), signature.identifier)
                            if signature.identified, signature.trust != "Apple" {  // not localized: from the engine
                                row(
                                    localized("Notarized"),
                                    signature.notarized == true ? localized("Yes") : localized("No proof on this Mac"))
                            }
                            row(localized("Problem"), signature.error)
                        } else {
                            Text("There is no program whose signature could be checked.")
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                card {
                    Text("Details").font(.headline).accessibilityAddTraits(.isHeader)
                    row(localized("Applies to"), item.allUsers ? localized("Everyone on this Mac") : localized("Only you"))
                    row(localized("State"), item.enabled.map { $0 ? localized("On") : localized("Off") } ?? localized("Unknown"))
                    row(localized("Downloaded"), item.quarantined.map { $0 ? localized("Yes") : localized("Not marked") })
                    row(localized("Program"), item.program)
                    row(localized("Script"), item.script)
                    if !item.arguments.isEmpty {
                        row(localized("Arguments"), item.arguments.joined(separator: " "))
                    }
                    row(localized("Settings file"), item.config)
                }
            }
            .padding(16)
        }
        .background(item.severity.color.opacity(0.06).gradient)
    }

    private func card(@ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 8, content: content)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
            .glassCard()
    }

    @ViewBuilder
    private func row(_ title: String, _ value: String?) -> some View {
        if let value {
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.caption).foregroundStyle(.secondary)
                Text(value.revealingHiddenCharacters).textSelection(.enabled)
            }
        }
    }

    /// Selects the file in Finder. Never opens it.
    private func reveal(_ path: String) {
        NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: path)])
    }
}

extension AuditSeverity {
    fileprivate var color: Color {
        switch self {
        case .warning: .orange
        case .review: .yellow
        case .info: .green
        }
    }
}
