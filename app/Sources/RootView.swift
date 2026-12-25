import SwiftUI

struct RootView: View {
    @Binding var screen: Screen?

    var body: some View {
        NavigationSplitView {
            List(Screen.allCases, selection: $screen) { item in
                Label(item.title, systemImage: item.symbol)
            }
            .navigationSplitViewColumnWidth(min: 180, ideal: 200)
        } detail: {
            let screen = screen ?? .smartScan
            Group {
                switch screen {
                case .smartScan: SmartScanView()
                case .securityAudit: SecurityAuditView()
                case .memory: MemoryView()
                case .history: HistoryView()
                default: PlaceholderView(screen: screen)
                }
            }
            .navigationTitle(screen.title)
        }
        .frame(minWidth: 760, minHeight: 480)
    }
}
