import SwiftUI

/// Stands in for a screen that is not built yet, and says so.
struct PlaceholderView: View {
    let screen: Screen

    var body: some View {
        ContentUnavailableView {
            Label(screen.title, systemImage: screen.symbol)
        } description: {
            Text(screen.plan)
            Text("Not built yet.")
        }
    }
}
