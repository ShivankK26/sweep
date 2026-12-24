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
                Text("Sweep only looks. This version cannot delete anything.")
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
                    LabeledContent {
                        Text(size(total.reclaimableBytes)).monospacedDigit()
                    } label: {
                        Text(total.tier.title)
                        Text(total.tier.detail)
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

    var body: some View {
        LabeledContent {
            Text(size(finding.reclaimableBytes)).monospacedDigit()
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
    Int64(clamping: bytes).formatted(.byteCount(style: .file))
}
