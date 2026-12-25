import SwiftUI

extension View {
    /// A card of Liquid Glass on macOS 26 and later, and of plain material before.
    @ViewBuilder
    func glassCard() -> some View {
        let shape = RoundedRectangle(cornerRadius: 16, style: .continuous)
        #if compiler(>=6.2)
            if #available(macOS 26, *) {
                glassEffect(.regular, in: shape)
            } else {
                background(.regularMaterial, in: shape)
            }
        #else
            background(.regularMaterial, in: shape)
        #endif
    }
}
