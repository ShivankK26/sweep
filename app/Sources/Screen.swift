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
        case .smartScan: localized("Smart Scan")
        case .spaceLens: localized("Space Lens")
        case .developer: localized("Developer")
        case .aiModels: localized("AI Models")
        case .uninstaller: localized("Uninstaller")
        case .userFiles: localized("Duplicates & Large Files")
        case .updates: localized("Updates")
        case .memory: localized("Memory")
        case .menuBar: localized("Menu Bar")
        case .securityAudit: localized("Security Audit")
        case .privacy: localized("Privacy")
        case .history: localized("History & Undo")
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
        case .smartScan: localized("See what takes up space, sorted by how safe it is to remove.")
        case .spaceLens: localized("See what takes up space in any folder, as a sunburst.")
        case .developer: localized("Review build caches, simulators and package downloads.")
        case .aiModels: localized("See local AI models with their size and when they were last opened.")
        case .uninstaller: localized("Remove apps together with the files they leave behind.")
        case .userFiles: localized("Find files you have twice, and large ones you no longer use.")
        case .updates: localized("See which apps have a newer version, and where to get it.")
        case .memory: localized("Check memory pressure and free up memory.")
        case .menuBar: localized("Keep an eye on your Mac from the menu bar.")
        case .securityAudit: localized("Review what starts by itself and who signed it, and look for malware.")
        case .privacy: localized("See what apps and extensions may do, and tidy up traces.")
        case .history: localized("Look back at every cleanup and put files back.")
        }
    }
}
