import SweepEngine
import SwiftUI

struct SmartScanView: View {
    @Environment(ScanModel.self) private var scan

    var body: some View {
        switch scan.state {
        case .idle:
            ContentUnavailableView {
                Label("Smart Scan", systemImage: Screen.smartScan.symbol)
            } description: {
                Text(Screen.smartScan.plan)
                Text("Sweep only looks. This app cannot clean anything yet.")
            } actions: {
                Button("Scan") { scan.start() }
                    .buttonStyle(.borderedProminent)
            }
        case .scanning:
            ProgressView("Looking for known caches and logs…")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .finished(let summary):
            ScanResultsView(summary: summary)
                .toolbar {
                    Button("Scan Again", systemImage: "arrow.clockwise") { scan.start() }
                }
        case .failed(let message):
            ContentUnavailableView {
                Label("The scan did not finish", systemImage: "exclamationmark.circle")
            } description: {
                Text(message)
            } actions: {
                Button("Try Again") { scan.start() }
            }
        }
    }
}

private struct ScanResultsView: View {
    let summary: ScanSummary
    @Environment(AccessModel.self) private var access

    var body: some View {
        Form {
            ForEach(summary.tiers, id: \.tier) { total in
                Section {
                    let findings = summary.findings.filter { $0.tier == total.tier }
                    ForEach(findings, id: \.ruleId, content: FindingRow.init)
                    if findings.isEmpty {
                        Text("Nothing found").foregroundStyle(.secondary)
                    }
                } header: {
                    HStack {
                        VStack(alignment: .leading) {
                            Text(total.tier.title)
                            Text(total.tier.detail)
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        Text(size(total.reclaimableBytes)).monospacedDigit()
                    }
                }
            }
            if !summary.skippedAreas.isEmpty {
                Section("Skipped: needs Full Disk Access (\(summary.skippedAreas.count))") {
                    Text(summary.skippedAreas.joined(separator: ", "))
                    if access.status == .granted {
                        Text("Sweep has access now. Scan again to include this.")
                    } else {
                        Text("This is missing from the totals above.")
                            .foregroundStyle(.secondary)
                    }
                }
            }
            if summary.unmeasuredPlaces > 0 {
                Section("Unmeasured") {
                    Text("Sweep could not look into \(summary.unmeasuredPlaces) place(s), so they are missing from these totals.")
                }
            }
        }
        .formStyle(.grouped)
    }
}

private struct FindingRow: View {
    let finding: FindingSummary

    /// Says so when the size is not exact.
    private var sizeText: String {
        let bytes = size(finding.reclaimableBytes)
        return switch (finding.complete, finding.upperBound) {
        case (true, false): bytes
        case (true, true): "up to \(bytes)"
        case (false, false): "at least \(bytes)"
        case (false, true): "about \(bytes)"
        }
    }

    var body: some View {
        LabeledContent {
            Text(sizeText).monospacedDigit()
        } label: {
            Text(finding.app)
            Text(finding.explanation)
            if let warning = finding.warning {
                Text(warning)
            }
            if finding.inUse == true {
                Text("In use right now")
            }
        }
    }
}

private func size(_ bytes: UInt64) -> String {
    Int64(clamping: bytes).formatted(.byteCount(style: .file, spellsOutZero: false))
}
