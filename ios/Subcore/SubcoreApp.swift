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

private enum SubcoreRoute: Hashable {
    case chat
    case backchannel
    case settings
}

struct RootTabView: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.scenePhase) private var scenePhase
    @State private var navPath: [SubcoreRoute] = []

    var body: some View {
        ZStack(alignment: .top) {
            NavigationStack(path: $navPath) {
                VibeView(
                    onOpenChat: {
                        if navPath.last != .chat {
                            navPath.append(.chat)
                        }
                    },
                    onOpenBackchannel: {
                        if navPath.last != .backchannel {
                            navPath.append(.backchannel)
                        }
                    },
                    onOpenSettings: {
                        if navPath.last != .settings {
                            navPath.append(.settings)
                        }
                    }
                )
                .navigationDestination(for: SubcoreRoute.self) { route in
                    switch route {
                    case .chat:
                        ChatView(onOpenSettings: {
                            if navPath.last != .settings {
                                navPath.append(.settings)
                            }
                        })
                    case .backchannel:
                        BackchannelRoomView()
                    case .settings:
                        SettingsView()
                    }
                }
            }

            Group {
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
        }
        .onReceive(NotificationCenter.default.publisher(for: .subcoreDidTapPushNotification)) { _ in
            navPath = [.chat]
            Task { await hub.refreshSnapshot() }
        }
        .onChange(of: navPath.last) { oldRoute, newRoute in
            if oldRoute == .backchannel && newRoute != .backchannel && hub.isConfigured {
                Task { await hub.refreshSnapshot() }
            }
        }
        .onChange(of: scenePhase) { _, newPhase in
            if newPhase == .active && hub.isConfigured {
                Task {
                    if navPath.last == .backchannel {
                        await hub.refreshBackchannel()
                    } else {
                        await hub.refreshSnapshot()
                    }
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
                try? await Task.sleep(for: .seconds(2))
                if hub.isConfigured && scenePhase == .active && navPath.last != .backchannel {
                    await hub.refreshSnapshot()
                }
            }
        }
    }
}
