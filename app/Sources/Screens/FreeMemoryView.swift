import SweepEngine
import SwiftUI

/// Free Up Memory in the Memory screen, from the preview to the result.
struct FreeMemoryCard: View {
    @Environment(FreeMemoryModel.self) private var free

    var body: some View {
        switch free.state {
        case .idle:
            EmptyView()
        case .looking:
            Card {
                HStack(spacing: 12) {
                    ProgressView().controlSize(.small).accessibilityLabel("Working")
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Looking for what could go…").font(.headline)
                        Text("macOS may ask whether Sweep may talk to an app. Sweep only asks it whether all its documents are saved.")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                    }
                }
            }
        case .choosing(let plan):
            ChoiceCard(plan: plan)
        case .freeing:
            Card {
                HStack(spacing: 12) {
                    ProgressView().controlSize(.small).accessibilityLabel("Working")
                    Text("Waiting for them to end…").font(.headline)
                }
            }
        case .finished(let outcome):
            OutcomeCard(outcome: outcome)
        case .failed(let message):
            Card {
                HStack {
                    Label(
                        message.revealingHiddenCharacters, systemImage: "exclamationmark.circle")
                        .foregroundStyle(.orange)
                    Spacer()
                    DismissButton()
                }
            }
        }
    }
}

private struct DismissButton: View {
    @Environment(FreeMemoryModel.self) private var free

    var body: some View {
        Button("Dismiss", systemImage: "xmark") { free.dismiss() }
            .labelStyle(.iconOnly)
            .buttonStyle(.plain)
            .help("Dismiss")
    }
}

private struct ChoiceCard: View {
    let plan: FreeUpPlan
    @Environment(FreeMemoryModel.self) private var free
    @State private var showsLeftAlone = false

    var body: some View {
        @Bindable var free = free
        Card {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(plan.candidates.isEmpty ? "Nothing could go right now" : "What could go")
                        .font(.title3.bold())
                    Text("Nothing has ended yet.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                if !plan.candidates.isEmpty { Badge(localized("Not undoable"), color: .orange) }
                DismissButton()
            }
            ForEach(FreeUpKind.all, id: \.self) { kind in
                let candidates = plan.candidates.filter { $0.kind == kind }
                if !candidates.isEmpty {
                    Divider()
                    KindSection(kind: kind, candidates: candidates)
                }
            }
            if !plan.leftAlone.isEmpty {
                Divider()
                leftAlone
            }
            Divider()
            Label(plan.noPurge, systemImage: "lock")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if plan.watchedSeconds < 15 * 60 {
                Text("Sweep has watched for \(plan.watchedSeconds / 60) min. Idle servers show up after 5 and growing apps after 10.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            if free.selected.contains(where: \.needsCommand) {
                Toggle(
                    "Let Xcode's simctl shut down the simulator", isOn: $free.agreesToCommands)
                    .toggleStyle(.checkbox)
            }
            HStack {
                Spacer()
                if !plan.candidates.isEmpty {
                    Button(title) { Task { await free.freeSelected() } }
                        .buttonStyle(.borderedProminent)
                        // Not Return alone: that only looks again.
                        .keyboardShortcut(.return, modifiers: .command)
                        .help("Command-Return")
                        .disabled(!free.canFree)
                }
            }
        }
    }

    private var title: String {
        let selected = free.selected
        guard !selected.isEmpty else { return localized("End Selected") }
        let bytes = memorySize(selected.reduce(0) { $0 + $1.footprintBytes })
        return localized("End \(selected.count) Selected, \(bytes)")
    }

    private var leftAlone: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button {
                showsLeftAlone.toggle()
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: "chevron.right")
                        .rotationEffect(.degrees(showsLeftAlone ? 90 : 0))
                        .foregroundStyle(.secondary)
                        .accessibilityHidden(true)
                    Text("Sweep leaves \(plan.leftAlone.count) alone, and says why")
                    Spacer()
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityDisclosure(showsLeftAlone, hides: "Hides the reasons", shows: "Shows the reasons")
            if showsLeftAlone {
                ForEach(Array(plan.leftAlone.enumerated()), id: \.offset) { _, left in
                    HStack(spacing: 10) {
                        Image(systemName: left.kind.symbol)
                            .frame(width: 24)
                            .accessibilityHidden(true)
                        TitleAndDetail(title: left.name, detail: left.reason)
                        Spacer()
                        Text(memorySize(left.footprintBytes)).monospacedDigit()
                    }
                    .foregroundStyle(.secondary)
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }
}

private struct KindSection: View {
    let kind: FreeUpKind
    let candidates: [FreeUpCandidate]

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: kind.symbol)
                .frame(width: 24)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(kind.title).font(.headline).accessibilityAddTraits(.isHeader)
                Text(kind.effect).font(.subheadline).foregroundStyle(.secondary)
            }
        }
        ForEach(candidates, id: \.id) { CandidateRow(candidate: $0) }
    }
}

private struct CandidateRow: View {
    let candidate: FreeUpCandidate
    @Environment(FreeMemoryModel.self) private var free

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Toggle(
                "Select",
                isOn: Binding {
                    free.selection.contains(candidate.id)
                } set: { isSelected in
                    free.select(candidate, isSelected)
                }
            )
            .labelsHidden()
            .toggleStyle(.checkbox)
            .accessibilityLabel("Select \(candidate.name.revealingHiddenCharacters)")
            VStack(alignment: .leading, spacing: 2) {
                TitleAndDetail(
                    title: candidate.app == candidate.name
                        ? candidate.name : "\(candidate.name) · \(candidate.app)",
                    detail: candidate.reason)
                if let why = candidate.notPreselectedBecause {
                    Text("Not selected for you: \(why.revealingHiddenCharacters)")
                        .font(.caption)
                        .foregroundStyle(.orange)
                }
            }
            Spacer()
            Text(memorySize(candidate.footprintBytes)).monospacedDigit()
        }
        .padding(.leading, 34)
    }
}

private struct OutcomeCard: View {
    let outcome: FreeUpOutcome

    var body: some View {
        Card {
            HStack {
                Label(
                    outcome.title.revealingHiddenCharacters,
                    systemImage: outcome.isGood ? "checkmark.circle.fill" : "exclamationmark.circle"
                )
                .font(.headline)
                .foregroundStyle(outcome.isGood ? .green : .orange)
                .fixedSize(horizontal: false, vertical: true)
                Spacer()
                DismissButton()
            }
            ForEach(outcome.problems, id: \.id) { process in
                TitleAndDetail(title: process.name, detail: process.problem ?? "")
            }
            if outcome.endedAnything, let after = outcome.after {
                Divider()
                HStack(spacing: 32) {
                    change(
                        localized("Memory pressure"), Self.pressure(outcome.before), Self.pressure(after))
                    change(
                        localized("Memory used"), memorySize(outcome.before.usedBytes),
                        memorySize(after.usedBytes))
                    change(
                        localized("Swap used"), outcome.before.swapUsedBytes.map(memorySize) ?? localized("Unknown"),
                        after.swapUsedBytes.map(memorySize) ?? localized("Unknown"))
                }
                Text("Other programs change these numbers too. Swap shrinks only slowly. What ended is listed in History & Undo, but cannot be undone.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .announced(outcome.title)
    }

    private static func pressure(_ totals: MemoryTotals) -> String {
        let title = totals.pressure?.title ?? localized("Unknown")
        return totals.takenPercent.map { "\(title), \(Int($0.rounded()))%" } ?? title
    }

    private func change(_ title: String, _ before: String, _ after: String) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(title).font(.caption).foregroundStyle(.secondary)
            HStack(spacing: 6) {
                Text(before).foregroundStyle(.secondary)
                Image(systemName: "arrow.right").imageScale(.small).foregroundStyle(.secondary)
                    .accessibilityLabel("then")
                Text(after)
            }
            .font(.title3)
            .monospacedDigit()
        }
        .accessibilityElement(children: .combine)
    }
}

/// The setting for acting without the user. Off by default.
struct AutomaticCard: View {
    @Environment(FreeMemoryModel.self) private var free

    var body: some View {
        @Bindable var free = free
        Card {
            Toggle(isOn: $free.isAutomatic) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Free up memory automatically").font(.headline)
                    Text("When the memory pressure becomes critical, Sweep ends idle servers and helpers left behind, at most every 30 minutes, and tells you. It never restarts an app or shuts down a simulator by itself.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .toggleStyle(.switch)
            if free.isAutomatic, free.canNotify == false {
                Label(
                    "macOS does not let Sweep show notifications. You find what it did in History & Undo.",
                    systemImage: "bell.slash"
                )
                .font(.subheadline)
                .foregroundStyle(.orange)
            }
            if let outcome = free.automaticOutcome {
                Text("Last time: \(outcome.title.revealingHiddenCharacters)")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
        }
    }
}

/// The row in the menu bar. Ends what Sweep selects by itself, and says how it went.
struct QuickFreeRow: View {
    @Environment(FreeMemoryModel.self) private var free

    var body: some View {
        Button {
            Task { await free.quick() }
        } label: {
            HStack(spacing: 8) {
                Label {
                    Text("Free Up Memory")
                } icon: {
                    Image(systemName: "wind").frame(width: 20)
                }
                Spacer()
                if free.isBusy { ProgressView().controlSize(.mini).accessibilityLabel("Working") }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .buttonStyle(MenuRowStyle())
        .disabled(free.isBusy)
        .help("Ends idle servers and helpers left behind, right away. Nothing can undo that. The Memory screen shows a preview first.")
        if let note {
            Text(note.revealingHiddenCharacters)
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.leading, 36)
                .padding(.trailing, 8)
                .padding(.bottom, 5)
        }
    }

    private var note: String? {
        switch free.state {
        case .finished(let outcome):
            outcome.isGood
                ? outcome.title : localized("\(outcome.title) The Memory screen says what went wrong.")
        case .failed(let message): message
        case .idle, .looking, .choosing, .freeing: nil
        }
    }
}
