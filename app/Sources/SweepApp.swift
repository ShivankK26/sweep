import AppKit
import SwiftUI
import UserNotifications

@main
struct SweepApp: App {
    static let mainWindow = "main"

    @NSApplicationDelegateAdaptor private var delegate: AppDelegate
    @State private var screen: Screen? = .smartScan
    @State private var access = AccessModel()
    @State private var scan = ScanModel()
    @State private var lens = LensModel()
    @State private var developer = DeveloperModel()
    @State private var models = AIModelsModel()
    @State private var audit = AuditModel()
    @State private var malware = MalwareModel()
    @State private var memory: MemoryModel
    @State private var free: FreeMemoryModel
    @State private var stats = StatsModel()
    @State private var history = HistoryModel()
    @State private var uninstaller = UninstallerModel()
    @State private var userFiles = UserFilesModel()
    @State private var updates = UpdatesModel()
    @State private var privacy = PrivacyModel()
    @State private var schedule: ScheduleModel

    init() {
        let memory = MemoryModel()
        let free = FreeMemoryModel(calls: FreeMemoryEngine(monitor: memory.monitor))
        memory.onReport = { report in
            Task { await free.observe(report.totals.pressure) }
        }
        memory.startWatching()
        _memory = State(initialValue: memory)
        _free = State(initialValue: free)
        let schedule = ScheduleModel()
        schedule.startWatching()
        _schedule = State(initialValue: schedule)
    }

    var body: some Scene {
        Window("Sweep", id: Self.mainWindow) {
            RootView(screen: $screen)
                .environment(access)
                .environment(scan)
                .environment(lens)
                .environment(developer)
                .environment(models)
                .environment(audit)
                .environment(malware)
                .environment(memory)
                .environment(free)
                .environment(stats)
                .environment(history)
                .environment(uninstaller)
                .environment(userFiles)
                .environment(updates)
                .environment(privacy)
                .preferredColorScheme(.dark)
        }
        .defaultSize(width: 980, height: 640)
        .commands {
            CommandMenu("Go") {
                ForEach(Screen.allCases) { item in
                    Button(item.title) { screen = item }
                        .keyboardShortcut(KeyEquivalent(item.shortcut))
                }
                Divider()
                Button("Scan Now") {
                    screen = .smartScan
                    scan.start()
                }
                .keyboardShortcut("r")
                .disabled(scan.isBusy || access.stage != .main)
            }
        }

        MenuBarExtra(
            "Sweep", systemImage: "gauge.with.dots.needle.33percent",
            isInserted: $stats.showsMenuBarExtra
        ) {
            MenuBarPanel(screen: $screen)
                .environment(stats)
                .environment(free)
        }
        .menuBarExtraStyle(.window)

        Settings {
            SettingsView()
                .environment(schedule)
                .environment(stats)
                .preferredColorScheme(.dark)
        }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    /// Early enough for the notification that started Sweep.
    func applicationWillFinishLaunching(_ notification: Notification) {
        UNUserNotificationCenter.current().delegate = NotificationClicks.shared
    }

    /// Without the icon in the menu bar, closing the window is the end.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        !StatsModel.showsMenuBarExtra()
    }
}
