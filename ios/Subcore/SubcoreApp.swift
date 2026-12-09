import SwiftUI

@main
struct SubcoreApp: App {
    @UIApplicationDelegateAdaptor(SubcoreAppDelegate.self) var appDelegate
    @StateObject private var hub = HubClient()

    var body: some Scene {
        WindowGroup {
            RootTabView()
                .environmentObject(hub)
                .preferredColorScheme(.dark)
                .tint(SubcoreTheme.accent)
                .onAppear {
                    PushNotificationManager.shared.hubClient = hub
                    MusicController.shared.hubClient = hub
                    MusicController.shared.startObservingIfAuthorized()
                }
        }
    }
}

struct RootTabView: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.scenePhase) private var scenePhase
    @State private var selectedTab = 0

    var body: some View {
        ZStack(alignment: .top) {
            TabView(selection: $selectedTab) {
                ChatView(onOpenSettings: { selectedTab = 3 })
                    .tabItem {
                        Label("Chat", systemImage: "bubble.left.and.bubble.right.fill")
                    }
                    .tag(0)

                VibeView()
                    .tabItem {
                        Label("Vibe", systemImage: "waveform.path.ecg")
                    }
                    .tag(1)

                ActuatorsView()
                    .tabItem {
                        Label("Edge", systemImage: "bolt.circle.fill")
                    }
                    .tag(2)

                SettingsView()
                    .tabItem {
                        Label("Hub", systemImage: "slider.horizontal.3")
                    }
                    .tag(3)
            }

            if let banner = hub.statusBanner {
                Text(banner)
                    .font(.caption.weight(.medium))
                    .foregroundStyle(SubcoreTheme.fg)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .background(SubcoreTheme.elevated, in: Capsule())
                    .overlay(Capsule().stroke(SubcoreTheme.accent.opacity(0.45), lineWidth: 1))
                    .shadow(color: .black.opacity(0.45), radius: 12, y: 6)
                    .padding(.top, 8)
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .animation(.spring(duration: 0.25), value: hub.statusBanner)
        .onReceive(NotificationCenter.default.publisher(for: .subcoreDidTapPushNotification)) { _ in
            selectedTab = 0
            Task { await hub.refreshSnapshot() }
        }
        .onChange(of: scenePhase) { _, newPhase in
            if newPhase == .active && hub.isConfigured {
                Task {
                    await hub.refreshSnapshot()
                    await PushNotificationManager.shared.syncTokenToHubIfPossible(force: false)
                    await MusicController.shared.syncNowPlayingToHub()
                }
            }
        }
        .task {
            PushNotificationManager.shared.hubClient = hub
            MusicController.shared.hubClient = hub
            MusicController.shared.startObservingIfAuthorized()
            PushNotificationManager.shared.requestPermissionAndRegister()
            await hub.refreshAll()
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(8))
                if hub.isConfigured {
                    await hub.refreshSnapshot()
                }
            }
        }
    }
}
