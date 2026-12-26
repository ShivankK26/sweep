import AppKit
import Observation
import UserNotifications

/// Takes the user from a notification to the screen that it is about.
@MainActor
@Observable
final class NotificationClicks: NSObject, UNUserNotificationCenterDelegate {
    static let shared = NotificationClicks()

    /// Where to go. The main window takes it as soon as it is there.
    var target: Screen?
    /// Opens the main window again after the user closed it. Set by the window.
    @ObservationIgnored var openMainWindow: (() -> Void)?

    private func show(_ screen: Screen) {
        target = screen
        openMainWindow?()
        NSApp.activate(ignoringOtherApps: true)
    }

    // macOS does not say on which thread it calls these.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let name = response.notification.request.content.userInfo[Notifier.screenKey] as? String
        if let screen = name.flatMap(Screen.init(rawValue:)) {
            Task { @MainActor in Self.shared.show(screen) }
        }
        completionHandler()
    }

    /// Also shows it while Sweep is in front: the user may be on another screen.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler completionHandler:
            @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.banner, .list])
    }
}
