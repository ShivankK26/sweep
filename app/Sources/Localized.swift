import Foundation

/// A text for people that is not a literal in a SwiftUI view, from `Localizable.xcstrings`.
/// Xcode finds these calls by the type of the argument. See docs/LOCALIZATION.md.
func localized(_ text: String.LocalizationValue) -> String {
    String(localized: text, bundle: BundleOfThisCode.bundle)
}

/// The app, or the tests, which have their own copy of the texts.
private final class BundleOfThisCode {
    static let bundle = Bundle(for: BundleOfThisCode.self)
}

/// Things that Sweep counts. Each has its own text, because languages have more ways to
/// build a plural than adding an "s".
enum Countable {
    case app, area, browserExtension, command, file, folder, item, knownThreat, leftover, line
    case model, moreSet, newerVersion, place, process, rule, setOfEqualFiles, smallerItem
}

/// "1 item", "3 items"
func counted(_ number: Int, _ things: Countable) -> String {
    switch things {
    case .app: localized("\(number) apps")
    case .area: localized("\(number) areas")
    case .browserExtension: localized("\(number) extensions")
    case .command: localized("\(number) commands")
    case .file: localized("\(number) files")
    case .folder: localized("\(number) folders")
    case .item: localized("\(number) items")
    case .knownThreat: localized("\(number) known threats")
    case .leftover: localized("\(number) leftovers")
    case .line: localized("\(number) lines")
    case .model: localized("\(number) models")
    case .moreSet: localized("\(number) more sets")
    case .newerVersion: localized("\(number) newer versions")
    case .place: localized("\(number) places")
    case .process: localized("\(number) processes")
    case .rule: localized("\(number) rules")
    case .setOfEqualFiles: localized("\(number) sets of equal files")
    case .smallerItem: localized("\(number) smaller items")
    }
}
