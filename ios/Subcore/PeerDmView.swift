import SwiftUI

struct PeerDmThreadView: View {
    @EnvironmentObject var hub: HubClient
    let threadId: String
    let onOpenDm: (String) -> Void

    @State private var isLoadingInitial = false
    @State private var isNearBottom = true
    @State private var didInitialScroll = false
    @State private var showClearConfirm = false
    @State private var isClearing = false
    @State private var activeSandbox: SandboxTarget?
    @State private var activeMedia: MediaTarget?
    @State private var activeFile: WorkspaceFileTarget?

    private var summary: PeerDmThreadSummary? {
        if let active = hub.activePeerDmThread, active.threadId == threadId { return active }
        return hub.peerDmSummary(for: threadId)
    }

    private var participants: [InboxParticipantChip] {
        summary?.participants ?? []
    }

    private var messages: [PeerDmMessageItem] {
        hub.activePeerDmThreadId == threadId ? hub.peerDmMessages : []
    }

    private var activeAgents: [PeerDmActiveAgent] {
        if hub.activePeerDmThreadId == threadId {
            return hub.peerDmActiveAgents
        }
        return summary?.activeAgents ?? []
    }

    private var headerSubtitle: (text: String, isLive: Bool)? {
        if !activeAgents.isEmpty {
            let partById = Dictionary(participants.map { ($0.id.lowercased(), $0.name) }, uniquingKeysWith: { first, _ in first })
            let names = activeAgents.prefix(2).map { agent -> String in
                if let live = partById[agent.agentId.lowercased()]?.trimmingCharacters(in: .whitespacesAndNewlines), !live.isEmpty {
                    return live
                }
                let trimmed = agent.name.trimmingCharacters(in: .whitespacesAndNewlines)
                return trimmed.isEmpty ? agent.agentId : trimmed
            }.joined(separator: ", ")
            return ("\(names) replying…", true)
        }
        let count = summary?.messageCount ?? messages.count
        guard count > 0 else { return ("Read-only", false) }
        return (count == 1 ? "1 message" : "\(count) messages", false)
    }

    var body: some View {
        ScrollViewReader { proxy in
            ZStack(alignment: .bottomTrailing) {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 6) {
                        if isLoadingInitial && messages.isEmpty {
                            ProgressView()
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 64)
                        } else if messages.isEmpty {
                            Text("No messages yet.")
                                .font(.subheadline)
                                .foregroundStyle(SubcoreTheme.secondary)
                                .multilineTextAlignment(.center)
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 48)
                        } else {
                            let msgs = messages
                            let participantsById = Dictionary(
                                participants.map { ($0.id, $0) },
                                uniquingKeysWith: { first, _ in first }
                            )
                            ForEach(Array(msgs.enumerated()), id: \.element.id) { idx, msg in
                                let prevMsg = idx > 0 ? msgs[idx - 1] : nil
                                let nextMsg = idx + 1 < msgs.count ? msgs[idx + 1] : nil
                                let msgDate = ChatTimeFormatter.parse(msg.timestamp)
                                let prevDate = prevMsg.flatMap { ChatTimeFormatter.parse($0.timestamp) }
                                let nextDate = nextMsg.flatMap { ChatTimeFormatter.parse($0.timestamp) }
                                let showDivider = ChatTimeFormatter.shouldShowDivider(previous: prevDate, current: msgDate)
                                let nextShowsDivider = nextMsg != nil && ChatTimeFormatter.shouldShowDivider(previous: msgDate, current: nextDate)
                                let isFirstInGroup = showDivider || prevMsg?.fromId != msg.fromId
                                let isLastInGroup = nextShowsDivider || nextMsg?.fromId != msg.fromId

                                VStack(alignment: .leading, spacing: 6) {
                                    if showDivider, let msgDate {
                                        SubcoreTimeDividerView(date: msgDate, topPadding: idx == 0 ? 4 : 10, bottomPadding: 4)
                                    }
                                    messageRow(
                                        msg,
                                        sender: resolveSender(for: msg, participantsById: participantsById),
                                        date: msgDate,
                                        showSenderLabel: isFirstInGroup,
                                        showAvatar: isLastInGroup
                                    )
                                }
                                .padding(.top, isFirstInGroup && idx > 0 ? 8 : 0)
                                .id(msg.id)
                            }
                        }

                        ForEach(activeAgents.prefix(2)) { agent in
                            let accent = Color(hexString: agent.accent)
                            let url = agent.avatarUrl.flatMap { hub.resolvedAssetURL($0, ownerAgentId: agent.agentId) }
                            ImessageTypingIndicator(avatarURL: url, fallbackTint: accent)
                                .padding(.top, 6)
                        }

                        Color.clear
                            .frame(height: 10)
                            .id("peer-dm-bottom")
                            .onAppear { isNearBottom = true }
                            .onDisappear { isNearBottom = false }
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 10)
                }
                .defaultScrollAnchor(.bottom)
                .refreshable {
                    await hub.refreshPeerDmThread(threadId)
                }
                .onAppear {
                    if !messages.isEmpty {
                        didInitialScroll = true
                        DispatchQueue.main.async {
                            proxy.scrollTo("peer-dm-bottom", anchor: .bottom)
                        }
                    }
                }
                .onChange(of: messages.last?.id) { oldId, newId in
                    guard let newId else { return }
                    hub.markThreadRead(kind: "peer_dm", id: threadId, messageId: newId)
                    let isInitial = !didInitialScroll || oldId == nil
                    if isInitial {
                        didInitialScroll = true
                        DispatchQueue.main.async {
                            proxy.scrollTo("peer-dm-bottom", anchor: .bottom)
                        }
                        DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) {
                            proxy.scrollTo("peer-dm-bottom", anchor: .bottom)
                        }
                    } else if isNearBottom {
                        withAnimation(.easeOut(duration: 0.2)) {
                            proxy.scrollTo("peer-dm-bottom", anchor: .bottom)
                        }
                    }
                }
                .onChange(of: activeAgents.map(\.agentId)) { _, next in
                    guard !next.isEmpty, isNearBottom else { return }
                    DispatchQueue.main.async {
                        withAnimation(.easeOut(duration: 0.2)) {
                            proxy.scrollTo("peer-dm-bottom", anchor: .bottom)
                        }
                    }
                }

                if !isNearBottom && !messages.isEmpty {
                    SubcoreScrollToBottomButton {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        withAnimation(.easeOut(duration: 0.22)) {
                            proxy.scrollTo("peer-dm-bottom", anchor: .bottom)
                        }
                    }
                }
            }
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) {
                principalHeader
            }
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    ForEach(participants) { p in
                        Button {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            onOpenDm(p.id)
                        } label: {
                            Label("Open \(p.name)", systemImage: "bubble.left")
                        }
                    }
                    if !messages.isEmpty {
                        if !participants.isEmpty { Divider() }
                        Button(role: .destructive) {
                            showClearConfirm = true
                        } label: {
                            Label("Clear messages", systemImage: "trash")
                        }
                        .disabled(isClearing)
                    }
                } label: {
                    Image(systemName: "ellipsis.circle")
                        .font(.system(size: 16, weight: .medium))
                        .foregroundStyle(SubcoreTheme.fg)
                }
                .accessibilityLabel("Thread options")
            }
        }
        .alert("Clear messages?", isPresented: $showClearConfirm) {
            Button("Cancel", role: .cancel) {}
            Button("Clear", role: .destructive) {
                guard !isClearing else { return }
                isClearing = true
                Task {
                    defer { isClearing = false }
                    if await hub.clearPeerDmThread(threadId) {
                        hub.flashStatus("Thread cleared")
                    }
                }
            }
        } message: {
            Text("Removes all messages in this peer DM thread.")
        }
        .fullScreenCover(item: $activeMedia) { media in
            MediaLightboxView(media: media)
        }
        .sheet(item: $activeSandbox) { target in
            SandboxSheetView(title: target.title, url: target.url)
        }
        .sheet(item: $activeFile) { target in
            WorkspaceFileSheetView(target: target)
                .environmentObject(hub)
        }
        .task(id: threadId) {
            isLoadingInitial = messages.isEmpty
            await hub.selectPeerDm(threadId)
            isLoadingInitial = false
            if let lastId = hub.peerDmMessages.last?.id {
                hub.markThreadRead(kind: "peer_dm", id: threadId, messageId: lastId)
            }
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2))
                await hub.refreshPeerDmThread(threadId)
            }
        }
    }

    @ViewBuilder
    private var principalHeader: some View {
        let title = summary?.displayTitle ?? "Agent DM"
        if participants.isEmpty {
            SubcoreThreadHeaderTitle(
                title: title,
                subtitle: headerSubtitle?.text,
                isSubtitleActive: headerSubtitle?.isLive == true
            )
        } else {
            Menu {
                ForEach(participants) { p in
                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        onOpenDm(p.id)
                    } label: {
                        Label("Open \(p.name)", systemImage: "bubble.left")
                    }
                }
            } label: {
                SubcoreThreadHeaderTitle(
                    title: title,
                    subtitle: headerSubtitle?.text,
                    isSubtitleActive: headerSubtitle?.isLive == true,
                    showChevron: true
                )
            }
            .accessibilityLabel(title)
        }
    }

    private func resolveSender(
        for msg: PeerDmMessageItem,
        participantsById: [String: InboxParticipantChip]
    ) -> InboxParticipantChip {
        if let chip = participantsById[msg.fromId] { return chip }
        return InboxParticipantChip(
            id: msg.fromId,
            name: msg.fromName.isEmpty ? msg.fromId : msg.fromName,
            accent: msg.fromAccent.isEmpty ? "#38bdf8" : msg.fromAccent,
            avatarUrl: msg.fromAvatarUrl
        )
    }

    @ViewBuilder
    private func messageRow(
        _ msg: PeerDmMessageItem,
        sender: InboxParticipantChip,
        date: Date?,
        showSenderLabel: Bool,
        showAvatar: Bool
    ) -> some View {
        let accent = Color(hexString: sender.accent)
        let avatarURL = sender.avatarUrl.flatMap { hub.resolvedAssetURL($0, ownerAgentId: sender.id) }
        let clockStr = date.map { ChatTimeFormatter.shortClock(for: $0) } ?? ""
        let trimmed = msg.content.trimmingCharacters(in: .whitespacesAndNewlines)

        HStack(alignment: .bottom, spacing: 8) {
            if showAvatar {
                AgentAvatarView(url: avatarURL, fallbackTint: accent, size: 26)
            } else {
                Color.clear.frame(width: 26, height: 1)
            }

            VStack(alignment: .leading, spacing: 5) {
                if showSenderLabel {
                    HStack(spacing: 6) {
                        Text(sender.name)
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(accent)
                            .lineLimit(1)
                        if !clockStr.isEmpty {
                            Text(clockStr)
                                .font(.system(size: 10, weight: .regular))
                                .monospacedDigit()
                                .foregroundStyle(SubcoreTheme.faint)
                        }
                    }
                    .padding(.leading, 4)
                }

                if !trimmed.isEmpty {
                    let peerMentions = hub.mentionParticipants(extra: participants.map {
                        MentionParticipant(id: $0.id, name: $0.name, accentHex: $0.accent)
                    })
                    SubcoreMessageTextBubble(
                        text: trimmed,
                        isUser: false,
                        userColor: hub.agentBubbleColor,
                        textScale: hub.chatTextScale,
                        mentionParticipants: peerMentions,
                        onOpenSandboxLink: { action in
                            subcoreDispatchSandboxLink(
                                action,
                                ownerAgentId: sender.id,
                                hub: hub,
                                sandbox: &activeSandbox,
                                media: &activeMedia,
                                file: &activeFile
                            )
                        }
                    )
                }
            }

            Spacer(minLength: 40)
        }
        .contextMenu {
            if !trimmed.isEmpty {
                Button {
                    UIPasteboard.general.string = trimmed
                } label: {
                    Label("Copy", systemImage: "doc.on.doc")
                }
            }
        }
    }
}
