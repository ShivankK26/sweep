import AppKit
import SwiftUI

extension View {
    /// Says whether the window with this view can be seen. `onAppear` is not enough:
    /// a panel of the menu bar keeps its views when it closes, and so does a window
    /// that is minimized or covered.
    func onVisibilityChange(_ action: @escaping @MainActor (Bool) -> Void) -> some View {
        background(VisibilityReader(action: action))
    }
}

private struct VisibilityReader: NSViewRepresentable {
    let action: @MainActor (Bool) -> Void

    func makeNSView(context: Context) -> Reader {
        let view = Reader()
        view.action = action
        return view
    }

    func updateNSView(_ view: Reader, context: Context) {
        view.action = action
    }

    static func dismantleNSView(_ view: Reader, coordinator: ()) {
        view.report(false)
    }

    final class Reader: NSView {
        var action: (@MainActor (Bool) -> Void)?
        private var isSeen = false

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            let center = NotificationCenter.default
            let name = NSWindow.didChangeOcclusionStateNotification
            center.removeObserver(self, name: name, object: nil)
            if let window {
                center.addObserver(self, selector: #selector(look), name: name, object: window)
            }
            look()
        }

        @objc private func look() {
            report(window?.occlusionState.contains(.visible) ?? false)
        }

        func report(_ isSeen: Bool) {
            guard isSeen != self.isSeen else { return }
            self.isSeen = isSeen
            action?(isSeen)
        }
    }
}
