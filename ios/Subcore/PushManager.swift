import Foundation
import UIKit
import UserNotifications

extension Notification.Name {
    static let subcoreDidTapPushNotification = Notification.Name("subcoreDidTapPushNotification")
}

@MainActor
final class PushNotificationManager: ObservableObject {
    static let shared = PushNotificationManager()

    @Published var deviceToken: String?
    @Published var authorizationStatus: UNAuthorizationStatus = .notDetermined
    @Published var registrationError: String?
    @Published var lastSyncedHubURL: String?

    weak var hubClient: HubClient?

    var apnsEnvironment: String {
        #if DEBUG
        return "sandbox"
        #else
        return "production"
        #endif
    }

    func refreshAuthorizationStatus() {
        UNUserNotificationCenter.current().getNotificationSettings { settings in
            Task { @MainActor in
                self.authorizationStatus = settings.authorizationStatus
            }
        }
    }

    func requestPermissionAndRegister() {
        let center = UNUserNotificationCenter.current()
        center.requestAuthorization(options: [.alert, .sound, .badge]) { granted, error in
            Task { @MainActor in
                self.refreshAuthorizationStatus()
                if let error {
                    self.registrationError = error.localizedDescription
                    return
                }
                if granted {
                    self.registrationError = nil
                    UIApplication.shared.registerForRemoteNotifications()
                }
            }
        }
    }

    func handleDeviceToken(_ tokenData: Data) {
        let hex = tokenData.map { String(format: "%02x", $0) }.joined()
        self.deviceToken = hex
        self.registrationError = nil
        Task {
            await syncTokenToHubIfPossible(force: true)
        }
    }

    func handleRegistrationError(_ error: Error) {
        self.registrationError = error.localizedDescription
    }

    func syncTokenToHubIfPossible(force: Bool = false) async {
        guard let token = deviceToken,
              let hub = hubClient,
              let baseURL = hub.normalizedBaseURL?.absoluteString
        else { return }

        if !force && lastSyncedHubURL == baseURL {
            return
        }

        let ok = await hub.registerApnsDeviceToken(
            token,
            environment: apnsEnvironment,
            deviceName: UIDevice.current.name
        )
        if ok {
            self.lastSyncedHubURL = baseURL
        }
    }
}

final class SubcoreAppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        Task { @MainActor in
            PushNotificationManager.shared.requestPermissionAndRegister()
        }
        return true
    }

    func application(
        _ application: UIApplication,
        didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data
    ) {
        Task { @MainActor in
            PushNotificationManager.shared.handleDeviceToken(deviceToken)
        }
    }

    func application(
        _ application: UIApplication,
        didFailToRegisterForRemoteNotificationsWithError error: Error
    ) {
        Task { @MainActor in
            PushNotificationManager.shared.handleRegistrationError(error)
        }
    }

    // Suppress redundant banners for normal chat replies while already active inside the app,
    // but always show proactive pings, test pushes, and any notification when backgrounded/locked.
    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        let kind = notification.request.content.userInfo["subcore_kind"] as? String
        if kind == "chat_reply" && UIApplication.shared.applicationState == .active {
            completionHandler([])
            return
        }
        completionHandler([.banner, .sound, .list])
    }

    // Tapping a notification opens straight to the Chat tab and refreshes the thread.
    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        Task { @MainActor in
            NotificationCenter.default.post(name: .subcoreDidTapPushNotification, object: nil)
        }
        completionHandler()
    }
}
