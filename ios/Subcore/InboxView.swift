import SwiftUI

struct InboxView: View {
    private enum InboxTab: String, CaseIterable {
        case inbox
        case peers
    }

    @EnvironmentObject var hub: HubClient
    let onOpenDm: (String) -> Void
    let onOpenRoom: (String) -> Void
    let onOpenPeerDm: (String) -> Void
    let onOpenSettings: () -> Void

    @State private var query = ""
    @State private var activeTab: InboxTab = .inbox
    @State private var showComposeSheet = false
    @State private var pendingDeleteAgent: DmThreadSummary?
    @State private var isDeletingAgent = false

    private var threads: [InboxThread] { InboxThread.unified(dms: hub.inboxDms, rooms: hub.inboxRooms, query: query) }
    private var peerDmThreads: [PeerDmThreadSummary] { PeerDmThreadSummary.filtered(hub.inboxPeerDms, query: query) }

    var body: some View {
        Group {
            if !hub.isConfigured {
                VStack(spacing: 14) {
                    Image(systemName: "bubble.left.and.bubble.right").font(.system(size: 36, weight: .light)).foregroundStyle(SubcoreTheme.secondary)
                    Text("Connect to Mac Hub").font(.headline).foregroundStyle(SubcoreTheme.fg)
                    Text("Set your hub address in Settings to load your messages and rooms.").font(.subheadline).foregroundStyle(SubcoreTheme.secondary).multilineTextAlignment(.center)
                    Button("Open Settings", action: onOpenSettings).buttonStyle(.borderedProminent).tint(SubcoreTheme.accent)
                }
                .padding(32).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                VStack(spacing: 0) {
                    tabBar
                    if activeTab == .inbox {
                        inboxListView
                    } else {
                        peerDmListView
                    }
                }
            }
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .navigationTitle("Messages")
        .navigationBarTitleDisplayMode(.large)
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .automatic), prompt: "Search")
        .onChange(of: activeTab) { _, nextTab in
            if nextTab == .peers && hub.isConfigured {
                Task { await hub.refreshPeerDms() }
            }
        }
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Button(action: onOpenSettings) {
                    Image(systemName: "gearshape").font(.system(size: 16, weight: .medium)).foregroundStyle(SubcoreTheme.fg)
                }.accessibilityLabel("Settings")
            }
            if hub.isConfigured {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { UIImpactFeedbackGenerator(style: .light).impactOccurred(); showComposeSheet = true } label: {
                        Image(systemName: "square.and.pencil").font(.system(size: 16, weight: .medium)).foregroundStyle(SubcoreTheme.fg)
                    }.accessibilityLabel("New room or companion")
                }
            }
        }
        .sheet(isPresented: $showComposeSheet) {
            InboxComposeSheet(
                onCreatedRoom: { showComposeSheet = false; onOpenRoom($0) },
                onCreatedAgent: { showComposeSheet = false; onOpenDm($0) }
            )
            .environmentObject(hub)
            .presentationDetents([.medium, .large])
            .presentationDragIndicator(.visible)
        }
        .alert(
            "Delete \(pendingDeleteAgent?.name ?? "Companion")?",
            isPresented: Binding(
                get: { pendingDeleteAgent != nil },
                set: { if !$0 { pendingDeleteAgent = nil } }
            )
        ) {
            Button("Cancel", role: .cancel) { pendingDeleteAgent = nil }
            Button("Delete", role: .destructive) {
                guard let target = pendingDeleteAgent, !isDeletingAgent else { return }
                isDeletingAgent = true
                Task {
                    defer { isDeletingAgent = false }
                    _ = await hub.deleteAgent(id: target.agentId, purgeData: true)
                    pendingDeleteAgent = nil
                }
            }
        } message: {
            Text("Stops its loops, cleans up its rooms, tasks, and worktrees, and deletes its local data.")
        }
    }

    private var tabBar: some View {
        HStack(spacing: 4) {
            tabPill(title: "Inbox", tab: .inbox, showUnreadDot: false)
            tabPill(title: "Agent DMs", tab: .peers, showUnreadDot: activeTab != .peers && hub.hasUnreadPeerDms)
        }
        .padding(3)
        .background(SubcoreTheme.surface, in: Capsule())
        .overlay(Capsule().stroke(SubcoreTheme.hairline, lineWidth: 1))
        .padding(.horizontal, 16)
        .padding(.top, 4)
        .padding(.bottom, 8)
    }

    private func tabPill(title: String, tab: InboxTab, showUnreadDot: Bool) -> some View {
        let selected = activeTab == tab
        return Button {
            guard activeTab != tab else { return }
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            withAnimation(.easeInOut(duration: 0.16)) {
                activeTab = tab
            }
        } label: {
            HStack(spacing: 6) {
                Text(title)
                    .font(.subheadline.weight(selected ? .semibold : .medium))
                    .foregroundStyle(selected ? SubcoreTheme.fg : SubcoreTheme.secondary)
                if showUnreadDot {
                    Circle()
                        .fill(SubcoreTheme.unreadDot)
                        .frame(width: 6, height: 6)
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 6)
            .background(
                Capsule().fill(selected ? SubcoreTheme.elevated : Color.clear)
            )
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    @ViewBuilder
    private var inboxListView: some View {
        if !hub.inboxLoaded && threads.isEmpty {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if threads.isEmpty {
            ContentUnavailableView(
                query.isEmpty ? "No conversations yet" : "No matches",
                systemImage: query.isEmpty ? "tray" : "magnifyingglass",
                description: Text(query.isEmpty ? "Create a room or companion to get started." : "Try another search term.")
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            List {
                ForEach(threads) { thread in
                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        switch thread {
                        case .dm(let dm): onOpenDm(dm.agentId)
                        case .room(let room): onOpenRoom(room.roomId)
                        }
                    } label: { inboxRow(thread) }
                    .listRowBackground(SubcoreTheme.canvas)
                    .listRowSeparatorTint(SubcoreTheme.hairline)
                    .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                        if case .dm(let dm) = thread, !dm.isPrimaryAgent {
                            Button(role: .destructive) {
                                pendingDeleteAgent = dm
                            } label: {
                                Label("Delete", systemImage: "trash")
                            }
                        }
                    }
                }
            }
            .listStyle(.plain).scrollContentBackground(.hidden)
            .refreshable { await hub.refreshInbox() }
        }
    }

    @ViewBuilder
    private var peerDmListView: some View {
        if !hub.inboxLoaded && peerDmThreads.isEmpty {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if peerDmThreads.isEmpty {
            ContentUnavailableView(
                query.isEmpty ? "No agent DMs yet" : "No matches",
                systemImage: query.isEmpty ? "bubble.left.and.bubble.right" : "magnifyingglass",
                description: Text(query.isEmpty ? "Direct threads between companions appear here." : "Try another search term.")
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            List {
                ForEach(peerDmThreads) { thread in
                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        onOpenPeerDm(thread.threadId)
                    } label: { peerDmRow(thread) }
                    .listRowBackground(SubcoreTheme.canvas)
                    .listRowSeparatorTint(SubcoreTheme.hairline)
                }
            }
            .listStyle(.plain).scrollContentBackground(.hidden)
            .refreshable {
                async let peerTask: Void = hub.refreshPeerDms()
                async let inboxTask: Void = hub.refreshInbox()
                _ = await (peerTask, inboxTask)
            }
        }
    }

    @ViewBuilder
    private func peerDmRow(_ thread: PeerDmThreadSummary) -> some View {
        let unread = hub.isThreadUnread(kind: "peer_dm", id: thread.threadId, lastMessageId: thread.lastMessageId)
        let preview = thread.preview
        threadRow(
            unread: unread,
            title: thread.displayTitle,
            timestamp: InboxTimeFormatter.shortString(from: thread.lastAt),
            preview: preview.text,
            isLivePreview: preview.isLive
        ) {
            pairAvatar(thread.participants)
        }
    }

    @ViewBuilder
    private func pairAvatar(_ members: [InboxParticipantChip]) -> some View {
        ZStack {
            Circle().fill(SubcoreTheme.elevated).frame(width: 46, height: 46)
            if members.isEmpty {
                Image(systemName: "person.2.fill").font(.system(size: 17, weight: .semibold)).foregroundStyle(SubcoreTheme.secondary)
            } else {
                HStack(spacing: -8) {
                    ForEach(Array(members.prefix(2))) { m in
                        AgentAvatarView(url: m.avatarUrl.flatMap { hub.resolvedAssetURL($0, ownerAgentId: m.id) }, fallbackTint: Color(hexString: m.accent), size: 26)
                            .overlay(Circle().stroke(SubcoreTheme.canvas, lineWidth: 1.5))
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func inboxRow(_ thread: InboxThread) -> some View {
        let unread = hub.isThreadUnread(kind: thread.kind, id: thread.targetId, lastMessageId: thread.lastMessageId)
        threadRow(
            unread: unread,
            title: thread.name,
            timestamp: InboxTimeFormatter.shortString(from: thread.sortAt),
            preview: previewText(for: thread)
        ) {
            avatar(for: thread)
        }
    }

    private func threadRow<Avatar: View>(
        unread: Bool,
        title: String,
        timestamp: String,
        preview: String,
        isLivePreview: Bool = false,
        @ViewBuilder avatar: () -> Avatar
    ) -> some View {
        HStack(spacing: 12) {
            Circle().fill(unread ? SubcoreTheme.unreadDot : Color.clear).frame(width: 8, height: 8)
            avatar()
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(title)
                        .font(.system(size: 16, weight: unread ? .bold : .semibold))
                        .foregroundStyle(SubcoreTheme.fg)
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    Text(timestamp)
                        .font(.caption)
                        .foregroundStyle(SubcoreTheme.faint)
                }
                Text(preview)
                    .font(.subheadline.weight(isLivePreview ? .medium : .regular))
                    .foregroundStyle(isLivePreview ? Color(hex: 0x34D399) : (unread ? SubcoreTheme.fg.opacity(0.88) : SubcoreTheme.secondary))
                    .lineLimit(2)
            }
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
    }

    @ViewBuilder
    private func avatar(for thread: InboxThread) -> some View {
        switch thread {
        case .dm(let dm):
            let tint = Color(hexString: dm.accent)
            let url = dm.avatarUrl.flatMap { hub.resolvedAssetURL($0, ownerAgentId: dm.agentId) }
            AgentAvatarView(url: url, fallbackTint: tint, size: 46)
                .overlay(Circle().stroke(dm.unseenStories > 0 ? Color(hex: 0xA78BFA) : (dm.studioActive ? tint.opacity(0.8) : Color.clear), lineWidth: dm.unseenStories > 0 ? 2.2 : 1.6))
        case .room(let room):
            pairAvatar(room.members)
        }
    }

    private func previewText(for thread: InboxThread) -> String {
        switch thread {
        case .dm(let dm):
            if dm.chatInFlight || hub.isSending(agentId: dm.agentId) { return "Typing…" }
            if dm.studioActive { return "Working in studio…" }
            let snippet = (dm.lastSnippet ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if !snippet.isEmpty { return dm.lastRole == "user" ? "You: \(snippet)" : snippet }
            return dm.tagline?.isEmpty == false ? dm.tagline! : dm.mood.capitalized
        case .room(let room):
            if !room.activeAgents.isEmpty {
                let memberById = Dictionary(room.members.map { ($0.id.lowercased(), $0.name) }, uniquingKeysWith: { first, _ in first })
                let names = room.activeAgents.prefix(2).map { agent -> String in
                    if let live = memberById[agent.agentId.lowercased()]?.trimmingCharacters(in: .whitespacesAndNewlines), !live.isEmpty {
                        return live
                    }
                    let direct = agent.name.trimmingCharacters(in: .whitespacesAndNewlines)
                    return direct.isEmpty ? agent.agentId : direct
                }
                return names.count == 1 ? "\(names[0]) is replying…" : "\(names.joined(separator: ", ")) replying…"
            }
            let snippet = (room.lastSnippet ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            guard !snippet.isEmpty else { return "\(room.members.count) in room" }
            if let sender = room.lastSenderName, !sender.isEmpty { return "\(sender): \(snippet)" }
            return snippet
        }
    }
}

private struct InboxComposeSheet: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss
    let onCreatedRoom: (String) -> Void
    let onCreatedAgent: (String) -> Void

    @State private var mode = 0
    @State private var name = ""
    @State private var tagline = ""
    @State private var selectedMembers: Set<String> = []
    @State private var isSubmitting = false

    var body: some View {
        NavigationStack {
            Form {
                Picker("Type", selection: $mode) { Text("Room").tag(0); Text("Companion").tag(1) }.pickerStyle(.segmented)
                Section(mode == 0 ? "Room" : "Companion") {
                    TextField(mode == 0 ? "Room name" : "Name", text: $name)
                    if mode == 1 { TextField("Tagline (optional)", text: $tagline) }
                }
                if mode == 0 && !hub.inboxDms.isEmpty {
                    Section("Members") {
                        ForEach(hub.inboxDms) { dm in
                            let picked = selectedMembers.contains(dm.agentId)
                            Button { if picked { selectedMembers.remove(dm.agentId) } else { selectedMembers.insert(dm.agentId) } } label: {
                                HStack { Text(dm.name).foregroundStyle(SubcoreTheme.fg); Spacer(); if picked { Image(systemName: "checkmark").foregroundStyle(SubcoreTheme.accent) } }
                            }
                        }
                    }
                }
            }
            .scrollContentBackground(.hidden).background(SubcoreTheme.canvas)
            .navigationTitle(mode == 0 ? "New Room" : "New Companion").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Create", action: submit).disabled(isSubmitting || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
    }

    private func submit() {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        isSubmitting = true
        Task {
            defer { isSubmitting = false }
            if mode == 0 {
                let members = selectedMembers.isEmpty ? hub.inboxDms.map(\.agentId) : Array(selectedMembers)
                if let room = await hub.createRoom(name: trimmed, memberIds: members) { onCreatedRoom(room.id) }
            } else if let agentId = await hub.createAgent(name: trimmed, tagline: tagline, accent: nil) {
                onCreatedAgent(agentId)
            }
        }
    }
}
