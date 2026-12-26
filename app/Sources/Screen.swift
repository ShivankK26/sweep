/// The screens in the sidebar.
enum Screen: String, CaseIterable, Identifiable {
    case smartScan
    case spaceLens
    case developer
    case aiModels
    case uninstaller
    case userFiles
    case updates
    case memory
    case menuBar
    case securityAudit
    case privacy
    case history

    var id: Self { self }

    var title: String {
        switch self {
        case .smartScan: "Smart Scan"
        case .spaceLens: "Space Lens"
        case .developer: "Developer"
        case .aiModels: "AI Models"
        case .uninstaller: "Uninstaller"
        case .userFiles: "Duplicates & Large Files"
        case .updates: "Updates"
        case .memory: "Memory"
        case .menuBar: "Menu Bar"
        case .securityAudit: "Security Audit"
        case .privacy: "Privacy"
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
        case .userFiles: "doc.on.doc"
        case .updates: "arrow.down.app"
        case .memory: "memorychip"
        case .menuBar: "menubar.rectangle"
        case .securityAudit: "checkmark.shield"
        case .privacy: "hand.raised"
        case .history: "clock.arrow.circlepath"
        }
    }

    /// For the Go menu, together with the command key.
    var shortcut: Character {
        switch self {
        case .smartScan: "1"
        case .spaceLens: "2"
        case .developer: "3"
        case .aiModels: "4"
        case .uninstaller: "5"
        case .memory: "6"
        case .menuBar: "7"
        case .securityAudit: "8"
        case .history: "9"
        case .userFiles: "0"
        case .updates: "u"
        case .privacy: "p"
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
        case .userFiles: "Find files you have twice, and large ones you no longer use."
        case .updates: "See which apps have a newer version, and where to get it."
        case .memory: "Check memory pressure and free up memory."
        case .menuBar: "Keep an eye on your Mac from the menu bar."
        case .securityAudit: "Review what starts by itself and who signed it, and look for malware."
        case .privacy: "See what apps and extensions may do, and tidy up traces."
        case .history: "Look back at every cleanup and put files back."
        }
    }
}
