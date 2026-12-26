import AppKit
import SwiftUI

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
    @State private var memory = MemoryModel()
    @State private var stats = StatsModel()
    @State private var history = HistoryModel()
    @State private var uninstaller = UninstallerModel()

    var body: some Scene {
        Window("Sweep", id: Self.mainWindow) {
            RootView(screen: $screen)
                .environment(access)
                .environment(scan)
                .environment(lens)
                .environment(developer)
                .environment(models)
                .environment(audit)
                .environment(memory)
                .environment(stats)
                .environment(history)
                .environment(uninstaller)
                .preferredColorScheme(.dark)
        }
        .defaultSize(width: 980, height: 640)
        .commands {
            CommandMenu("Go") {
                ForEach(Array(Screen.allCases.enumerated()), id: \.element) { index, item in
                    Button(item.title) { screen = item }
                        .keyboardShortcut(KeyEquivalent(Character("\(index + 1)")))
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
        }
        .menuBarExtraStyle(.window)
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    /// Without the icon in the menu bar, closing the window is the end.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        !StatsModel.showsMenuBarExtra()
    }
}
