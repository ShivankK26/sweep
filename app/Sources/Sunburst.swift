import Foundation
import SweepEngine

/// One piece of a sunburst. The angles are parts of the full circle, 0 to 1,
/// clockwise from the top.
struct SunburstArc: Equatable, Identifiable {
    /// The index of the node.
    let id: Int
    /// 1 is the innermost.
    let ring: Int
    let start: Double
    let end: Double
    /// The piece of the innermost ring that this one is in, counted from the largest.
    /// Decides the color.
    let group: Int
}

/// Turns nodes into rings, and points back into nodes.
struct Sunburst: Equatable {
    static let rings = 4
    /// The part of the radius that the middle takes up.
    static let hole = 0.3

    let arcs: [SunburstArc]

    enum Target: Equatable {
        /// The folder itself.
        case center
        case node(Int)
    }

    /// `nodes` start with the folder, and every node comes after the one it is in.
    init(_ nodes: [LensNode]) {
        // Files can have grown since the folders were measured. Then the parts are
        // larger than the whole, and must not go around more than once.
        var insides = [Double](repeating: 0, count: nodes.count)
        for node in nodes {
            if let parent = node.parent { insides[Int(parent)] += Double(node.allocatedBytes) }
        }
        var placed: [Int: SunburstArc] = [:]
        // Where the next piece of a node starts.
        var next: [Int: Double] = [:]
        var groups = 0
        var arcs: [SunburstArc] = []
        for (index, node) in nodes.enumerated() {
            guard let parent = node.parent.map(Int.init) else {
                next[index] = 0
                continue
            }
            let around = placed[parent]
            guard let start = next[parent] else { continue }
            let whole = max(Double(nodes[parent].allocatedBytes), insides[parent])
            let width = (around?.end ?? 1) - (around?.start ?? 0)
            let share = whole > 0 ? Double(node.allocatedBytes) / whole : 0
            let ring = (around?.ring ?? 0) + 1
            guard share > 0, ring <= Self.rings else { continue }
            if around == nil { groups += 1 }
            let arc = SunburstArc(
                id: index, ring: ring, start: start, end: min(start + width * share, 1),
                group: around?.group ?? groups - 1)
            next[parent] = arc.end
            next[index] = arc.start
            placed[index] = arc
            arcs.append(arc)
        }
        self.arcs = arcs
    }

    /// The inner and outer radius of a ring.
    static func radii(ring: Int, radius: Double) -> (inner: Double, outer: Double) {
        let width = radius * (1 - hole) / Double(rings)
        let inner = radius * hole + Double(ring - 1) * width
        return (inner, inner + width)
    }

    /// What is at a point, in a square of this size.
    func target(at point: CGPoint, size: Double) -> Target? {
        let (x, y) = (point.x - size / 2, point.y - size / 2)
        let distance = (x * x + y * y).squareRoot() / (size / 2)
        guard distance <= 1 else { return nil }
        guard distance >= Self.hole else { return .center }
        let ring = Int((distance - Self.hole) / (1 - Self.hole) * Double(Self.rings)) + 1
        // From the top, clockwise. The y axis points down.
        let turn = atan2(x, -y) / (2 * .pi)
        let angle = turn < 0 ? turn + 1 : turn
        let arc = arcs.first { $0.ring == ring && $0.start <= angle && angle < $0.end }
        return arc.map { .node($0.id) }
    }
}
