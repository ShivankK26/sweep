import AppKit
import SweepEngine
import SwiftUI

/// What takes up space in a folder, as a sunburst and a list. Moves things to the
/// Trash only after a confirmation, and only what the engine allows.
struct SpaceLensView: View {
    @Environment(LensModel.self) private var lens
    @State private var isChoosing = false

    var body: some View {
        @Bindable var lens = lens
        Group {
            switch lens.state {
            case .idle:
                ContentUnavailableView {
                    Label("Space Lens", systemImage: Screen.spaceLens.symbol)
                } description: {
                    Text(Screen.spaceLens.plan)
                    Text("Looking changes nothing. Sweep asks before it moves anything.")
                } actions: {
                    Button("Look at Your Home Folder") { lens.start(lens.home) }
                        .buttonStyle(.borderedProminent)
                        .keyboardShortcut(.defaultAction)
                    Button("Choose Another Folder…") { isChoosing = true }
                }
            case .scanning(let progress):
                ScanningView(progress: progress)
            case .finished(let page):
                LensPageView(page: page)
                    .toolbar { ScanMenu(isChoosing: $isChoosing) }
            case .failed(let message):
                ContentUnavailableView {
                    Label("The folder could not be measured", systemImage: "exclamationmark.circle")
                } description: {
                    Text(message.revealingHiddenCharacters)
                } actions: {
                    Button("Try Again") { lens.start(lens.folder) }
                    Button("Choose Another Folder…") { isChoosing = true }
                }
            }
        }
        .fileImporter(isPresented: $isChoosing, allowedContentTypes: [.folder]) { result in
            if case .success(let folder) = result { lens.start(folder) }
        }
        .sheet(item: $lens.request) { request in
            TrashSheet(request: request)
        }
    }
}

private struct ScanningView: View {
    let progress: LensProgress
    @Environment(LensModel.self) private var lens

    var body: some View {
        VStack(spacing: 14) {
            ProgressView()
            Text("Measuring \(lens.folder.lastPathComponent.revealingHiddenCharacters)…")
                .font(.headline)
            Text("\(progress.items.formatted()) files and folders, \(fileSize(progress.allocatedBytes)) so far")
                .monospacedDigit()
                .foregroundStyle(.secondary)
            Button("Cancel") { lens.cancel() }
                .keyboardShortcut(.cancelAction)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

private struct ScanMenu: View {
    @Binding var isChoosing: Bool
    @Environment(LensModel.self) private var lens

    var body: some View {
        Button("Measure Again", systemImage: "arrow.clockwise") { lens.start(lens.folder) }
            .disabled(lens.isWorking)
        Menu("Look at…", systemImage: "folder") {
            Button("Home Folder") { lens.start(lens.home) }
            Button("Startup Disk") { lens.start(URL(filePath: "/")) }
            Button("Other Folder…") { isChoosing = true }
        }
        .disabled(lens.isWorking)
    }
}

private struct LensPageView: View {
    let page: LensPage
    @Environment(LensModel.self) private var lens
    @State private var hovered: Int?

    var body: some View {
        VStack(spacing: 12) {
            HStack {
                Breadcrumb(page: page)
                Spacer()
                if lens.isWorking { ProgressView().controlSize(.small).accessibilityLabel("Working") }
            }
            if let outcome = lens.outcome { OutcomeCard(outcome: outcome) }
            MissingCard(page: page)
            HStack(alignment: .top, spacing: 14) {
                VStack(spacing: 10) {
                    SunburstView(page: page, hovered: $hovered)
                    HoverLine(node: page.node(hovered))
                }
                .padding(14)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .glassCard()
                VStack(spacing: 12) {
                    LensList(page: page, hovered: $hovered)
                        .glassCard()
                    DetailCard()
                }
                .frame(minWidth: 280, idealWidth: 330, maxWidth: 380)
            }
        }
        .padding(16)
        .background(Color.purple.opacity(0.06).gradient)
        // The numbers of nodes mean something else on another page.
        .onChange(of: page.sunburst) { hovered = nil }
    }
}

private struct Breadcrumb: View {
    let page: LensPage
    @Environment(LensModel.self) private var lens

    var body: some View {
        HStack(spacing: 4) {
            Button("Up", systemImage: "chevron.up") { Task { await lens.goUp() } }
                .labelStyle(.iconOnly)
                .keyboardShortcut(.upArrow)
                .disabled(page.trail.count < 2)
                .help("To the folder that this one is in")
            // Shows the end of a trail that is too long.
            ViewThatFits(in: .horizontal) {
                trail
                ScrollView(.horizontal) { trail }
                    .scrollIndicators(.never)
                    .defaultScrollAnchor(.trailing)
            }
        }
        .help(page.root.revealingHiddenCharacters)
    }

    private var trail: some View {
        HStack(spacing: 4) {
            ForEach(Array(page.trail.enumerated()), id: \.element.folder) { index, crumb in
                let name = crumb.name.revealingHiddenCharacters
                if index > 0 {
                    Image(systemName: "chevron.right")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .accessibilityHidden(true)
                }
                if index == page.trail.count - 1 {
                    Text(name).fontWeight(.semibold)
                } else {
                    Button(name) { Task { await lens.show(crumb.folder) } }
                        .buttonStyle(.plain)
                        .foregroundStyle(.secondary)
                }
            }
        }
        .lineLimit(1)
        .fixedSize()
    }
}

private struct OutcomeCard: View {
    let outcome: LensOutcome
    @Environment(LensModel.self) private var lens

    var body: some View {
        Card {
            HStack {
                Label(
                    outcome.message.revealingHiddenCharacters,
                    systemImage: outcome.isGood ? "checkmark.circle.fill" : "exclamationmark.circle"
                )
                .foregroundStyle(outcome.isGood ? .green : .orange)
                Spacer()
                if outcome.moved != nil {
                    Button("Undo") { Task { await lens.undo() } }
                        .disabled(lens.isWorking)
                        .help("Puts it back. Later you can do that in History & Undo.")
                }
                Button("Dismiss", systemImage: "xmark") { lens.dismissOutcome() }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.plain)
                    .help("Dismiss")
            }
        }
        .announced(outcome.message)
    }
}

/// What the sizes do not include. Shows nothing if that is nothing.
private struct MissingCard: View {
    let page: LensPage
    @Environment(AccessModel.self) private var access
    @State private var isExpanded = false

    var body: some View {
        if !page.skippedAreas.isEmpty || !page.gaps.isEmpty {
            Card {
                DisclosureGroup(isExpanded: $isExpanded) {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 4) {
                            ForEach(page.skippedAreas, id: \.self) { area in
                                Text("\(area): needs Full Disk Access")
                            }
                            ForEach(page.gaps.prefix(200), id: \.path) { gap in
                                Text("\(gap.path.revealingHiddenCharacters): \(gap.reason)")
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                            }
                            if page.gaps.count > 200 {
                                Text("… and \(page.gaps.count - 200) more")
                            }
                        }
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.top, 6)
                    }
                    .frame(maxHeight: 120)
                } label: {
                    HStack {
                        Label(title, systemImage: "eye.slash")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                        Spacer()
                        if !page.skippedAreas.isEmpty {
                            if access.status == .granted {
                                Text("Sweep has access now. Measure again to include this.")
                                    .font(.caption)
                            } else {
                                Button("Allow Access…") { access.showOnboarding() }
                                    .controlSize(.small)
                            }
                        }
                    }
                }
            }
        }
    }

    private var title: String {
        let count = page.skippedAreas.count + page.gaps.count
        return localized("\(counted(count, .place)) could not be measured, so the sizes leave them out")
    }
}

private struct SunburstView: View {
    let page: LensPage
    @Binding var hovered: Int?
    @Environment(LensModel.self) private var lens

    var body: some View {
        GeometryReader { geometry in
            let size = min(geometry.size.width, geometry.size.height)
            let marked = [hovered, lens.selection]
            ZStack {
                Canvas { context, _ in draw(in: context, size: size, marked: marked) }
                center.frame(width: size * Sunburst.hole * 0.86)
            }
            .frame(width: size, height: size)
            .contentShape(.circle)
            .onContinuousHover { phase in
                switch phase {
                case .active(let point): hovered = node(at: point, size: size)
                case .ended: hovered = nil
                }
            }
            .onTapGesture { point in
                switch page.sunburst.target(at: point, size: size) {
                case .center: Task { await lens.goUp() }
                case .node(let index): Task { await lens.open(index) }
                case nil: break
                }
            }
            .contextMenu {
                if let node = page.node(hovered) { NodeActions(node: node) }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .frame(minWidth: 240, minHeight: 240)
        .accessibilityElement()
        .accessibilityLabel("Sunburst of \(page.folder.name), \(page.folder.sizeText)")
        .accessibilityValue(page.spokenSummary)
        .accessibilityHint("The list next to it has the same things and works with the keyboard.")
    }

    private func node(at point: CGPoint, size: Double) -> Int? {
        if case .node(let index) = page.sunburst.target(at: point, size: size) { index } else { nil }
    }

    private var center: some View {
        VStack(spacing: 2) {
            Text(page.folder.title)
                .font(.headline)
                .lineLimit(2)
                .minimumScaleFactor(0.7)
            Text(fileSize(page.folder.allocatedBytes))
                .font(.title3)
                .monospacedDigit()
            if page.trail.count > 1 {
                Image(systemName: "chevron.up").font(.caption).foregroundStyle(.secondary)
            }
        }
        .multilineTextAlignment(.center)
        .allowsHitTesting(false)
    }

    private func draw(in context: GraphicsContext, size: Double, marked: [Int?]) {
        let middle = CGPoint(x: size / 2, y: size / 2)
        for arc in page.sunburst.arcs {
            let (inner, outer) = Sunburst.radii(ring: arc.ring, radius: size / 2)
            let from = Angle.degrees(arc.start * 360 - 90)
            let to = Angle.degrees(arc.end * 360 - 90)
            var path = Path()
            path.addArc(center: middle, radius: outer - 1, startAngle: from, endAngle: to, clockwise: false)
            path.addArc(center: middle, radius: inner, startAngle: to, endAngle: from, clockwise: true)
            path.closeSubpath()
            let node = page.nodes[arc.id]
            let isMarked = marked.contains(arc.id)
            context.fill(path, with: .color(node.color(of: arc).opacity(isMarked ? 1 : 0.8)))
            context.stroke(
                path, with: .color(isMarked ? .white : .black.opacity(0.45)),
                lineWidth: isMarked ? 1.5 : 0.75)
        }
    }
}

extension LensNode {
    /// The same for a thing and everything in it, darker further out. Gray is what is
    /// folded together.
    fileprivate func color(of arc: SunburstArc) -> Color {
        if kind == .other { return Color(white: 0.42 - 0.05 * Double(arc.ring)) }
        return LensColor.of(group: arc.group, ring: arc.ring)
    }
}

private enum LensColor {
    private static let hues = [0.60, 0.78, 0.92, 0.04, 0.11, 0.35, 0.47, 0.54]

    static func of(group: Int, ring: Int) -> Color {
        Color(
            hue: hues[group % hues.count], saturation: 0.72 - 0.07 * Double(ring),
            brightness: 0.98 - 0.11 * Double(ring - 1))
    }
}

/// Always there, so that nothing jumps when the pointer moves.
private struct HoverLine: View {
    let node: LensNode?

    var body: some View {
        VStack(spacing: 1) {
            if let node {
                Text("\(node.title)  \(node.sizeText)").monospacedDigit().lineLimit(1)
                Text(node.keptBecause.map { _ in localized("Stays on your Mac") } ?? node.summary)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            } else {
                Text("Click a folder to look into it")
                Text("Click the middle to go back up").font(.caption)
            }
        }
        .foregroundStyle(node == nil ? .secondary : .primary)
        .truncationMode(.middle)
        .frame(height: 34)
        .accessibilityHidden(true)
    }
}

private struct LensList: View {
    let page: LensPage
    @Binding var hovered: Int?
    @Environment(LensModel.self) private var lens
    @FocusState private var isFocused: Bool

    var body: some View {
        @Bindable var lens = lens
        List(selection: $lens.selection) {
            ForEach(page.direct, id: \.self) { index in
                LensRow(node: page.nodes[index], whole: page.folder, color: color(index))
                    .listRowBackground(hovered == index ? Color.white.opacity(0.08) : nil)
                    .onHover { isInside in
                        if isInside {
                            hovered = index
                        } else if hovered == index {
                            hovered = nil
                        }
                    }
            }
            if page.direct.isEmpty {
                Text(page.folder.unmeasured == nil ? localized("This folder is empty") : page.folder.summary)
                    .foregroundStyle(.secondary)
            }
        }
        .scrollContentBackground(.hidden)
        .contextMenu(forSelectionType: Int.self) { indices in
            if let node = page.node(indices.first) { NodeActions(node: node) }
        } primaryAction: { indices in
            if let index = indices.first { Task { await lens.open(index) } }
        }
        .focused($isFocused)
        .onAppear { isFocused = true }
    }

    private func color(_ index: Int) -> Color {
        let arc = page.sunburst.arcs.first { $0.id == index }
        return arc.map(page.nodes[index].color(of:)) ?? .gray
    }
}

private struct LensRow: View {
    let node: LensNode
    let whole: LensNode
    let color: Color

    private var share: Double {
        guard whole.allocatedBytes > 0 else { return 0 }
        return min(Double(node.allocatedBytes) / Double(whole.allocatedBytes), 1)
    }

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: node.symbol)
                .foregroundStyle(color)
                .frame(width: 20)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Text(node.title).lineLimit(1).truncationMode(.middle)
                    Spacer()
                    if node.kind != .other, let why = node.keptBecause {
                        Image(systemName: "lock.fill")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                            .help("Stays: \(why.revealingHiddenCharacters)")
                            .accessibilityLabel("Stays")
                    }
                    Text(node.sizeText).monospacedDigit().foregroundStyle(.secondary)
                        .accessibilityLabel("\(node.sizeText), \(share.formatted(.percent.precision(.fractionLength(0))))")
                }
                GeometryReader { geometry in
                    Capsule().fill(.quaternary)
                    Capsule().fill(color).frame(width: max(geometry.size.width * share, 2))
                }
                .frame(height: 3)
                .accessibilityHidden(true)
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
    }
}

/// For context menus. The engine checks again before anything moves.
private struct NodeActions: View {
    let node: LensNode
    @Environment(LensModel.self) private var lens

    var body: some View {
        if let id = node.id, node.kind == .folder, node.items > 0 {
            Button("Look Into It") { Task { await lens.show(id.folder) } }
        }
        if let path = node.path {
            Button("Reveal in Finder") { revealInFinder(path) }
        }
        if node.kind != .other {
            Divider()
            Button("Move to Trash…") { Task { await lens.askToTrash(node) } }
                .disabled(!node.canBeTrashed || lens.isWorking)
        }
    }
}

private func revealInFinder(_ path: String) {
    NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: path)])
}

/// The selected thing and what can be done with it.
private struct DetailCard: View {
    @Environment(LensModel.self) private var lens

    var body: some View {
        Card {
            if let node = lens.selected, node.kind != .other {
                HStack(alignment: .firstTextBaseline) {
                    PathLabel(path: node.path ?? node.name)
                    Spacer()
                    VStack(alignment: .trailing, spacing: 2) {
                        Text(node.sizeText).monospacedDigit()
                        Text(node.summary).font(.caption).foregroundStyle(.secondary)
                    }
                }
                if let why = node.keptBecause {
                    Label("Stays: \(why.revealingHiddenCharacters)", systemImage: "lock.fill")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                HStack {
                    if let path = node.path {
                        Button("Reveal in Finder") { revealInFinder(path) }
                    }
                    Spacer()
                    Button("Move to Trash…", role: .destructive) {
                        Task { await lens.askToTrash(node) }
                    }
                    .keyboardShortcut(.delete)
                    .disabled(!node.canBeTrashed || lens.isWorking)
                }
            } else {
                Text("Select something to see where it is and what you can do with it.")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
        }
    }
}

private struct TrashSheet: View {
    let request: LensRequest
    @Environment(LensModel.self) private var lens
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Move “\(request.name.revealingHiddenCharacters)” to the Trash?")
                .font(.title3.bold())
                .fixedSize(horizontal: false, vertical: true)
            PathLabel(path: request.path)
            Text(size).fixedSize(horizontal: false, vertical: true)
            Text(
                "Sweep does not know what this is for, so make sure that you do not need it. You can put it back in History & Undo until you empty the Trash."
            )
            .font(.subheadline)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                // Not the default button: Return must not be enough.
                Button("Move to Trash", role: .destructive) {
                    Task { await lens.trash(request) }
                }
            }
        }
        .padding(20)
        .frame(width: 460)
    }

    private var size: String {
        let files = counted(Int(request.files), .file)
        let all = "\(files), \(fileSize(request.allocatedBytes)). "
        if request.reclaimableBytes < request.allocatedBytes {
            return all
                + localized("Only \(fileSize(request.reclaimableBytes)) return once you empty the Trash, because other files use the same data.")
        }
        return all + localized("The space returns once you empty the Trash, not before.")
    }
}
