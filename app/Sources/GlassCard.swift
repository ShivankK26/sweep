import SwiftUI

extension View {
    /// A card of Liquid Glass on macOS 26 and later, and of plain material before. Solid
    /// if the user wants less transparency.
    func glassCard() -> some View {
        modifier(GlassCard())
    }
}

private struct GlassCard: ViewModifier {
    /// A little lighter than the window. See docs/ACCESSIBILITY.md for the contrast.
    private static let solid = Color(white: 0.15)

    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: 16, style: .continuous)
        if reduceTransparency {
            content.background(Self.solid, in: shape).overlay { edge(shape) }
        } else {
            glass(content, in: shape).overlay {
                if contrast == .increased { edge(shape) }
            }
        }
    }

    /// Without glass, or with more contrast, one has to see where a card ends.
    private func edge(_ shape: some InsettableShape) -> some View {
        shape.strokeBorder(.white.opacity(contrast == .increased ? 0.6 : 0.2))
            .allowsHitTesting(false)
    }

    @ViewBuilder
    private func glass(_ content: Content, in shape: some Shape) -> some View {
        #if compiler(>=6.2)
            if #available(macOS 26, *) {
                content.glassEffect(.regular, in: shape)
            } else {
                content.background(.regularMaterial, in: shape)
            }
        #else
            content.background(.regularMaterial, in: shape)
        #endif
    }
}

/// Stacks its content on a full-width card.
struct Card<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 10) { content }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
            .glassCard()
    }
}
