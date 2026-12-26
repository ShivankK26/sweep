/// The nine screens in the sidebar.
enum Screen: String, CaseIterable, Identifiable {
    case smartScan
    case spaceLens
    case developer
    case aiModels
    case uninstaller
    case memory
    case menuBar
    case securityAudit
    case history

    var id: Self { self }

    var title: String {
        switch self {
        case .smartScan: "Smart Scan"
        case .spaceLens: "Space Lens"
        case .developer: "Developer"
        case .aiModels: "AI Models"
        case .uninstaller: "Uninstaller"
        case .memory: "Memory"
        case .menuBar: "Menu Bar"
        case .securityAudit: "Security Audit"
        case .history: "History & Undo"
        }
    }

    var symbol: String {
        switch self {
        case .smartScan: "magnifyingglass"
        case .spaceLens: "chart.pie"
        case .developer: "hammer"
        case .aiModels: "brain"
        case .uninstaller: "xmark.app"
        case .memory: "memorychip"
        case .menuBar: "menubar.rectangle"
        case .securityAudit: "checkmark.shield"
        case .history: "clock.arrow.circlepath"
        }
    }

    /// What the screen is for, in one sentence.
    var plan: String {
        switch self {
        case .smartScan: "See what takes up space, sorted by how safe it is to remove."
        case .spaceLens: "See what takes up space in any folder, as a sunburst."
        case .developer: "Review build caches, simulators and package downloads."
        case .aiModels: "See local AI models with their size and when they were last opened."
        case .uninstaller: "Remove apps together with the files they leave behind."
        case .memory: "Check memory pressure and free up memory."
        case .menuBar: "Keep an eye on your Mac from the menu bar."
        case .securityAudit: "Review what starts by itself and who signed it, and look for malware."
        case .history: "Look back at every cleanup and put files back."
        }
    }
}
