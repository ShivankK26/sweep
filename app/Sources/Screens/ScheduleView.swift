import SweepEngine
import SwiftUI

/// The Settings window.
struct SettingsView: View {
    var body: some View {
        TabView {
            ScheduleView()
                .tabItem { Label("Schedule", systemImage: "calendar.badge.clock") }
        }
        .frame(width: 560)
        .frame(minHeight: 420, idealHeight: 640, maxHeight: .infinity)
    }
}

/// When Sweep looks by itself, at what, and what it found the last time.
struct ScheduleView: View {
    @Environment(ScheduleModel.self) private var model

    var body: some View {
        ScrollView {
            VStack(spacing: 14) {
                if let schedule = model.schedule {
                    WhenCard(schedule: schedule)
                    WhatCard(schedule: schedule)
                    LowDiskCard(schedule: schedule)
                    LastCheckCard()
                }
                if let failure = model.failure {
                    Card {
                        Label(
                            failure.revealingHiddenCharacters,
                            systemImage: "exclamationmark.circle"
                        )
                        .foregroundStyle(.orange)
                        .fixedSize(horizontal: false, vertical: true)
                        if model.schedule == nil {
                            Button("Start Over") { Task { await model.startOver() } }
                        }
                    }
                    .announced(failure)
                }
            }
            .padding(16)
        }
        .background(Color.indigo.opacity(0.06).gradient)
        .task { await model.screenAppeared() }
    }
}

private struct WhenCard: View {
    let schedule: CheckSchedule
    @Environment(ScheduleModel.self) private var model
    @Environment(StatsModel.self) private var stats

    var body: some View {
        Card {
            Text("Look at this Mac by itself").font(.headline).accessibilityAddTraits(.isHeader)
            Text("Sweep looks and tells you what it found. It never cleans anything by itself.")
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Picker("How often", selection: value(\.frequency)) {
                ForEach(ScheduleFrequency.all, id: \.self) { Text($0.title) }
            }
            .pickerStyle(.segmented)
            if schedule.frequency == .weekly {
                Picker("Day", selection: value(\.weekday)) {
                    ForEach(UInt8(0)..<7, id: \.self) { Text(ScheduleText.weekday($0)) }
                }
                .fixedSize()
            }
            if schedule.frequency == .monthly {
                Picker("Day of the month", selection: value(\.dayOfMonth)) {
                    ForEach(UInt8(1)...31, id: \.self) { Text(verbatim: "\($0)") }
                }
                .fixedSize()
                if schedule.dayOfMonth > 28 {
                    Text("A shorter month uses its last day.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
            }
            if schedule.frequency != .off {
                DatePicker("Time", selection: time, displayedComponents: .hourAndMinute)
                    .fixedSize()
                if let next = model.nextRun {
                    Text("Next: \(ScheduleText.date(next))")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
                notes
            }
        }
    }

    @ViewBuilder
    private var notes: some View {
        note(
            stats.showsMenuBarExtra
                ? localized("This works while Sweep is open. You can close its window: the icon in the menu bar is enough. What was missed is made up for once.")
                : localized("This works while Sweep is open. Sweep quits when you close its window, unless you show it in the menu bar. What was missed is made up for once."),
            symbol: "info.circle", color: .secondary)
        if model.canNotify == false {
            note(
                localized("macOS does not let Sweep show notifications. You can allow them in System Settings > Notifications. Until then, you find the results here."),
                symbol: "bell.slash", color: .orange)
        }
    }

    private func note(_ text: String, symbol: String, color: Color) -> some View {
        Label(text, systemImage: symbol)
            .font(.subheadline)
            .foregroundStyle(color)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var time: Binding<Date> {
        Binding {
            ScheduleText.date(hour: schedule.hour, minute: schedule.minute)
        } set: { date in
            let parts = Calendar.current.dateComponents([.hour, .minute], from: date)
            model.change {
                $0.hour = UInt8(clamping: parts.hour ?? 0)
                $0.minute = UInt8(clamping: parts.minute ?? 0)
            }
        }
    }

    private func value<T: Sendable>(
        _ path: WritableKeyPath<CheckSchedule, T> & Sendable
    ) -> Binding<T> {
        model.binding(schedule, path)
    }
}

private struct WhatCard: View {
    let schedule: CheckSchedule
    @Environment(ScheduleModel.self) private var model

    var body: some View {
        Card {
            Text("What to look at").font(.headline).accessibilityAddTraits(.isHeader)
            row(
                \.smartScan, localized("Smart Scan"),
                localized("How much space caches and logs take up"))
            row(
                \.malware, localized("Malware and adware"),
                localized("Reads into programs, startup items and downloads. macOS may ask once whether Sweep may open your Downloads folder."))
            row(
                \.memoryPressure, localized("Memory pressure"),
                localized("Whether your Mac is short of memory at that moment"))
            row(
                \.diskSpace, localized("Disk space"),
                localized("Whether your disk is almost full. While a schedule is on, Sweep also looks every few minutes and warns you once."))
        }
    }

    private func row(
        _ path: WritableKeyPath<CheckSchedule, Bool> & Sendable, _ title: String, _ detail: String
    ) -> some View {
        Toggle(isOn: model.binding(schedule, path)) {
            TitleAndDetail(title: title, detail: detail)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .toggleStyle(.switch)
    }
}

private struct LowDiskCard: View {
    let schedule: CheckSchedule
    @Environment(ScheduleModel.self) private var model

    var body: some View {
        Card {
            Picker("Warn me below", selection: model.binding(schedule, \.lowDiskBytes)) {
                ForEach(ScheduleText.limits(including: schedule.lowDiskBytes), id: \.self) {
                    Text(fileSize($0))
                }
            }
            .fixedSize()
            .disabled(!schedule.diskSpace)
            Text("Of free disk space, together with what macOS can make room for by itself.")
                .font(.subheadline)
                .foregroundStyle(.secondary)
        }
    }
}

private struct LastCheckCard: View {
    @Environment(ScheduleModel.self) private var model

    var body: some View {
        Card {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Last check").font(.headline).accessibilityAddTraits(.isHeader)
                    Text(
                        model.summary.map { ScheduleText.date(Date(unixMs: $0.finishedUnixMs)) }
                            ?? localized("Not yet"))
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                if model.isChecking {
                    ProgressView().controlSize(.small).accessibilityLabel("Working")
                }
                Button("Check Now") { Task { await model.checkNow() } }
                    .disabled(model.isChecking)
                    .help("Looks right away. Changes nothing.")
            }
            if let summary = model.summary {
                ForEach(summary.lines) { line in
                    Divider()
                    HStack(spacing: 10) {
                        Image(systemName: line.symbol)
                            .foregroundStyle(line.needsAttention ? .orange : .secondary)
                            .frame(width: 24)
                            .accessibilityHidden(true)
                        TitleAndDetail(title: line.title, detail: line.detail)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }
}

extension ScheduleModel {
    /// Changes one value of the schedule.
    fileprivate func binding<T: Sendable>(
        _ schedule: CheckSchedule, _ path: WritableKeyPath<CheckSchedule, T> & Sendable
    ) -> Binding<T> {
        Binding {
            schedule[keyPath: path]
        } set: { value in
            self.change { $0[keyPath: path] = value }
        }
    }
}
