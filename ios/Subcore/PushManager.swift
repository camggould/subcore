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
        // Inspect the embedded provisioning profile first so Release builds signed with an
        // Apple Development profile still report "sandbox" accurately (avoiding 403 BadEnvironmentKeyInToken).
        if let path = Bundle.main.path(forResource: "embedded", ofType: "mobileprovision"),
           let data = try? Data(contentsOf: URL(fileURLWithPath: path)),
           let raw = String(data: data, encoding: .isoLatin1),
           let keyRange = raw.range(of: "<key>aps-environment</key>") {
            let tail = raw[keyRange.upperBound...].prefix(120)
            if tail.contains("<string>development</string>") {
                return "sandbox"
            }
            if tail.contains("<string>production</string>") {
                return "production"
            }
        }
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
        registerNotificationCategories(center: center)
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

    func registerNotificationCategories(center: UNUserNotificationCenter = .current()) {
        let playNow = UNNotificationAction(
            identifier: "MUSIC_PLAY_NOW",
            title: "Play Now",
            options: [.foreground]
        )
        let queueNext = UNNotificationAction(
            identifier: "MUSIC_QUEUE_NEXT",
            title: "Queue Next",
            options: []
        )
        let pass = UNNotificationAction(
            identifier: "MUSIC_PASS",
            title: "Nah",
            options: [.destructive]
        )
        let musicCategory = UNNotificationCategory(
            identifier: "SUBCORE_MUSIC_HIJACK",
            actions: [playNow, queueNext, pass],
            intentIdentifiers: [],
            options: []
        )
        center.setNotificationCategories([musicCategory])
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

    // Handle silent background APNs pushes (music Now Playing polls + live aux takeovers)
    func application(
        _ application: UIApplication,
        didReceiveRemoteNotification userInfo: [AnyHashable: Any],
        fetchCompletionHandler completionHandler: @escaping (UIBackgroundFetchResult) -> Void
    ) {
        let kind = userInfo["subcore_kind"] as? String
        if kind == "music_poll" {
            Task { @MainActor in
                await MusicController.shared.syncNowPlayingToHub()
                completionHandler(.newData)
            }
            return
        }
        if kind == "playlist_sync",
           let trackIds = userInfo["track_ids"] as? [String],
           !trackIds.isEmpty {
            let playlistName = userInfo["playlist_name"] as? String ?? "Subcore Rotation"
            Task { @MainActor in
                let synced = await MusicController.shared.syncAgentPlaylist(
                    name: playlistName,
                    description: nil,
                    trackIds: trackIds
                )
                if !synced.isEmpty, let hub = MusicController.shared.hubClient {
                    await hub.markPlaylistSynced(synced)
                }
                completionHandler(synced.isEmpty ? .noData : .newData)
            }
            return
        }
        if kind == "music_hijack",
           let trackId = userInfo["track_id"] as? String {
            let title = userInfo["track_title"] as? String ?? "Track"
            let artist = userInfo["track_artist"] as? String ?? ""
            let reqMode = userInfo["requested_mode"] as? String ?? "queue_next"
            Task { @MainActor in
                MusicController.shared.handleTakeover(
                    trackId: trackId,
                    title: title,
                    artist: artist,
                    requestedMode: reqMode,
                    fromUserTap: false
                )
                completionHandler(.newData)
            }
            return
        }
        completionHandler(.noData)
    }

    // Suppress redundant banners for normal chat replies while already active inside the app,
    // but always show proactive pings, test pushes, and any notification when backgrounded/locked.
    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        let userInfo = notification.request.content.userInfo
        let kind = userInfo["subcore_kind"] as? String
        if kind == "chat_reply" && UIApplication.shared.applicationState == .active {
            completionHandler([])
            return
        }
        completionHandler([.banner, .sound, .list])
    }

    // Tapping a notification opens straight to Chat, or executes Apple Music lock-screen actions.
    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let userInfo = response.notification.request.content.userInfo
        let actionId = response.actionIdentifier

        if actionId == "MUSIC_PLAY_NOW" || actionId == "MUSIC_QUEUE_NEXT",
           let trackId = userInfo["track_id"] as? String {
            let title = userInfo["track_title"] as? String ?? "Track"
            let artist = userInfo["track_artist"] as? String ?? ""
            let mode = actionId == "MUSIC_PLAY_NOW" ? "play_now" : "queue_next"
            Task { @MainActor in
                MusicController.shared.handleTakeover(
                    trackId: trackId,
                    title: title,
                    artist: artist,
                    requestedMode: mode,
                    fromUserTap: true
                )
            }
            completionHandler()
            return
        }

        if actionId == "MUSIC_PASS" {
            completionHandler()
            return
        }

        var routeInfo: [String: String] = [:]
        if let agentId = userInfo["agent_id"] as? String, !agentId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            routeInfo["agent_id"] = agentId
        }
        if let roomId = userInfo["room_id"] as? String, !roomId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            routeInfo["room_id"] = roomId
        }
        Task { @MainActor in
            NotificationCenter.default.post(
                name: .subcoreDidTapPushNotification,
                object: nil,
                userInfo: routeInfo.isEmpty ? nil : routeInfo
            )
        }
        completionHandler()
    }
}
