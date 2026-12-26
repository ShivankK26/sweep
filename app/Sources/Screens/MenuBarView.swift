import AppKit
import SweepEngine
import SwiftUI

/// What opens below the icon in the menu bar. It shows numbers, opens things and frees
/// up memory. It has no way to change a file.
struct MenuBarPanel: View {
    @Binding var screen: Screen?
    @Environment(StatsModel.self) private var stats
    @Environment(\.openWindow) private var openWindow
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 10) {
            Card { StatsReadout() }
            VStack(spacing: 0) {
                action(localized("Open Sweep"), "macwindow") { showMainWindow() }
                action(localized("Smart Scan"), Screen.smartScan.symbol) { show(.smartScan) }
                QuickFreeRow()
                action(localized("Memory"), Screen.memory.symbol) { show(.memory) }
                action(localized("Open Trash in Finder"), "trash") { Self.openTrash() }
                    .help("Finder shows what is in the Trash and can empty it")
                Divider().padding(.vertical, 5).padding(.horizontal, 8)
                action(localized("Quit Sweep"), "power") { NSApp.terminate(nil) }
            }
            .padding(6)
            .glassCard()
        }
        .padding(12)
        .frame(width: 320)
        .background(DarkWindow())
        .onVisibilityChange { [stats] in stats.setSeen($0, in: .panel) }
    }

    private func action(
        _ title: String, _ symbol: String, perform: @escaping () -> Void
    ) -> some View {
        Button {
            // The panel stays open otherwise, on top of what it opened.
            dismiss()
            perform()
        } label: {
            Label {
                Text(title)
            } icon: {
                Image(systemName: symbol).frame(width: 20)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .buttonStyle(MenuRowStyle())
    }

    private func show(_ target: Screen) {
        screen = target
        showMainWindow()
    }

    private func showMainWindow() {
        openWindow(id: SweepApp.mainWindow)
        // The plain `activate()` asks the app in front, which may keep its place. Then
        // the window opens behind it.
        NSApp.activate(ignoringOtherApps: true)
    }

    /// Emptying is up to Finder and the user. Sweep never does it.
    private static func openTrash() {
        let home = FileManager.default.homeDirectoryForCurrentUser
        if !NSWorkspace.shared.open(home.appending(path: ".Trash", directoryHint: .isDirectory)) {
            // At least Finder, which has the Trash in its menu.
            NSWorkspace.shared.open(home)
        }
    }
}

/// A panel of the menu bar ignores `preferredColorScheme`.
private struct DarkWindow: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { Reader() }
    func updateNSView(_ view: NSView, context: Context) {}

    private final class Reader: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            window?.appearance = NSAppearance(named: .darkAqua)
        }
    }
}

struct MenuRowStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        Row(configuration: configuration)
    }

    private struct Row: View {
        let configuration: Configuration
        @State private var isHovered = false

        var body: some View {
            configuration.label
                .padding(.vertical, 5)
                .padding(.horizontal, 8)
                .background(
                    .primary.opacity(configuration.isPressed ? 0.2 : isHovered ? 0.1 : 0),
                    in: .rect(cornerRadius: 8))
                .contentShape(.rect)
                .onHover { isHovered = $0 }
        }
    }
}

/// The screen in the main window: the same numbers, and whether they are in the
/// menu bar.
struct MenuBarView: View {
    @Environment(StatsModel.self) private var stats

    var body: some View {
        @Bindable var stats = stats
        ScrollView {
            VStack(spacing: 14) {
                Card {
                    Toggle(isOn: $stats.showsMenuBarExtra) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Show Sweep in the menu bar").font(.headline)
                            Text(
                                stats.showsMenuBarExtra
                                    ? "Sweep stays there when you close this window, until you quit it."
                                    : "Sweep quits when you close this window."
                            )
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .toggleStyle(.switch)
                }
                Card { StatsReadout() }
                if let cores = stats.report?.coresPercent, !cores.isEmpty {
                    Card { CoreBars(cores: cores) }
                }
                Text("The curves show the last 5 minutes. Sweep looks every 2 seconds while you can see them, and every 30 seconds otherwise, to save energy.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(16)
        }
        .onVisibilityChange { [stats] in stats.setSeen($0, in: .screen) }
    }
}

private struct StatsReadout: View {
    @Environment(StatsModel.self) private var stats

    var body: some View {
        let report = stats.report
        let pressure = report?.memory?.pressure
        StatRow(symbol: "cpu", title: localized("CPU")) {
            Text(StatsText.percent(report?.cpuPercent))
        } chart: {
            Sparkline(
                points: stats.points, curves: [.init(color: .blue, value: \.cpu)], top: 100,
                summary: Sparkline.spoken(stats.points, \.cpu) { StatsText.percent($0) })
        }
        Divider()
        StatRow(symbol: "memorychip", title: localized("Memory pressure")) {
            HStack(spacing: 5) {
                Circle().fill(pressure?.color ?? .gray).frame(width: 8, height: 8)
                    .accessibilityHidden(true)
                Text(pressure?.title ?? StatsText.unknown)
                Text(StatsText.percent(report?.memory?.takenPercent)).foregroundStyle(.secondary)
            }
        } chart: {
            Sparkline(
                points: stats.points, curves: [.init(color: .blue, value: \.pressure)], top: 100,
                summary: Sparkline.spoken(stats.points, \.pressure) { StatsText.percent($0) })
        }
        Divider()
        StatRow(symbol: "network", title: localized("Network")) {
            VStack(alignment: .leading, spacing: 1) {
                rate("arrow.down", .blue, localized("Download"), report?.network?.receivedPerSecond)
                rate("arrow.up", .orange, localized("Upload"), report?.network?.sentPerSecond)
            }
        } chart: {
            Sparkline(
                points: stats.points,
                curves: [
                    .init(color: .orange, value: \.sent), .init(color: .blue, value: \.received),
                ],
                summary: highestRate
            )
            .help(highestRate)
        }
        Divider()
        StatRow(symbol: "internaldrive", title: localized("Disk")) {
            Text(report?.disk == nil
                ? StatsText.unknown : localized("\(StatsText.disk(report?.disk?.freeBytes)) free"))
        } chart: {
            DiskBar(disk: report?.disk)
        }
    }

    private func rate(
        _ symbol: String, _ color: Color, _ name: String, _ bytes: UInt64?
    ) -> some View {
        HStack(spacing: 5) {
            Image(systemName: symbol).foregroundStyle(color).imageScale(.small)
                .accessibilityLabel(name)
            Text(StatsText.rate(bytes))
        }
    }

    private var highestRate: String {
        guard let highest = Sparkline.highest(stats.points, [\.received, \.sent]) else {
            return localized("Nothing in the last 5 minutes")
        }
        return localized("Up to \(StatsText.rate(UInt64(highest))) in the last 5 minutes")
    }
}

private struct StatRow<Value: View, Chart: View>: View {
    let symbol: String
    let title: String
    @ViewBuilder let value: Value
    @ViewBuilder let chart: Chart

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: symbol)
                .foregroundStyle(.secondary)
                .frame(width: 20)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.caption).foregroundStyle(.secondary)
                value.monospacedDigit().lineLimit(1)
            }
            .frame(minWidth: 130, alignment: .leading)
            chart.frame(maxWidth: .infinity).frame(height: 28)
        }
        .accessibilityElement(children: .combine)
    }
}

private struct DiskBar: View {
    let disk: DiskTotals?

    var body: some View {
        if let disk, disk.totalBytes > 0 {
            let used = Double(disk.totalBytes - min(disk.freeBytes, disk.totalBytes))
            VStack(alignment: .trailing, spacing: 3) {
                GeometryReader { proxy in
                    Capsule().fill(.quaternary)
                    Capsule().fill(.blue)
                        .frame(width: proxy.size.width * used / Double(disk.totalBytes))
                }
                .frame(height: 6)
                Text("of \(StatsText.disk(disk.totalBytes))")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
            }
            .help(purgeable(disk))
        } else {
            Color.clear
        }
    }

    private func purgeable(_ disk: DiskTotals) -> String {
        guard let bytes = disk.purgeableBytes else {
            return localized("macOS does not say how much more it could make room for")
        }
        return localized("macOS can make room for \(StatsText.disk(bytes)) more when something needs it")
    }
}

private struct CoreBars: View {
    let cores: [Double]

    var body: some View {
        Text("CPU cores").font(.headline).accessibilityAddTraits(.isHeader)
        HStack(alignment: .bottom, spacing: 4) {
            ForEach(Array(cores.enumerated()), id: \.offset) { index, percent in
                GeometryReader { proxy in
                    VStack(spacing: 0) {
                        Spacer(minLength: 0)
                        UnevenRoundedRectangle(topLeadingRadius: 3, topTrailingRadius: 3)
                            .fill(.blue)
                            .frame(height: max(1, proxy.size.height * min(percent, 100) / 100))
                    }
                }
                .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 3))
                .frame(maxWidth: 28)
                .help("Core \(index + 1): \(StatsText.percent(percent))")
                .accessibilityElement()
                .accessibilityLabel("Core \(index + 1), \(StatsText.percent(percent))")
            }
        }
        .frame(height: 48)
    }
}
