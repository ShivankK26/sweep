import AppKit
import SweepEngine
import SwiftUI

/// What apps and extensions may do, and traces that can be tidied up.
struct PrivacyView: View {
    private enum Part: Hashable {
        case permissions, extensions, traces
    }

    @Environment(PrivacyModel.self) private var privacy
    @State private var part = Part.permissions

    var body: some View {
        @Bindable var privacy = privacy
        VStack(spacing: 0) {
            Picker("Show", selection: $part) {
                Text("App Permissions").tag(Part.permissions)
                Text("Browser Extensions").tag(Part.extensions)
                Text("Tidying").tag(Part.traces)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(12)
            Group {
                switch part {
                case .permissions: PermissionsView()
                case .extensions: ExtensionsView()
                case .traces: TracesView()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(Color.purple.opacity(0.06).gradient)
        .sheet(item: $privacy.request) { request in
            RemoveTraceSheet(request: request)
        }
    }
}

/// Cards below each other, with the part of a report that is missing at the end.
private struct CardList<Content: View>: View {
    let gaps: [AuditGap]
    @ViewBuilder let content: Content

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                content
                if !gaps.isEmpty {
                    Card {
                        Label("Not checked completely", systemImage: "eye.slash").font(.headline).accessibilityAddTraits(.isHeader)
                        ForEach(gaps, id: \.what) { TitleAndDetail(title: $0.what, detail: $0.problem) }
                    }
                }
            }
            .padding(16)
        }
    }
}

private struct PermissionsView: View {
    @Environment(PrivacyModel.self) private var privacy
    @Environment(AccessModel.self) private var access

    var body: some View {
        Group {
            switch privacy.permissions {
            case .loading:
                ProgressView("Reading permissions…")
            case .failed(let message):
                FailureView(message: message) { await privacy.refreshPermissions() }
            case .ready(let list) where list.isUnknown:
                ContentUnavailableView {
                    Label("macOS keeps this list private", systemImage: "lock.shield")
                } description: {
                    Text("Sweep needs Full Disk Access to see which apps may use the camera, the microphone or the screen. It only reads the list.")
                } actions: {
                    Button("Allow Access…") { access.showOnboarding() }
                        .buttonStyle(.borderedProminent)
                    Button("Open System Settings") { open(settings: list.permissions.first) }
                }
            case .ready(let list):
                CardList(gaps: list.gaps) {
                    ForEach(list.permissions, id: \.name) { PermissionCard(permission: $0) }
                    Text("Sweep changes no permission. macOS lets only you do that, in System Settings.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
        }
        // Also when Full Disk Access was allowed in the meantime.
        .task(id: access.status) { await privacy.refreshPermissions() }
    }
}

@MainActor
private func open(settings permission: AppPermission?) {
    if let url = permission.flatMap({ URL(string: $0.settingsUrl) }) {
        NSWorkspace.shared.open(url)
    }
}

private struct PermissionCard: View {
    let permission: AppPermission

    var body: some View {
        Card {
            HStack(spacing: 12) {
                Image(systemName: permission.symbol)
                    .font(.title2)
                    .foregroundStyle(.purple)
                    .frame(width: 28)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(permission.name).font(.title3.bold()).accessibilityAddTraits(.isHeader)
                    Text(permission.meaning).font(.subheadline).foregroundStyle(.secondary)
                }
                Spacer()
                Button("Open System Settings") { open(settings: permission) }
                    .accessibilityLabel("Open System Settings for \(permission.name)")
            }
            if permission.clients.isEmpty {
                Text("No app asked for it.").foregroundStyle(.secondary)
            }
            ForEach(permission.allowed, id: \.id) { client in
                Divider()
                ClientRow(client: client)
            }
            if !permission.others.isEmpty {
                Divider()
                DisclosureGroup("Not allowed (\(permission.others.count))") {
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(permission.others, id: \.id, content: ClientRow.init)
                    }
                    .padding(.top, 8)
                }
                .foregroundStyle(.secondary)
            }
        }
    }
}

private struct ClientRow: View {
    let client: PermissionClient

    var body: some View {
        HStack(spacing: 10) {
            if let path = client.path, !client.isGone {
                AppIcon(path: path, side: 24)
            } else {
                Image(systemName: "questionmark.app")
                    .frame(width: 24)
                    .foregroundStyle(.secondary)
                    .accessibilityHidden(true)
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(client.name.revealingHiddenCharacters).lineLimit(1).truncationMode(.middle)
                if client.name != client.id {
                    Text(client.id.revealingHiddenCharacters)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
            Spacer()
            if client.isGone { Badge(localized("File is gone"), color: .orange) }
            if client.madeByApple { Badge("Apple", color: .gray) }  // not localized: a name
            if client.decision == .limited { Badge(localized("Partly"), color: .yellow) }
            if let changed = client.changedUnixMs {
                Text(timeAgo(changed)).font(.caption).foregroundStyle(.secondary)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

extension AppPermission {
    fileprivate var symbol: String {
        if settingsUrl.hasSuffix("Camera") { return "camera" }  // not localized: an address
        if settingsUrl.hasSuffix("Microphone") { return "mic" }  // not localized: an address
        if settingsUrl.hasSuffix("ScreenCapture") { return "rectangle.dashed.badge.record" }  // not localized: an address
        if settingsUrl.hasSuffix("Accessibility") { return "accessibility" }  // not localized: an address
        if settingsUrl.hasSuffix("ListenEvent") { return "keyboard" }  // not localized: an address
        return "externaldrive"
    }
}

/// Asks once, and explains what Sweep would read.
private struct ConsentCard: View {
    let purpose: String
    @Environment(PrivacyModel.self) private var privacy

    var body: some View {
        ContentUnavailableView {
            Label("Not checked", systemImage: "hand.raised")
        } description: {
            Text(purpose)
            Text("Your profiles also hold history, cookies and passwords. Sweep looks at the size of those at most, never at what is in them. It keeps nothing and sends nothing anywhere.")
        } actions: {
            Button("Let Sweep Read Browser Profiles") {
                Task { await privacy.letReadProfiles(true) }
            }
            .buttonStyle(.borderedProminent)
            .keyboardShortcut(.defaultAction)
        }
    }
}

private struct ExtensionsView: View {
    @Environment(PrivacyModel.self) private var privacy

    var body: some View {
        Group {
            if !privacy.mayReadProfiles {
                ConsentCard(
                    purpose:
                        localized("Extensions are in the profiles of your browsers. To list them with their permissions, Sweep has to read these.")
                )
            } else {
                switch privacy.extensions {
                case .loading:
                    ProgressView("Looking for extensions…")
                case .failed(let message):
                    FailureView(message: message) { await privacy.refreshExtensions() }
                case .ready(let list):
                    CardList(gaps: list.gaps) {
                        if list.profiles.isEmpty {
                            Text("No browser on this Mac has extensions.").foregroundStyle(.secondary)
                        }
                        ForEach(list.profiles, id: \.title) { ProfileCard(profile: $0) }
                        RevokeRow()
                    }
                }
            }
        }
        .task { await privacy.refreshExtensions() }
    }
}

private struct RevokeRow: View {
    @Environment(PrivacyModel.self) private var privacy

    var body: some View {
        HStack {
            Text("You let Sweep read browser profiles. The security audit lists extensions too.")
                .font(.caption)
                .foregroundStyle(.secondary)
            Spacer()
            Button("Stop Reading Profiles") { Task { await privacy.letReadProfiles(false) } }
        }
    }
}

private struct ProfileCard: View {
    let profile: BrowserProfile

    var body: some View {
        Card {
            HStack(spacing: 12) {
                if let app = NSWorkspace.shared.urlForApplication(
                    withBundleIdentifier: profile.browserId)
                {
                    AppIcon(path: app.path(percentEncoded: false), side: 28)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(profile.title.revealingHiddenCharacters).font(.title3.bold()).accessibilityAddTraits(.isHeader)
                    Text(profile.hint).font(.subheadline).foregroundStyle(.secondary)
                }
                Spacer()
                Text(counted(profile.extensions.count, .browserExtension)).foregroundStyle(.secondary)
            }
            ForEach(profile.extensions, id: \.id) { item in
                Divider()
                ExtensionRow(item: item, browserID: profile.browserId)
            }
        }
    }
}

private struct ExtensionRow: View {
    let item: BrowserExtension
    let browserID: String

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                Image(systemName: item.needsALook ? "eye.fill" : "puzzlepiece.extension")
                    .foregroundStyle(item.needsALook ? .yellow : .secondary)
                    .frame(width: 24)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 1) {
                    Text(item.name.revealingHiddenCharacters).lineLimit(1)
                    Text("\(item.stateText) · \(item.version ?? "?") · \(item.origin)")
                        .font(.caption)
                        .foregroundStyle(item.needsALook ? .yellow : .secondary)
                }
                .help(item.id.revealingHiddenCharacters)
                Spacer()
                Text(item.sizeText).monospacedDigit().foregroundStyle(.secondary)
                Button("Open Browser") { openBrowser() }
                    .accessibilityLabel("Open the browser of \(item.name.revealingHiddenCharacters)")
                    .help("Shows its page, if the browser allows that. Only the browser can remove it.")
                if let path = item.path {
                    Button("Reveal in Finder", systemImage: "folder") {
                        NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: path)])
                    }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    .help("Reveal in Finder")
                    .accessibilityLabel("Reveal \(item.name.revealingHiddenCharacters) in Finder")
                }
            }
            VStack(alignment: .leading, spacing: 2) {
                if item.managed {
                    Text("A policy manages it, so the browser does not let you remove it.")
                        .foregroundStyle(.yellow)
                }
                ForEach(item.access, id: \.self) { Text("• \($0)") }
                if item.access.isEmpty { Text("No powerful permissions") }
            }
            .font(.caption)
            .foregroundStyle(.secondary)
            .padding(.leading, 34)
            .help(item.permissions.joined(separator: ", ").revealingHiddenCharacters)
        }
        .opacity(item.enabled == false ? Faded.opacity : 1)
    }

    private func openBrowser() {
        let workspace = NSWorkspace.shared
        guard let app = workspace.urlForApplication(withBundleIdentifier: browserID) else { return }
        let settings = NSWorkspace.OpenConfiguration()
        if let page = item.page.flatMap(URL.init(string:)) {
            workspace.open([page], withApplicationAt: app, configuration: settings)
        } else {
            workspace.openApplication(at: app, configuration: settings)
        }
    }
}

private struct TracesView: View {
    @Environment(PrivacyModel.self) private var privacy

    var body: some View {
        Group {
            switch privacy.traces {
            case .loading:
                ProgressView("Looking for traces…")
            case .failed(let message):
                FailureView(message: message) { await privacy.refreshTraces() }
            case .ready(let list):
                CardList(gaps: []) {
                    if let outcome = privacy.outcome {
                        ActionOutcomeCard(
                            outcome: outcome, isBusy: privacy.isWorking,
                            undo: { await privacy.undo() }, dismiss: privacy.dismissOutcome)
                    }
                    Label(
                        "This is tidying, not protection: apps and websites keep records of their own. It is your data, so Sweep selects nothing and moves one thing at a time.",
                        systemImage: "info.circle"
                    )
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    if list.traces.isEmpty {
                        Text("Sweep found no traces.").foregroundStyle(.secondary)
                    }
                    ForEach(list.traces, id: \.id) { TraceCard(trace: $0) }
                    if !list.browsersChecked {
                        Card {
                            HStack {
                                TitleAndDetail(
                                    title: localized("Browser history and cookies"),
                                    detail: localized("Not checked. Sweep looks at their size only if you let it read browser profiles."))
                                Spacer()
                                Button("Allow") { Task { await privacy.letReadProfiles(true) } }
                                    .accessibilityLabel("Let Sweep read browser profiles")
                            }
                        }
                    }
                }
            }
        }
        .task { await privacy.refreshTraces() }
    }
}

private struct TraceCard: View {
    let trace: PrivacyTrace
    @Environment(PrivacyModel.self) private var privacy

    var body: some View {
        Card {
            HStack(spacing: 12) {
                Image(systemName: trace.kind.symbol)
                    .font(.title2)
                    .foregroundStyle(.purple)
                    .frame(width: 28)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text("\(trace.title) (\(trace.name))".revealingHiddenCharacters).font(.headline).accessibilityAddTraits(.isHeader)
                    Text((trace.path as NSString).abbreviatingWithTildeInPath.revealingHiddenCharacters)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .help(trace.path.revealingHiddenCharacters)
                }
                Spacer()
                VStack(alignment: .trailing, spacing: 1) {
                    Text(trace.sizeText).monospacedDigit()
                    if let contents = trace.contents {
                        Text(contents).font(.caption).foregroundStyle(.secondary)
                    }
                }
                if trace.canBeRemoved {
                    Button("Move to Trash…") { Task { await privacy.askToRemove(trace) } }
                        .disabled(privacy.isWorking)
                }
            }
            Text(trace.explanation).font(.subheadline).fixedSize(horizontal: false, vertical: true)
            if let problem = trace.problem {
                Label(problem.revealingHiddenCharacters, systemImage: "eye.slash")
                    .font(.caption)
                    .foregroundStyle(.orange)
            }
            if let why = trace.keptBecause {
                Label("Stays: \(why).", systemImage: "lock").font(.caption).foregroundStyle(.secondary)
            }
            if let instead = trace.instead {
                Text(instead).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
            }
        }
    }
}

private struct RemoveTraceSheet: View {
    let request: TraceRequest
    @Environment(PrivacyModel.self) private var privacy
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Move the \(request.trace.title.lowercased()) of \(request.trace.name) to the Trash?")
                .font(.title3.bold())
                .accessibilityAddTraits(.isHeader)
            HStack {
                PathLabel(path: request.trace.path)
                Spacer()
                Text(fileSize(request.bytes)).monospacedDigit().foregroundStyle(.secondary)
            }
            .padding(10)
            .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 10))
            Text(request.trace.explanation)
            if let warning = request.trace.warning {
                Label(warning, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
            }
            Text("It is gone for good only when you empty the Trash. Until then you can put it back in History & Undo.")
                .font(.subheadline)
                .foregroundStyle(.secondary)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                // Return does not confirm it: this is personal data.
                Button("Move to Trash") { Task { await privacy.remove(request) } }
                    .buttonStyle(.borderedProminent)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(20)
        .frame(width: 480)
    }
}
