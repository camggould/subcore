import SwiftUI

@main
struct SubcoreApp: App {
    @UIApplicationDelegateAdaptor(SubcoreAppDelegate.self) var appDelegate
    @StateObject private var hub = HubClient()

    var body: some Scene {
        WindowGroup {
            RootTabView()
                .environmentObject(hub)
                .preferredColorScheme(hub.themeMode.colorScheme)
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
    case chat(String)
    case room(String)
    case peerDm(String)
    case vibe
    case settings
}

struct RootTabView: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.scenePhase) private var scenePhase
    @State private var navPath: [SubcoreRoute] = []

    private var activeRoute: SubcoreRoute? { navPath.last }

    private func openDm(_ agentId: String) {
        let target = agentId.isEmpty ? hub.activeAgentId : agentId
        if navPath.last != .chat(target) {
            navPath.append(.chat(target))
        }
        if let dm = hub.dmSummary(for: target) {
            hub.markThreadRead(kind: "dm", id: target, messageId: dm.lastMessageId)
        }
        Task { await hub.switchActiveAgent(to: target) }
    }

    private func switchDmInPlace(_ agentId: String) {
        let target = agentId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !target.isEmpty else { return }
        if !navPath.isEmpty, case .chat = navPath[navPath.count - 1] {
            navPath[navPath.count - 1] = .chat(target)
        }
        if let dm = hub.dmSummary(for: target) {
            hub.markThreadRead(kind: "dm", id: target, messageId: dm.lastMessageId)
        }
        Task { await hub.switchActiveAgent(to: target) }
    }

    private func openRoom(_ roomId: String) {
        let target = roomId.isEmpty ? "general" : roomId
        if navPath.last != .room(target) {
            navPath.append(.room(target))
        }
        if let room = hub.roomSummary(for: target) {
            hub.markThreadRead(kind: "room", id: target, messageId: room.lastMessageId)
        }
        Task { await hub.selectRoom(target) }
    }

    private func openPeerDm(_ threadId: String) {
        let target = threadId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !target.isEmpty else { return }
        if navPath.last != .peerDm(target) {
            navPath.append(.peerDm(target))
        }
        if let thread = hub.peerDmSummary(for: target) {
            hub.markThreadRead(kind: "peer_dm", id: target, messageId: thread.lastMessageId)
        }
        Task { await hub.selectPeerDm(target) }
    }

    var body: some View {
        ZStack(alignment: .top) {
            NavigationStack(path: $navPath) {
                InboxView(
                    onOpenDm: openDm,
                    onOpenRoom: openRoom,
                    onOpenPeerDm: openPeerDm,
                    onOpenSettings: {
                        if navPath.last != .settings {
                            navPath.append(.settings)
                        }
                    }
                )
                .navigationDestination(for: SubcoreRoute.self) { route in
                    switch route {
                    case .chat(let agentId):
                        ChatView(
                            agentId: agentId,
                            onOpenSettings: {
                                if navPath.last != .settings { navPath.append(.settings) }
                            },
                            onOpenVibe: {
                                hub.flushCachedSnapshot()
                                if navPath.last != .vibe { navPath.append(.vibe) }
                            },
                            onSwitchAgent: switchDmInPlace
                        )
                    case .room(let roomId):
                        BackchannelRoomView(roomId: roomId)
                    case .peerDm(let threadId):
                        PeerDmThreadView(threadId: threadId, onOpenDm: openDm)
                    case .vibe:
                        VibeView(
                            onOpenChat: { openDm(hub.activeAgentId) },
                            onOpenBackchannel: { openRoom(hub.activeRoomId) },
                            onOpenSettings: {
                                if navPath.last != .settings { navPath.append(.settings) }
                            }
                        )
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
        .onReceive(NotificationCenter.default.publisher(for: .subcoreDidTapPushNotification)) { note in
            let info = note.userInfo as? [String: String]
            if let roomId = info?["room_id"], !roomId.isEmpty {
                navPath = [.room(roomId)]
                Task { await hub.selectRoom(roomId) }
            } else {
                let agentId = info?["agent_id"] ?? hub.activeAgentId
                navPath = [.chat(agentId)]
                Task {
                    await hub.switchActiveAgent(to: agentId)
                    await hub.refreshSnapshot()
                }
            }
        }
        .onChange(of: scenePhase) { _, newPhase in
            if newPhase == .active && hub.isConfigured {
                Task {
                    await hub.refreshInbox()
                    switch activeRoute {
                    case .room(let roomId):
                        await hub.refreshRoom(roomId)
                    case .peerDm(let threadId):
                        await hub.refreshPeerDmThread(threadId)
                    case .chat, .vibe:
                        await hub.refreshSnapshot()
                    default:
                        break
                    }
                    await PushNotificationManager.shared.syncTokenToHubIfPossible(force: false)
                    await MusicController.shared.syncNowPlayingToHub()
                }
            }
        }
        .task {
            PushNotificationManager.shared.requestPermissionAndRegister()
            await hub.refreshAll()
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2))
                guard hub.isConfigured && scenePhase == .active else { continue }
                switch activeRoute {
                case nil:
                    await hub.refreshInbox()
                case .room, .peerDm, .settings:
                    break
                case .chat:
                    await hub.refreshSnapshot(chatOnlyDiff: true)
                case .vibe:
                    await hub.refreshSnapshot()
                }
            }
        }
    }
}
