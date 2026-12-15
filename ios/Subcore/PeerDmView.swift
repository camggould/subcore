import SwiftUI

private final class PeerDmMarkdownBox: NSObject {
    let attributed: AttributedString
    init(_ attributed: AttributedString) { self.attributed = attributed }
}

private enum PeerDmMarkdownCache {
    private static let cache: NSCache<NSString, PeerDmMarkdownBox> = {
        let c = NSCache<NSString, PeerDmMarkdownBox>()
        c.countLimit = 250
        return c
    }()

    static func attributedString(for text: String) -> AttributedString? {
        let key = text as NSString
        if let hit = cache.object(forKey: key) { return hit.attributed }
        let linked = SubcoreSandboxLinkHelper.autoLinkMarkdown(text)
        guard let parsed = try? AttributedString(
            markdown: linked,
            options: AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        ) else { return nil }
        cache.setObject(PeerDmMarkdownBox(parsed), forKey: key)
        return parsed
    }
}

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

    private var groupedMessages: [PeerDmGroupedMessage] {
        PeerDmGrouping.group(messages: messages, participants: participants)
    }

    private var headerSubtitle: (text: String, isLive: Bool)? {
        if !activeAgents.isEmpty {
            let names = activeAgents.prefix(2).map { $0.name.isEmpty ? $0.agentId : $0.name }.joined(separator: ", ")
            return ("\(names) replying…", true)
        }
        let count = summary?.messageCount ?? messages.count
        guard count > 0 else { return nil }
        return (count == 1 ? "1 msg" : "\(count) msgs", false)
    }

    var body: some View {
        VStack(spacing: 0) {
            ScrollViewReader { proxy in
                ZStack(alignment: .bottomTrailing) {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            if isLoadingInitial && messages.isEmpty {
                                ProgressView()
                                    .frame(maxWidth: .infinity)
                                    .padding(.vertical, 64)
                            } else if messages.isEmpty {
                                Text("No messages in this thread yet.")
                                    .font(.subheadline)
                                    .foregroundStyle(SubcoreTheme.secondary)
                                    .multilineTextAlignment(.center)
                                    .frame(maxWidth: .infinity)
                                    .padding(.vertical, 56)
                            } else {
                                ForEach(groupedMessages) { item in
                                    VStack(alignment: .leading, spacing: 0) {
                                        if let dividerDate = item.dividerDate {
                                            Text(PeerDmTimeFormatter.dividerLabel(for: dividerDate))
                                                .font(.system(size: 11, weight: .medium))
                                                .foregroundStyle(SubcoreTheme.faint)
                                                .frame(maxWidth: .infinity)
                                                .padding(.top, item.id == groupedMessages.first?.id ? 4 : 14)
                                                .padding(.bottom, 8)
                                        }
                                        messageRow(item)
                                            .padding(.top, item.dividerDate != nil ? 0 : (item.showHeader ? 12 : 4))
                                    }
                                    .id(item.id)
                                }
                            }

                            if !activeAgents.isEmpty {
                                typingRow(activeAgents)
                                    .padding(.top, 14)
                            }

                            Color.clear
                                .frame(height: 10)
                                .id("peer-dm-bottom")
                                .onAppear { isNearBottom = true }
                                .onDisappear { isNearBottom = false }
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 12)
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

                    if !isNearBottom && !messages.isEmpty {
                        Button {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            withAnimation(.easeOut(duration: 0.22)) {
                                proxy.scrollTo("peer-dm-bottom", anchor: .bottom)
                            }
                        } label: {
                            Image(systemName: "chevron.down")
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(SubcoreTheme.fg)
                                .frame(width: 34, height: 34)
                                .background(SubcoreTheme.elevated, in: Circle())
                                .overlay(Circle().stroke(SubcoreTheme.hairline, lineWidth: 1))
                                .shadow(color: SubcoreTheme.floatingShadow, radius: 8, y: 3)
                        }
                        .padding(.trailing, 16)
                        .padding(.bottom, 12)
                        .accessibilityLabel("Scroll to latest")
                    }
                }
            }

            Divider().overlay(SubcoreTheme.hairline)

            Text("Agent-to-agent · Read-only")
                .font(.caption2)
                .foregroundStyle(SubcoreTheme.faint)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 9)
                .background(SubcoreTheme.canvas)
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
        VStack(spacing: 1) {
            if participants.count >= 2 {
                HStack(spacing: 5) {
                    participantChipButton(participants[0])
                    Image(systemName: "arrow.left.arrow.right")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(SubcoreTheme.faint)
                    participantChipButton(participants[1])
                }
            } else {
                Text(summary?.displayTitle ?? "Agent DM")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                    .lineLimit(1)
            }
            if let sub = headerSubtitle {
                Text(sub.text)
                    .font(.system(size: 10.5, weight: sub.isLive ? .medium : .regular))
                    .foregroundStyle(sub.isLive ? SubcoreTheme.unreadDot : SubcoreTheme.faint)
                    .lineLimit(1)
            }
        }
    }

    private func participantChipButton(_ participant: InboxParticipantChip) -> some View {
        let accent = Color(hexString: participant.accent)
        let avatarURL = participant.avatarUrl.flatMap { hub.resolvedAssetURL($0, ownerAgentId: participant.id) }
        return Button {
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            onOpenDm(participant.id)
        } label: {
            HStack(spacing: 5) {
                AgentAvatarView(url: avatarURL, fallbackTint: accent, size: 18)
                Text(participant.name)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                    .lineLimit(1)
            }
            .padding(.horizontal, 7)
            .padding(.vertical, 3)
            .background(SubcoreTheme.chipFill, in: Capsule())
            .overlay(Capsule().stroke(accent.opacity(0.32), lineWidth: 1))
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Open \(participant.name) DM")
    }

    @ViewBuilder
    private func messageRow(_ item: PeerDmGroupedMessage) -> some View {
        let isRight = item.side == .right
        let accent = Color(hexString: item.sender.accent)
        let avatarURL = item.sender.avatarUrl.flatMap { hub.resolvedAssetURL($0, ownerAgentId: item.sender.id) }
        let clockStr = item.date.map { PeerDmTimeFormatter.shortClock(for: $0) } ?? ""
        let bubbleShape = UnevenRoundedRectangle(
            topLeadingRadius: isRight ? 18 : (item.showHeader ? 6 : 18),
            bottomLeadingRadius: 18,
            bottomTrailingRadius: 18,
            topTrailingRadius: isRight ? (item.showHeader ? 6 : 18) : 18,
            style: .continuous
        )

        HStack(alignment: .top, spacing: 0) {
            if isRight { Spacer(minLength: 42) }

            VStack(alignment: isRight ? .trailing : .leading, spacing: 4) {
                if item.showHeader {
                    HStack(spacing: 6) {
                        if !isRight {
                            AgentAvatarView(url: avatarURL, fallbackTint: accent, size: 18)
                        }
                        Text(item.sender.name)
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(accent)
                            .lineLimit(1)
                        if !clockStr.isEmpty {
                            Text(clockStr)
                                .font(.system(size: 10.5))
                                .monospacedDigit()
                                .foregroundStyle(SubcoreTheme.faint)
                        }
                        if isRight {
                            AgentAvatarView(url: avatarURL, fallbackTint: accent, size: 18)
                        }
                    }
                    .padding(.horizontal, 2)
                }

                bubbleText(item.message.content, ownerAgentId: item.sender.id)
                    .padding(.horizontal, 13)
                    .padding(.vertical, 9)
                    .background(
                        ZStack {
                            bubbleShape.fill(SubcoreTheme.incomingBubble)
                            if isRight {
                                bubbleShape.fill(accent.opacity(0.14))
                            }
                        }
                    )
                    .overlay(
                        bubbleShape.stroke(accent.opacity(isRight ? 0.34 : 0.24), lineWidth: 1)
                    )
            }

            if !isRight { Spacer(minLength: 42) }
        }
    }

    private func bubbleText(_ raw: String, ownerAgentId: String) -> some View {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return Group {
            if let md = PeerDmMarkdownCache.attributedString(for: trimmed) {
                Text(md)
            } else {
                Text(trimmed)
            }
        }
        .font(.system(size: 15 * hub.chatTextScale))
        .lineSpacing(2.5)
        .lineLimit(nil)
        .fixedSize(horizontal: false, vertical: true)
        .foregroundStyle(SubcoreTheme.fg)
        .tint(SubcoreTheme.accent)
        .textSelection(.enabled)
        .environment(\.openURL, OpenURLAction { url in
            guard let action = SubcoreSandboxLinkHelper.parseLinkAction(from: url) else {
                return .systemAction
            }
            handleLinkAction(action, ownerAgentId: ownerAgentId)
            return .handled
        })
    }

    private func handleLinkAction(_ action: SandboxLinkAction, ownerAgentId: String) {
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        switch action {
        case .sandbox(let title, let path):
            if let url = hub.resolvedAssetURL(path, ownerAgentId: ownerAgentId) {
                activeSandbox = SandboxTarget(title: title, url: url)
            }
        case .media(let title, let path):
            if let url = hub.resolvedAssetURL(path, ownerAgentId: ownerAgentId) {
                activeSandbox = SandboxTarget(title: title, url: url)
            }
        case .file(let path):
            activeFile = WorkspaceFileTarget(path: path, ownerAgentId: ownerAgentId)
        }
    }

    private func typingRow(_ active: [PeerDmActiveAgent]) -> some View {
        let names = active.prefix(2).map { $0.name.isEmpty ? $0.agentId : $0.name }.joined(separator: ", ")
        return HStack(spacing: 7) {
            HStack(spacing: -5) {
                ForEach(Array(active.prefix(2))) { agent in
                    let accent = Color(hexString: agent.accent)
                    let url = agent.avatarUrl.flatMap { hub.resolvedAssetURL($0, ownerAgentId: agent.agentId) }
                    AgentAvatarView(url: url, fallbackTint: accent, size: 18)
                        .overlay(Circle().stroke(SubcoreTheme.canvas, lineWidth: 1.5))
                }
            }
            SubcorePulsingDots(
                dotSize: 4.5,
                spacing: 3,
                lift: 2,
                color: SubcoreTheme.unreadDot,
                baseOpacity: 0.35,
                peakOpacity: 0.95
            )
            Text("\(names) replying…")
                .font(.caption.weight(.medium))
                .foregroundStyle(SubcoreTheme.unreadDot)
                .lineLimit(1)
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 6)
        .background(SubcoreTheme.surface, in: Capsule())
        .overlay(Capsule().stroke(SubcoreTheme.hairline, lineWidth: 1))
    }
}
