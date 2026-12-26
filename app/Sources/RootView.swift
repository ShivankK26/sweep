import AppKit
import SwiftUI

struct RootView: View {
    @Binding var screen: Screen?
    @Environment(AccessModel.self) private var access

    var body: some View {
        Group {
            switch access.stage {
            case .checking: Color.clear
            case .onboarding: AccessOnboardingView()
            case .main: main
            }
        }
        .frame(minWidth: 760, minHeight: 480)
        .onAppear { access.check() }
        // The user may have been in System Settings.
        .onReceive(
            NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)
        ) { _ in access.check() }
    }

    private var main: some View {
        NavigationSplitView {
            List(Screen.allCases, selection: $screen) { item in
                Label(item.title, systemImage: item.symbol)
            }
            .navigationSplitViewColumnWidth(min: 180, ideal: 230)
        } detail: {
            let screen = screen ?? .smartScan
            VStack(spacing: 0) {
                if access.showsBanner { PartialModeBanner() }
                Group {
                    switch screen {
                    case .smartScan: SmartScanView(screen: self.$screen)
                    case .spaceLens: SpaceLensView()
                    case .developer: DeveloperView()
                    case .aiModels: AIModelsView()
                    case .securityAudit: SecurityAuditView()
                    case .memory: MemoryView()
                    case .menuBar: MenuBarView()
                    case .history: HistoryView()
                    case .uninstaller: UninstallerView()
                    case .userFiles: UserFilesView()
                    case .updates: UpdatesView()
                    case .privacy: PrivacyView()
                    }
                }
                // Keeps the banner at the top when a screen has little to show.
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .navigationTitle(screen.title)
        }
    }
}
