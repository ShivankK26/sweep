import SweepEngine
import SwiftUI

/// Explains Full Disk Access before the user is asked to allow it. Sweep cannot
/// allow it itself, only open the right page of System Settings.
struct AccessOnboardingView: View {
    @Environment(AccessModel.self) private var access
    @Environment(\.openURL) private var openURL

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(spacing: 14) {
                    header
                    HStack(alignment: .top, spacing: 14) {
                        why
                        never
                    }
                    .fixedSize(horizontal: false, vertical: true)
                    steps
                }
                .frame(maxWidth: 760)
                .padding(20)
                .frame(maxWidth: .infinity)
            }
            Divider()
            buttons
        }
        .background(Color.accentColor.opacity(0.06).gradient)
    }

    private var header: some View {
        VStack(spacing: 6) {
            Image(systemName: "lock.shield")
                .font(.system(size: 40))
                .foregroundStyle(.tint)
                .accessibilityHidden(true)
            Text("Let Sweep see the whole picture").font(.title.bold()).accessibilityAddTraits(.isHeader)
            Text(
                "macOS hides parts of your disk from every app until you allow Full Disk Access."
            )
            .foregroundStyle(.secondary)
        }
        .multilineTextAlignment(.center)
    }

    private var why: some View {
        card {
            Text("Why Sweep asks").font(.headline).accessibilityAddTraits(.isHeader)
            Text("To measure what takes up space, Sweep has to look at it. Without access it skips:")
            Text(protectedAreaNames().joined(separator: ", ") + ".")
                .foregroundStyle(.secondary)
            Text("Looking changes nothing, and nothing leaves your Mac.")
        }
    }

    private var never: some View {
        card {
            Text("What Sweep never touches").font(.headline).accessibilityAddTraits(.isHeader)
            ForEach(NeverTouched.places, id: \.text) { place in
                Label {
                    Text(place.text)
                } icon: {
                    // The same width for all, so that the texts line up.
                    Image(systemName: place.symbol).frame(width: 20)
                }
            }
            Text("This is built in. Full Disk Access does not change it.")
                .foregroundStyle(.secondary)
        }
    }

    private var steps: some View {
        card {
            Text("How to allow it").font(.headline).accessibilityAddTraits(.isHeader)
            Text("1. Open System Settings with the button below.")
            Text("2. Turn on Sweep in the list. If it is missing, add it with the + button.")
            Text("3. Come back. Sweep checks again by itself. macOS may want to reopen it first.")
        }
    }

    private var buttons: some View {
        HStack {
            Label(statusText, systemImage: "circle.dashed")
                .foregroundStyle(.secondary)
            Spacer()
            Button("Continue in Partial Mode") { access.continueInPartialMode() }
                .keyboardShortcut(.cancelAction)
                .help("Sweep works, but skips what macOS hides and tells you so")
            Button("Open System Settings") { openURL(AccessModel.settingsURL) }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
        }
        .padding(14)
    }

    private var statusText: String {
        access.status == .unknown ? localized("Sweep cannot tell whether it has access") : localized("Not allowed yet")
    }

    private func card(@ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 8, content: content)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .padding(14)
            .glassCard()
    }
}

/// Stays in the main window for as long as Sweep may not see everything.
struct PartialModeBanner: View {
    @Environment(AccessModel.self) private var access

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "eye.slash")
                .foregroundStyle(.yellow)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.headline)
                Text(detail).font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            Button("Fix…") { access.showOnboarding() }
                .help("Shows how to allow Full Disk Access")
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .glassCard()
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
    }

    private var title: String {
        access.status == .unknown ? localized("Access unknown") : localized("Partial mode")
    }

    private var detail: String {
        access.status == .unknown
            ? localized("macOS did not say whether Sweep may look everywhere. Results may be incomplete.")
            : localized("Sweep has no Full Disk Access, so it skips some places.")
    }
}
