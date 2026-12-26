import AppKit
import SweepEngine
import SwiftUI
import UniformTypeIdentifiers

/// Shows memory use and what may be wasting it, and frees some of it when told to.
struct MemoryView: View {
    @Environment(MemoryModel.self) private var memory

    var body: some View {
        Group {
            if let report = memory.report {
                MemoryReportView(report: report, failure: memory.failure)
            } else if let failure = memory.failure {
                ContentUnavailableView {
                    Label("Memory use is not available", systemImage: "exclamationmark.circle")
                } description: {
                    Text(failure)
                }
            } else {
                ProgressView()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .onAppear { memory.screenAppeared() }
        .onDisappear { memory.screenDisappeared() }
    }
}

private struct MemoryReportView: View {
    let report: MemoryReport
    let failure: String?

    var body: some View {
        ScrollView {
            VStack(spacing: 14) {
                if let failure {
                    Card {
                        Label(
                            "These numbers are old: \(failure)", systemImage: "exclamationmark.circle")
                    }
                }
                Card {
                    PressureRow(totals: report.totals)
                    Divider()
                    HStack(spacing: 32) {
                        figure(
                            localized("Memory used"),
                            localized("\(memorySize(report.totals.usedBytes)) of \(memorySize(report.totals.totalBytes))"))
                        figure(localized("Swap used"), report.totals.swapUsedBytes.map(memorySize) ?? localized("Unknown"))
                            .help("Memory that was moved to the disk")
                    }
                    BreakdownRow(totals: report.totals)
                }
                FreeMemoryCard()
                SuspectsCard(report: report)
                AutomaticCard()
                TopCard(report: report)
            }
            .padding(16)
        }
        .background((report.totals.pressure?.color ?? .gray).opacity(0.06).gradient)
    }

    private func figure(_ title: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(title).font(.caption).foregroundStyle(.secondary)
            Text(value).font(.title3).monospacedDigit()
        }
        .accessibilityElement(children: .combine)
    }
}

extension MemoryPressure {
    var color: Color {
        switch self {
        case .normal: .green
        case .warning: .yellow
        case .critical: .orange
        }
    }
}

private struct PressureRow: View {
    let totals: MemoryTotals
    @Environment(FreeMemoryModel.self) private var free

    var body: some View {
        HStack(spacing: 16) {
            if let available = totals.availablePercent {
                let taken = 100 - Double(min(available, 100))
                Gauge(value: taken, in: 0...100) {
                    Text("Memory pressure")
                } currentValueLabel: {
                    Text("\(Int(taken))%")
                }
                .gaugeStyle(.accessoryCircularCapacity)
                .tint(totals.pressure?.color ?? .gray)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text("Memory pressure: \(totals.pressure?.title ?? localized("Unknown"))")
                    .font(.headline)
                Text(totals.pressure?.detail ?? localized("macOS did not say how it is doing."))
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            Button("Quick") { Task { await free.quick() } }
                .disabled(free.isBusy)
                .help("Ends idle servers and helpers left behind right away, without a preview")
            Button("Free Up Memory…") { Task { await free.look() } }
                .buttonStyle(.borderedProminent)
                // Only looks, so Return may do it.
                .keyboardShortcut(.defaultAction)
                .disabled(free.isBusy)
                .help("Shows what could go. Nothing ends before you choose.")
        }
        .padding(.vertical, 4)
    }
}

private struct BreakdownRow: View {
    let totals: MemoryTotals

    private struct Part: Identifiable {
        let name: String
        let bytes: UInt64
        let color: Color
        let help: String
        var id: String { name }
    }

    private var parts: [Part] {
        [
            Part(name: localized("Apps"), bytes: totals.appBytes, color: .blue,
                 help: localized("What apps asked for and still hold")),
            Part(name: localized("Wired"), bytes: totals.wiredBytes, color: .orange,
                 help: localized("Has to stay in memory, mostly for macOS itself")),
            Part(name: localized("Compressed"), bytes: totals.compressedBytes, color: .purple,
                 help: localized("Memory that was squeezed to make room")),
            Part(name: localized("Cached files"), bytes: totals.cachedBytes, color: .teal,
                 help: localized("Given up as soon as an app needs the space")),
            Part(name: localized("Free"), bytes: totals.freeBytes, color: Color(white: 0.45),
                 help: localized("Not used for anything")),
            Part(name: localized("Other"), bytes: totals.otherBytes, color: Color(white: 0.3),
                 help: localized("Reserved by the hardware or not accounted for")),
        ]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            GeometryReader { proxy in
                let gap = 2.0
                let width = max(0, proxy.size.width - gap * Double(parts.count - 1))
                // Not the total: the counters are not read at exactly the same time.
                let sum = max(1, parts.reduce(0.0) { $0 + Double($1.bytes) })
                HStack(spacing: gap) {
                    ForEach(parts) { part in
                        Rectangle()
                            .fill(part.color)
                            .frame(width: width * Double(part.bytes) / sum)
                    }
                }
            }
            .frame(height: 14)
            .clipShape(.capsule)
            .accessibilityHidden(true)

            LazyVGrid(
                columns: [GridItem(.adaptive(minimum: 150), alignment: .leading)],
                alignment: .leading, spacing: 6
            ) {
                ForEach(parts) { part in
                    HStack(spacing: 6) {
                        Circle().fill(part.color).frame(width: 8, height: 8)
                        Text(part.name)
                        Text(memorySize(part.bytes)).foregroundStyle(.secondary).monospacedDigit()
                    }
                    .font(.subheadline)
                    .help(part.help)
                    .accessibilityElement(children: .combine)
                }
            }
        }
        .padding(.vertical, 4)
    }
}

private struct SuspectsCard: View {
    let report: MemoryReport

    var body: some View {
        Card {
            TitleAndDetail(
                title: localized("Suspects"),
                detail: localized("These may be wasting memory. Free Up Memory looks closer at them."))
                .font(.headline)
            ForEach(Array(report.suspects.enumerated()), id: \.offset) { _, suspect in
                Divider()
                HStack(spacing: 10) {
                    Image(systemName: suspect.kind.symbol)
                        .frame(width: 24)
                        .accessibilityHidden(true)
                    TitleAndDetail(
                        title: "\(suspect.name) · \(suspect.kind.title)", detail: suspect.reason)
                    Spacer()
                    Text(memorySize(suspect.footprintBytes)).monospacedDigit()
                }
                .accessibilityElement(children: .combine)
            }
            if report.suspects.isEmpty {
                Text("Nothing so far").foregroundStyle(.secondary)
            }
            if report.watchedSeconds < 10 * 60 {
                Text("Growing apps and idle servers show up after 5 to 10 minutes. Sweep keeps watching while you use other screens.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
    }
}

private struct TopCard: View {
    let report: MemoryReport
    @State private var grouping = Grouping.apps

    private enum Grouping: CaseIterable {
        case apps, processes

        var title: String {
            switch self {
            case .apps: localized("Apps")
            case .processes: localized("Processes")
            }
        }
    }

    private static let limit = 12

    var body: some View {
        Card {
            HStack {
                Text("Using the most memory").font(.headline).accessibilityAddTraits(.isHeader)
                Spacer()
                Picker("Show", selection: $grouping) {
                    ForEach(Grouping.allCases, id: \.self) { Text($0.title) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
            }
            switch grouping {
            case .apps:
                ForEach(Array(report.apps.prefix(Self.limit).enumerated()), id: \.offset) { _, app in
                    UseRow(
                        name: app.name,
                        detail: counted(Int(app.processes), .process),
                        icon: icon(for: app.bundlePath), bytes: app.footprintBytes,
                        cpu: app.cpuPercent)
                }
            case .processes:
                ForEach(report.processes.prefix(Self.limit), id: \.pid) { process in
                    UseRow(
                        name: process.name,
                        detail: process.app == process.name
                            ? localized("Process \(String(process.pid))") : localized("Process \(String(process.pid)), part of \(process.app)"),
                        icon: icon(for: bundlePath(of: process)), bytes: process.footprintBytes,
                        cpu: process.cpuPercent)
                }
            }
            if report.unreadableProcesses > 0 {
                Text("\(report.unreadableProcesses) processes of macOS and other users are not listed, because macOS does not show their memory.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
    }

    private func bundlePath(of process: ProcessMemoryUse) -> String? {
        report.apps.first { $0.name == process.app }?.bundlePath
    }

    private func icon(for bundlePath: String?) -> NSImage {
        if let bundlePath {
            NSWorkspace.shared.icon(forFile: bundlePath)
        } else {
            NSWorkspace.shared.icon(for: .unixExecutable)
        }
    }
}

private struct UseRow: View {
    let name: String
    let detail: String
    let icon: NSImage
    let bytes: UInt64
    let cpu: Double?

    var body: some View {
        Divider()
        HStack(spacing: 10) {
            Image(nsImage: icon)
                .resizable()
                .frame(width: 24, height: 24)
                .accessibilityHidden(true)
            TitleAndDetail(title: name, detail: detail)
            Spacer()
            VStack(alignment: .trailing, spacing: 2) {
                Text(memorySize(bytes))
                if let cpu {
                    Text("\(cpu.formatted(.number.precision(.fractionLength(1))))% CPU")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
            }
            .monospacedDigit()
        }
        .accessibilityElement(children: .combine)
    }
}

/// Other programs choose their names, so hidden characters are shown.
struct TitleAndDetail: View {
    let title: String
    let detail: String

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title.revealingHiddenCharacters)
            Text(detail.revealingHiddenCharacters)
                .font(.subheadline)
                .foregroundStyle(.secondary)
        }
    }
}
