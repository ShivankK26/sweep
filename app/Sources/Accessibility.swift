import Accessibility
import SwiftUI

/// What nothing can be done about any more, or what is turned off. Secondary text stays
/// readable with it, see docs/ACCESSIBILITY.md.
enum Faded {
    static let opacity = 0.9
}

extension View {
    /// For a button that opens and closes something below it. VoiceOver says which it is.
    func accessibilityDisclosure(
        _ isOpen: Bool, hides: LocalizedStringKey, shows: LocalizedStringKey
    ) -> some View {
        accessibilityValue(isOpen ? Text("Expanded") : Text("Collapsed"))
            .accessibilityHint(isOpen ? Text(hides) : Text(shows))
    }

    /// Lets VoiceOver say what happened when this appears or changes, because the focus is
    /// somewhere else then. The user should not have to look for it.
    func announced(_ text: String) -> some View {
        onChange(of: text, initial: true) {
            AccessibilityNotification.Announcement(text.revealingHiddenCharacters).post()
        }
    }
}
