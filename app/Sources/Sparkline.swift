import SwiftUI

/// Small curves over the last minutes, without axes. All of them share one scale.
struct Sparkline: View {
    let points: [StatsPoint]
    let curves: [Curve]
    /// The value at the upper edge. `nil` fits the highest one.
    var top: Double?
    /// The curves in words. See `spoken`.
    let summary: String

    struct Curve {
        let color: Color
        let value: (StatsPoint) -> Double?
    }

    var body: some View {
        Canvas { context, size in
            let top = self.top ?? Self.highest(points, curves.map(\.value)) ?? 1
            // Room for the thickness of the line.
            let area = CGRect(origin: .zero, size: size).insetBy(dx: 0, dy: 1.5)
            for curve in curves {
                for line in Self.lines(points, top: top, value: curve.value) {
                    var path = Path()
                    path.addLines(
                        line.map {
                            CGPoint(
                                x: area.minX + $0.x * area.width,
                                y: area.maxY - $0.y * area.height)
                        })
                    context.stroke(
                        path, with: .color(curve.color),
                        style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round))
                }
            }
        }
        .background(alignment: .bottom) {
            Rectangle().fill(.quaternary).frame(height: 1)
        }
        .accessibilityElement()
        .accessibilityLabel(summary)
        .accessibilityHidden(summary.isEmpty)
    }

    /// What a curve shows, for people who do not see it. Empty without a curve.
    static func spoken(
        _ points: [StatsPoint], _ value: (StatsPoint) -> Double?, format: (Double) -> String
    ) -> String {
        let values = points.compactMap(value)
        guard values.count > 1, let lowest = values.min(), let highest = values.max() else {
            return ""
        }
        return localized(
            "In the last 5 minutes from \(format(lowest)) to \(format(highest))")
    }

    static func highest(
        _ points: [StatsPoint], _ values: [(StatsPoint) -> Double?]
    ) -> Double? {
        values.flatMap { points.compactMap($0) }.max().flatMap { $0 > 0 ? $0 : nil }
    }

    /// Places the points by their time: 1 is now, 0 is `span` ago, and less is
    /// further back. A value that is not known interrupts the line.
    static func lines(
        _ points: [StatsPoint], top: Double, value: (StatsPoint) -> Double?
    ) -> [[CGPoint]] {
        guard let now = points.last?.at else { return [] }
        var lines: [[CGPoint]] = [[]]
        for point in points {
            guard let value = value(point) else {
                lines.append([])
                continue
            }
            let height = top > 0 ? min(max(value / top, 0), 1) : 0
            lines[lines.count - 1].append(
                CGPoint(x: 1 - (now - point.at) / StatsModel.span, y: height))
        }
        return lines.filter { $0.count > 1 }
    }
}
