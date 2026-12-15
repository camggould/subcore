import AVFoundation
import ImageIO
import Photos
import PhotosUI
import Speech
import SwiftUI
import WebKit

fileprivate enum ExtractedChatMedia: Hashable, Identifiable {
    case assetPath(String)
    case inlineSVG(String)

    var id: String {
        switch self {
        case .assetPath(let p): return "path:\(p)"
        case .inlineSVG(let s): return "svg:\(s.hashValue)"
        }
    }
}

fileprivate struct StoryReplyCardPayload: Decodable {
    let id: Int?
    let kind: String?
    let title: String?
    let caption: String
    let mediaPath: String?
    let moodColor: String?
}

struct StoryRingStrokeView: View {
    let hasUnseen: Bool; let size, unseenLineWidth, seenLineWidth, shadowRadius: CGFloat
    var body: some View {
        let colors: [Color] = hasUnseen
            ? [Color(hex: 0x38BDF8), Color(hex: 0xA78BFA), Color(hex: 0xF472B6), Color(hex: 0xF59E0B), Color(hex: 0x38BDF8)]
            : [Color.white.opacity(0.30), Color.white.opacity(0.18)]
        Circle()
            .strokeBorder(AngularGradient(colors: colors, center: .center), lineWidth: hasUnseen ? unseenLineWidth : seenLineWidth)
            .frame(width: size, height: size)
            .shadow(color: hasUnseen ? Color(hex: 0xA78BFA).opacity(0.45) : .clear, radius: shadowRadius)
    }
}

private struct SubcoreChatMediaButton: View {
    @EnvironmentObject var hub: HubClient
    let item: ExtractedChatMedia; let maxDim: CGFloat; @Binding var activeMedia: MediaTarget?
    var body: some View {
        let target: MediaTarget? = switch item {
        case .assetPath(let p): hub.resolvedAssetURL(p).map { MediaTarget(url: $0, svgMarkup: nil, filename: (p as NSString).lastPathComponent) }
        case .inlineSVG(let svg): MediaTarget(url: nil, svgMarkup: svg, filename: "diagram.svg")
        }
        if let target {
            Button {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                activeMedia = target
            } label: { ChatMediaThumbnailView(url: target.url, svgMarkup: target.svgMarkup, maxDim: maxDim) }
            .buttonStyle(.plain)
        }
    }
}

private struct SubcorePhotoPickerButton: View {
    @Binding var selection: PhotosPickerItem?
    let hasAttachment: Bool; let accentColor: Color; let accessibilityLabel: String
    var body: some View {
        PhotosPicker(selection: $selection, matching: .images) {
            Image(systemName: "plus").font(.system(size: 15.5, weight: .semibold))
                .foregroundStyle(hasAttachment ? accentColor : SubcoreTheme.secondary)
                .frame(width: 34, height: 34).background(SubcoreTheme.elevated, in: Circle())
        }.accessibilityLabel(accessibilityLabel)
    }
}

private extension View {
    func subcoreChatAttachments(
        hub: HubClient, activeSandbox: Binding<SandboxTarget?>, activeFile: Binding<WorkspaceFileTarget?>,
        activeMedia: Binding<MediaTarget?>, selectedPhotoItem: Binding<PhotosPickerItem?>,
        pendingImageData: Binding<Data?>, pendingImage: Binding<UIImage?>, reportErrors: Bool = false
    ) -> some View {
        self.sheet(item: activeSandbox) { SandboxSheetView(title: $0.title, url: $0.url) }
            .sheet(item: activeFile) { WorkspaceFileSheetView(target: $0).environmentObject(hub) }
            .fullScreenCover(item: activeMedia) { MediaLightboxView(media: $0) }
            .onChange(of: selectedPhotoItem.wrappedValue) { _, item in
                guard let item else { return }
                Task {
                    do {
                        if let (jpeg, preview) = try await SubcorePhotoAttachmentLoader.loadAndDownscale(item) {
                            pendingImageData.wrappedValue = jpeg; pendingImage.wrappedValue = preview
                        } else if reportErrors { hub.lastError = "Could not load selected photo." }
                    } catch { if reportErrors { hub.lastError = "Photo load failed: \(error.localizedDescription)" } }
                    selectedPhotoItem.wrappedValue = nil
                }
            }
    }
}

struct MediaTarget: Identifiable {
    let id = UUID()
    let url: URL?
    let svgMarkup: String?
    let filename: String
    var isSVG: Bool {
        svgMarkup != nil || (url?.pathExtension.lowercased() == "svg")
    }
}

struct ChatView: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var colorScheme
    var agentId: String? = nil
    let onOpenSettings: () -> Void
    var onOpenVibe: () -> Void = {}
    var onSwitchAgent: ((String) -> Void)? = nil

    @State private var draft = ""
    @State private var selectedPhotoItem: PhotosPickerItem?
    @State private var pendingImageData: Data?
    @State private var pendingImage: UIImage?
    @State private var pendingReply: ReplyPreview?
    @State private var activeSandbox: SandboxTarget?
    @State private var activeFile: WorkspaceFileTarget?
    @State private var activeMedia: MediaTarget?
    @State private var showVoiceSheet = false
    @State private var showLiveVisionCall = false
    @State private var showStoryViewer = false
    @State private var timestampReveal: CGFloat = 0
    @State private var timestampAxisTracker = SwipeAxisTracker()
    @State private var isNearBottom: Bool = true
    @State private var didInitialScroll: Bool = false
    @State private var composerFocused = false

    private var activeMode: String {
        hub.snapshot?.policy.mode ?? "Clear"
    }

    var body: some View {
        Group {
            if !hub.isConfigured {
                VStack(spacing: 0) {
                    headerBar
                    unconfiguredEmptyState
                }
            } else {
                chatStream
                    .safeAreaInset(edge: .top, spacing: 0) {
                        headerBar
                    }
                    .safeAreaInset(edge: .bottom, spacing: 0) {
                        bottomComposerDock
                    }
            }
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .subcoreChatAttachments(
            hub: hub, activeSandbox: $activeSandbox, activeFile: $activeFile, activeMedia: $activeMedia,
            selectedPhotoItem: $selectedPhotoItem, pendingImageData: $pendingImageData, pendingImage: $pendingImage,
            reportErrors: true
        )
        .fullScreenCover(isPresented: $showStoryViewer) {
                StoryViewerSheet(
                    agentName: agentName,
                    agentAvatarURL: agentAvatarURL,
                    onOpenChatAfterReply: {
                        showStoryViewer = false
                    }
                )
                .environmentObject(hub)
            }
            .sheet(isPresented: $showVoiceSheet) {
                LocalVoiceSheetView(agentName: agentName)
                    .environmentObject(hub)
            }
            .fullScreenCover(isPresented: $showLiveVisionCall) {
                LiveVisionCallView(
                    agentId: hub.activeAgentId,
                    agentName: agentName,
                    agentAvatarURL: agentAvatarURL
                )
                .environmentObject(hub)
            }
            .task(id: agentId) {
                if let target = agentId, !target.isEmpty, target != hub.activeAgentId {
                    await hub.switchActiveAgent(to: target)
                }
            }
    }

    private var agentName: String {
        let n = hub.snapshot?.identity?.name.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if !n.isEmpty { return n }
        if let ag = hub.agents.first(where: { $0.id == hub.activeAgentId }), !ag.name.isEmpty {
            return ag.name
        }
        if let dm = hub.dmSummary(for: hub.activeAgentId), !dm.name.isEmpty {
            return dm.name
        }
        return "Subcore"
    }

    private var agentAvatarURL: URL? {
        if let avPath = hub.snapshot?.identity?.avatarUrl {
            return hub.resolvedAssetURL(avPath)
        }
        if let avPath = hub.agents.first(where: { $0.id == hub.activeAgentId })?.avatarUrl
            ?? hub.dmSummary(for: hub.activeAgentId)?.avatarUrl {
            return hub.resolvedAssetURL(avPath, ownerAgentId: hub.activeAgentId)
        }
        return nil
    }

    private var isStudioActive: Bool {
        hub.snapshot?.studio?.active == true
    }

    private var isChatTyping: Bool {
        hub.isSending || hub.isExploring || (hub.snapshot?.chatInFlight == true)
    }

    private var isAgentThinking: Bool {
        isChatTyping || isStudioActive
    }

    private var shouldShowPendingOutgoing: Bool {
        guard let pending = hub.pendingOutgoingMessage else { return false }
        let tail = (hub.snapshot?.chatHistory ?? []).suffix(6)
        if tail.contains(where: { $0.role == "user" && $0.content.trimmingCharacters(in: .whitespacesAndNewlines) == pending }) {
            return false
        }
        return true
    }

    private var bottomComposerDock: some View {
        VStack(spacing: 0) {
            if let err = hub.lastError, hub.isConnected {
                HStack(spacing: 8) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.caption)
                        .foregroundStyle(.orange)
                    Text(err)
                        .font(.caption)
                        .foregroundStyle(SubcoreTheme.fg)
                        .lineLimit(2)
                    Spacer()
                    Button {
                        hub.lastError = nil
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 10, weight: .bold))
                            .foregroundStyle(SubcoreTheme.secondary)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(Color.orange.opacity(0.14), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(Color.orange.opacity(0.32), lineWidth: 1))
                .padding(.horizontal, 14)
                .padding(.bottom, 6)
            }
            if let reply = pendingReply {
                SubcoreReplyBannerView(
                    preview: reply,
                    onCancel: { pendingReply = nil }
                )
                .padding(.horizontal, 14)
                .padding(.bottom, 6)
            }
            if let uiImg = pendingImage {
                SubcorePendingImagePreviewBar(
                    image: uiImg,
                    subtitle: "\(agentName) will view this image",
                    onRemove: {
                        pendingImageData = nil
                        pendingImage = nil
                    }
                )
                .padding(.horizontal, 14)
                .padding(.top, 6)
                .padding(.bottom, isStudioActive ? 8 : 0)
            }
            ZStack(alignment: .bottom) {
                VStack(spacing: 0) {
                    if let studio = hub.snapshot?.studio, studio.active {
                        FlowStudioCard(
                            studio: studio,
                            avatarURL: agentAvatarURL,
                            cardId: agentId ?? hub.activeAgentId,
                            onPause: {
                                Task { await hub.stopStudioLoop() }
                            }
                        )
                        .padding(.horizontal, 14)
                        .padding(.bottom, -18)
                        .zIndex(0)
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                    }
                    composerBar
                        .zIndex(1)
                }
            }
        }
        .background {
            // Crisp feathered veil so messages dissolve cleanly without clashing behind the composer
            LinearGradient(
                stops: [
                    .init(color: SubcoreTheme.canvas.opacity(0.0), location: 0.0),
                    .init(color: SubcoreTheme.canvas.opacity(0.88), location: 0.24),
                    .init(color: SubcoreTheme.canvas.opacity(0.98), location: 0.50),
                    .init(color: SubcoreTheme.canvas, location: 1.0),
                ],
                startPoint: .top,
                endPoint: .bottom
            )
            .ignoresSafeArea(.container, edges: .bottom)
        }
    }

    private func agentHeaderLabel(showChevron: Bool, unseenStories: Int, moodSubtitle: String?, vibeTint: Color) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            HStack(spacing: 4) {
                Text(agentName).font(.system(size: 16.5, weight: .semibold)).foregroundStyle(SubcoreTheme.fg)
                if showChevron {
                    Image(systemName: "chevron.down").font(.system(size: 10.5, weight: .semibold)).foregroundStyle(SubcoreTheme.secondary)
                }
            }
            if unseenStories > 0 {
                Text(unseenStories == 1 ? "New story" : "\(unseenStories) new stories").font(.system(size: 11.5, weight: .medium)).foregroundStyle(Color(hex: 0xC4B5FD))
            } else {
                Text((moodSubtitle?.isEmpty == false ? moodSubtitle!.capitalized : activeMode)).font(.system(size: 11.5, weight: .medium)).foregroundStyle(vibeTint.opacity(0.82))
            }
        }
    }

    private var headerBar: some View {
        let vibeTint = SubcoreTheme.vibeColor(for: activeMode)
        let moodSubtitle = hub.snapshot?.insula?.endocrine?.emotionLabel
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return HStack(spacing: 12) {
            Button {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                composerFocused = false
                dismiss()
            } label: {
                Image(systemName: "chevron.left")
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(SubcoreTheme.fg.opacity(0.92))
                    .frame(width: 34, height: 34)
                    .background(Color.white.opacity(0.06), in: Circle())
                    .overlay(Circle().stroke(Color.white.opacity(0.10), lineWidth: 0.8))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Back to \(agentName)")

            let activeStories = hub.snapshot?.stories?.activeStories ?? []
            let unseenStories = hub.snapshot?.stories?.unseenCount ?? 0
            HStack(spacing: 10) {
                Button {
                    if !activeStories.isEmpty {
                        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                        composerFocused = false
                        showStoryViewer = true
                    }
                } label: {
                    ZStack {
                        if !activeStories.isEmpty {
                            StoryRingStrokeView(hasUnseen: unseenStories > 0, size: 39, unseenLineWidth: 2.2, seenLineWidth: 1.4, shadowRadius: 7)
                        } else {
                            Circle()
                                .stroke(
                                    AngularGradient(
                                        colors: [
                                            vibeTint.opacity(0.85),
                                            hub.agentBubbleColor.opacity(0.45),
                                            Color.white.opacity(0.14),
                                            vibeTint.opacity(0.85)
                                        ],
                                        center: .center
                                    ),
                                    lineWidth: isAgentThinking ? 1.8 : 1.2
                                )
                                .frame(width: 36, height: 36)
                                .shadow(color: vibeTint.opacity(isAgentThinking ? 0.45 : 0.20), radius: 7)
                        }

                        AgentAvatarView(
                            url: agentAvatarURL,
                            fallbackTint: vibeTint,
                            size: 31
                        )
                    }
                    .frame(width: 40, height: 40)
                }
                .buttonStyle(.plain)
                .disabled(activeStories.isEmpty)
                .accessibilityLabel(activeStories.isEmpty ? agentName : "Open \(agentName)'s Story")

                let allAgents = hub.switchableAgents
                if allAgents.count > 1 {
                    Menu {
                        Section("Switch Companion") {
                            ForEach(allAgents, id: \.id) { ag in
                                Button {
                                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                    composerFocused = false
                                    if let onSwitchAgent { onSwitchAgent(ag.id) } else { Task { await hub.switchActiveAgent(to: ag.id) } }
                                } label: {
                                    if ag.id == hub.activeAgentId { Label(ag.name, systemImage: "checkmark") } else { Text(ag.name) }
                                }
                            }
                        }
                        Divider()
                        Button {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            composerFocused = false
                            onOpenVibe()
                        } label: { Label("\(agentName) Details", systemImage: "sparkles") }
                    } label: {
                        agentHeaderLabel(showChevron: true, unseenStories: unseenStories, moodSubtitle: moodSubtitle, vibeTint: vibeTint)
                    }
                    .accessibilityLabel("Switch companion or view \(agentName) details")
                } else {
                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        composerFocused = false
                        onOpenVibe()
                    } label: {
                        agentHeaderLabel(showChevron: false, unseenStories: unseenStories, moodSubtitle: moodSubtitle, vibeTint: vibeTint)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Open \(agentName) details")
                }
            }

            Spacer()

            if hub.isConfigured {
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    composerFocused = false
                    showLiveVisionCall = true
                } label: {
                    Image(systemName: "video.fill")
                        .font(.system(size: 14.5, weight: .semibold))
                        .foregroundStyle(SubcoreTheme.fg.opacity(0.92))
                        .frame(width: 34, height: 34)
                        .background(Color.white.opacity(0.06), in: Circle())
                        .overlay(Circle().stroke(Color.white.opacity(0.10), lineWidth: 0.8))
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Start live video call with \(agentName)")
            }
        }
        .padding(.horizontal, 14)
        .padding(.top, 8)
        .padding(.bottom, 12)
        .background {
            ZStack(alignment: .topLeading) {
                // Solidified obsidian glass veil so scrolling bubbles never clash behind the title
                Rectangle()
                    .fill(.regularMaterial)
                    .opacity(0.85)
                LinearGradient(
                    stops: [
                        .init(color: SubcoreTheme.canvas.opacity(0.96), location: 0.0),
                        .init(color: SubcoreTheme.canvas.opacity(0.92), location: 0.84),
                        .init(color: SubcoreTheme.canvas.opacity(0.0), location: 1.0),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )
                RadialGradient(
                    colors: [vibeTint.opacity(0.16), .clear],
                    center: UnitPoint(x: 0.22, y: 0.45),
                    startRadius: 4,
                    endRadius: 150
                )
            }
            .ignoresSafeArea(.container, edges: .top)
        }
    }

    private var unconfiguredEmptyState: some View {
        VStack(spacing: 18) {
            Spacer()
            Image(SubcoreTheme.vibeAssetName(for: "Locked In"))
                .resizable()
                .scaledToFill()
                .frame(width: 112, height: 112)
                .clipShape(RoundedRectangle(cornerRadius: 24, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 24, style: .continuous)
                        .stroke(SubcoreTheme.hairline, lineWidth: 1)
                )

            VStack(spacing: 6) {
                Text("Connect Your Mac Hub")
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Text("Enter your Mac's Tailscale URL (e.g. https://your-mac.tailnet.ts.net) to sync live biometrics, vibes, and actuators.")
                    .font(.subheadline)
                    .foregroundStyle(SubcoreTheme.secondary)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 28)
            }

            Button {
                onOpenSettings()
            } label: {
                Text("Configure Hub URL")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 20)
                    .padding(.vertical, 11)
                    .background(SubcoreTheme.accent, in: Capsule())
            }
            Spacer()
        }
    }

    private var chatStream: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 6) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(agentName)
                            .font(.title3.weight(.semibold))
                            .foregroundStyle(SubcoreTheme.fg)
                        Text(hub.snapshot?.identity?.tagline ?? hub.snapshot?.policy.rationale ?? "Local-first companion — always learning in the background.")
                            .font(.subheadline)
                            .foregroundStyle(SubcoreTheme.secondary)
                    }
                    .padding(.top, 8)

                    if let err = hub.lastError, !hub.isConnected {
                        HStack(spacing: 8) {
                            Image(systemName: "wifi.exclamationmark")
                                .foregroundStyle(.orange)
                            Text(err)
                                .font(.caption)
                                .foregroundStyle(SubcoreTheme.secondary)
                            Spacer()
                            Button("Retry") {
                                Task { await hub.refreshSnapshot() }
                            }
                            .font(.caption.weight(.semibold))
                        }
                        .padding(12)
                        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 12))
                        .overlay(RoundedRectangle(cornerRadius: 12).stroke(SubcoreTheme.hairline, lineWidth: 1))
                    }

                    let messages = hub.combinedChatMessages

                    if hub.hasMoreChatHistory, let minId = messages.compactMap(\.id).min(), minId > 1 {
                        HStack {
                            Spacer()
                            Button {
                                Task { await hub.loadOlderChatMessages() }
                            } label: {
                                HStack(spacing: 6) {
                                    if hub.isLoadingOlderChat {
                                        ProgressView().controlSize(.mini)
                                    }
                                    Text(hub.isLoadingOlderChat ? "Loading…" : "Load older messages")
                                        .font(.caption.weight(.medium))
                                        .foregroundStyle(SubcoreTheme.secondary)
                                }
                                .padding(.horizontal, 14)
                                .padding(.vertical, 6)
                                .background(SubcoreTheme.card, in: Capsule())
                                .overlay(Capsule().stroke(SubcoreTheme.hairline, lineWidth: 1))
                            }
                            .disabled(hub.isLoadingOlderChat)
                            Spacer()
                        }
                        .padding(.bottom, 6)
                    }

                    ForEach(Array(messages.enumerated()), id: \.element.stableId) { idx, msg in
                        let prevMsg = idx > 0 ? messages[idx - 1] : nil
                        let nextMsg = idx + 1 < messages.count ? messages[idx + 1] : nil
                        let msgDate = ChatTimeFormatter.parse(msg.timestamp)
                        let prevDate = prevMsg.flatMap { ChatTimeFormatter.parse($0.timestamp) }
                        let nextDate = nextMsg.flatMap { ChatTimeFormatter.parse($0.timestamp) }
                        let showDivider = ChatTimeFormatter.shouldShowDivider(previous: prevDate, current: msgDate)
                        let nextShowsDivider = nextMsg != nil && ChatTimeFormatter.shouldShowDivider(previous: msgDate, current: nextDate)
                        let isFirstInGroup = showDivider || prevMsg?.role != msg.role
                        let isLastInGroup = nextShowsDivider || nextMsg?.role != msg.role

                        VStack(alignment: .leading, spacing: 6) {
                            if showDivider, let msgDate {
                                SubcoreTimeDividerView(date: msgDate, topPadding: 10, bottomPadding: 4)
                            }
                            messageRow(
                                msg,
                                date: msgDate,
                                showSenderLabel: isFirstInGroup,
                                showAvatar: isLastInGroup
                            )
                        }
                        .padding(.top, isFirstInGroup && idx > 0 ? 8 : 0)
                        .id(msg.stableId)
                    }

                    if shouldShowPendingOutgoing || hub.pendingOutgoingImage != nil || hub.pendingOutgoingImageData != nil {
                        let userBubbleBg = hub.agentBubbleColor
                        let userBubbleFg = userBubbleBg.contrastingForeground
                        HStack {
                            Spacer(minLength: 48)
                            VStack(alignment: .trailing, spacing: 6) {
                                if let img = hub.pendingOutgoingImage {
                                    Image(uiImage: img)
                                        .resizable()
                                        .scaledToFill()
                                        .frame(maxWidth: 220, maxHeight: 220)
                                        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                                }
                                if let pending = hub.pendingOutgoingMessage, !pending.isEmpty {
                                    Text(pending)
                                        .font(.system(size: 15.5 * hub.chatTextScale))
                                        .foregroundStyle(userBubbleFg)
                                        .padding(.horizontal, 14)
                                        .padding(.vertical, 10)
                                        .background(userBubbleBg, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                                }
                            }
                        }
                        .id("pending-outgoing")
                    }

                    if isChatTyping {
                        ImessageTypingIndicator(
                            avatarURL: agentAvatarURL,
                            fallbackTint: SubcoreTheme.vibeColor(for: activeMode)
                        )
                        .id("sending-indicator")
                    }

                    Color.clear
                        .frame(height: 10)
                        .id("bottom-anchor")
                        .onAppear { isNearBottom = true }
                        .onDisappear { isNearBottom = false }
                }
                .padding(.horizontal, 16)
                .padding(.top, 10)
                .padding(.bottom, 6)
            }
            .defaultScrollAnchor(.bottom)
            .simultaneousGesture(
                DragGesture(minimumDistance: 16, coordinateSpace: .local)
                    .onChanged { value in
                        let dx = value.translation.width
                        let dy = value.translation.height
                        if timestampAxisTracker.axisLock == 0 {
                            if dx < -14 && -dx > abs(dy) * 1.8 {
                                timestampAxisTracker.axisLock = 1
                            } else {
                                timestampAxisTracker.axisLock = -1
                            }
                        }
                        guard timestampAxisTracker.axisLock == 1 else { return }
                        if dx < 0 {
                            timestampReveal = min(58, max(0, -dx * 0.75))
                        } else if timestampReveal > 0 {
                            timestampReveal = max(0, timestampReveal - dx * 0.6)
                        }
                    }
                    .onEnded { _ in
                        timestampAxisTracker.axisLock = 0
                        guard timestampReveal > 0 else { return }
                        withAnimation(.spring(response: 0.28, dampingFraction: 0.85)) {
                            timestampReveal = 0
                        }
                    }
            )
            .scrollDismissesKeyboard(.interactively)
            .refreshable {
                await hub.refreshSnapshot()
            }
            .onAppear {
                if !(hub.snapshot?.chatHistory.isEmpty ?? true) {
                    didInitialScroll = true
                    DispatchQueue.main.async {
                        proxy.scrollTo("bottom-anchor", anchor: .bottom)
                    }
                }
            }
            .onChange(of: hub.activeAgentId) { _, _ in
                didInitialScroll = false
                isNearBottom = true
                if !(hub.snapshot?.chatHistory.isEmpty ?? true) {
                    didInitialScroll = true
                    DispatchQueue.main.async {
                        proxy.scrollTo("bottom-anchor", anchor: .bottom)
                    }
                }
            }
            .onChange(of: hub.snapshot?.chatHistory.last?.stableId) { oldLastId, newLastId in
                guard newLastId != nil else { return }
                let isInitialLoad = !didInitialScroll || oldLastId == nil
                let sentByUser = hub.snapshot?.chatHistory.last?.role == "user"
                if isInitialLoad {
                    didInitialScroll = true
                    DispatchQueue.main.async {
                        proxy.scrollTo("bottom-anchor", anchor: .bottom)
                    }
                } else if isNearBottom || hub.isSending || sentByUser {
                    withAnimation(.easeOut(duration: 0.22)) {
                        proxy.scrollTo("bottom-anchor", anchor: .bottom)
                    }
                }
            }
            .onChange(of: isChatTyping) { _, typing in
                guard typing, isNearBottom || hub.isSending else { return }
                DispatchQueue.main.async {
                    withAnimation(.easeOut(duration: 0.2)) {
                        proxy.scrollTo("bottom-anchor", anchor: .bottom)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func messageRow(_ msg: ChatMessage, date: Date?, showSenderLabel: Bool, showAvatar: Bool) -> some View {
        let clockLabel = date.map { ChatTimeFormatter.shortClock(for: $0) }
        let revealProgress = min(1.0, Double(timestampReveal / 48.0))
        let parsed = ChatMessageParseCache.parseDM(content: msg.content, isUser: msg.role == "user")

        messageRowBody(msg, parsed: parsed, showSenderLabel: showSenderLabel, showAvatar: showAvatar)
            .offset(x: -timestampReveal)
            .overlay(alignment: .trailing) {
                if let clockLabel, timestampReveal > 2 {
                    Text(clockLabel)
                        .font(.system(size: 11, weight: .medium))
                        .monospacedDigit()
                        .foregroundStyle(SubcoreTheme.faint)
                        .opacity(revealProgress)
                        .frame(width: 54, alignment: .trailing)
                        .offset(x: 54 - timestampReveal)
                }
            }
        .modifier(
            SubcoreSwipeToReplyModifier(enabled: msg.id != nil && parsed.peerDm == nil) {
                guard let mid = msg.id else { return }
                let senderLabel = msg.role == "user" ? "You" : agentName
                pendingReply = subcoreBuildReplyPreview(id: mid, sender: senderLabel, rawContent: msg.content)
                composerFocused = true
            }
        )
        .contextMenu {
            if let mid = msg.id {
                Section("React") {
                    ForEach(SubcoreQuickReactions, id: \.self) { emoji in
                        Button(emoji) {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            Task { await hub.reactToChatMessage(messageId: mid, emoji: emoji) }
                        }
                    }
                }
                Button {
                    let senderLabel = msg.role == "user" ? "You" : agentName
                    pendingReply = subcoreBuildReplyPreview(id: mid, sender: senderLabel, rawContent: msg.content)
                    composerFocused = true
                } label: {
                    Label("Reply", systemImage: "arrowshape.turn.up.left")
                }
            }
            let copyable = subcorePlainSnippet(msg.content, maxLen: 2000)
            if !copyable.isEmpty {
                Button {
                    UIPasteboard.general.string = copyable
                } label: {
                    Label("Copy", systemImage: "doc.on.doc")
                }
            }
        }
    }

    @ViewBuilder
    private func peerDmCardView(_ meta: PeerDmMetadata, bodyText: String) -> some View {
        let isLight = colorScheme == .light
        let accent = Color(hexString: meta.peerAccent ?? "#38bdf8")
        let peerName = meta.peerName ?? meta.peerId ?? "Peer"
        let isIncoming = (meta.direction ?? "in") != "out"
        let livePeer = hub.agents.first(where: { $0.id == meta.peerId })
        let avPath = livePeer?.avatarUrl ?? meta.peerAvatarUrl
        let avURL = avPath.flatMap { hub.resolvedAssetURL($0, ownerAgentId: meta.peerId) }

        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                AgentAvatarView(url: avURL, fallbackTint: accent, size: 24)
                HStack(spacing: 4) {
                    Text(isIncoming ? "Direct message from" : "Direct message to")
                        .font(.caption.weight(.medium))
                        .foregroundStyle(SubcoreTheme.secondary)
                    Text(peerName)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(accent)
                }
                Spacer()
                if let pid = meta.peerId, !pid.isEmpty {
                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        Task { await hub.switchActiveAgent(to: pid) }
                    } label: {
                        Image(systemName: "arrow.right")
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(SubcoreTheme.fg)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 4)
                            .background(SubcoreTheme.chipFill, in: Capsule())
                    }
                    .buttonStyle(.plain)
                }
            }
            Group {
                if let md = SubcoreMarkdownCache.attributedString(for: bodyText) {
                    Text(md)
                } else {
                    Text(bodyText)
                }
            }
                .font(.system(size: 14.5 * hub.chatTextScale))
                .foregroundStyle(SubcoreTheme.fg)
                .tint(isLight ? SubcoreTheme.accent : Color(hex: 0x7DD3FC))
                .fixedSize(horizontal: false, vertical: true)
                .padding(.leading, 32)
                .environment(\.openURL, OpenURLAction { url in
                    guard let action = SubcoreSandboxLinkHelper.parseLinkAction(from: url) else {
                        return .systemAction
                    }
                    handleSandboxLink(action, ownerAgentId: meta.peerId)
                    return .handled
                })
        }
        .padding(13)
        .background {
            if isLight {
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .fill(SubcoreTheme.card)
            } else {
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .fill(
                        LinearGradient(
                            colors: [accent.opacity(0.14), Color(hex: 0x14141C)],
                            startPoint: .topLeading,
                            endPoint: .bottomTrailing
                        )
                    )
            }
        }
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .stroke(accent.opacity(isLight ? 0.30 : 0.32), lineWidth: 1)
        )
    }

    @ViewBuilder
    private func messageRowBody(_ msg: ChatMessage, parsed: ParsedDMMessage, showSenderLabel: Bool, showAvatar: Bool) -> some View {
        if let peerDm = parsed.peerDm {
            peerDmCardView(peerDm.meta, bodyText: peerDm.body)
        } else if msg.role == "user" {
            HStack {
                Spacer(minLength: 52)
                VStack(alignment: .trailing, spacing: 6) {
                    if let quote = msg.replyPreview {
                        SubcoreQuotedReplyChip(preview: quote, agentName: agentName, alignTrailing: true)
                    }
                    if let storyRef = parsed.story {
                        storyReplyCardView(storyRef)
                    }
                    ForEach(parsed.images) { mediaItem in
                        SubcoreChatMediaButton(item: mediaItem, maxDim: 230, activeMedia: $activeMedia)
                    }
                    if !parsed.cleaned.isEmpty {
                        SubcoreMessageTextBubble(
                            text: parsed.cleaned,
                            isUser: true,
                            userColor: hub.agentBubbleColor,
                            textScale: hub.chatTextScale,
                            mentionParticipants: hub.mentionParticipants(),
                            onOpenSandboxLink: { action in
                                handleSandboxLink(action, ownerAgentId: nil)
                            }
                        )
                    }
                    if !msg.reactions.isEmpty, let mid = msg.id {
                        SubcoreReactionsBar(reactions: msg.reactions, alignTrailing: true) { emoji in
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            Task { await hub.reactToChatMessage(messageId: mid, emoji: emoji) }
                        }
                    }
                }
            }
        } else {
            let cleaned = parsed.cleaned
            let bskyCards = parsed.bskyCards
            let actionCards = parsed.actions
            let sandboxPaths = parsed.sandboxPaths
            let hasPrimaryContent = !cleaned.isEmpty || !parsed.images.isEmpty || !bskyCards.isEmpty
            let avatarSize: CGFloat = 26
            let avatarGap: CGFloat = 8
            let belowBubbleInset = avatarSize + avatarGap

            VStack(alignment: .leading, spacing: 6) {
                HStack(alignment: .bottom, spacing: avatarGap) {
                    if showAvatar {
                        AgentAvatarView(
                            url: agentAvatarURL,
                            fallbackTint: SubcoreTheme.vibeColor(for: activeMode),
                            size: avatarSize
                        )
                    } else {
                        Color.clear.frame(width: avatarSize, height: 1)
                    }

                    VStack(alignment: .leading, spacing: 6) {
                        if showSenderLabel {
                            Text(agentName)
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(SubcoreTheme.secondary)
                                .padding(.leading, 4)
                        }

                        if let quote = msg.replyPreview {
                            SubcoreQuotedReplyChip(preview: quote, agentName: agentName, alignTrailing: false)
                        }

                        if !cleaned.isEmpty {
                            SubcoreMessageTextBubble(
                                text: cleaned,
                                isUser: false,
                                userColor: hub.agentBubbleColor,
                                textScale: hub.chatTextScale,
                                mentionParticipants: hub.mentionParticipants(),
                                onOpenSandboxLink: { action in
                                    handleSandboxLink(action, ownerAgentId: hub.activeAgentId)
                                }
                            )
                        }

                        ForEach(parsed.images) { mediaItem in
                            SubcoreChatMediaButton(item: mediaItem, maxDim: 270, activeMedia: $activeMedia)
                        }

                        ForEach(bskyCards) { card in
                            blueskyPostCardView(card)
                        }

                        if !hasPrimaryContent && !actionCards.isEmpty {
                            VStack(alignment: .leading, spacing: 6) {
                                ForEach(Array(actionCards.enumerated()), id: \.offset) { _, action in
                                    SubcoreActionCardChip(action: action, onOpenSandboxURL: { activeSandbox = SandboxTarget(title: $0, url: $1) })
                                }
                            }
                            .padding(.top, 2)
                        }
                    }

                    Spacer(minLength: 40)
                }

                if hasPrimaryContent && !actionCards.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(Array(actionCards.enumerated()), id: \.offset) { _, action in
                            SubcoreActionCardChip(action: action, onOpenSandboxURL: { activeSandbox = SandboxTarget(title: $0, url: $1) })
                        }
                    }
                    .padding(.top, 2)
                    .padding(.leading, belowBubbleInset)
                    .padding(.trailing, 40)
                }

                if !sandboxPaths.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(sandboxPaths, id: \.self) { path in
                                if let url = hub.resolvedAssetURL(path) {
                                    let label = path.replacingOccurrences(of: "/sandbox/", with: "")
                                    Button {
                                        activeSandbox = SandboxTarget(title: label, url: url)
                                    } label: {
                                        Label("Play \(label)", systemImage: "play.circle.fill")
                                            .font(.caption.weight(.semibold))
                                            .foregroundStyle(Color(hex: 0x6EE7B7))
                                            .padding(.horizontal, 11)
                                            .padding(.vertical, 6)
                                            .background(Color(hex: 0x10B981).opacity(0.16), in: Capsule())
                                            .overlay(Capsule().stroke(Color(hex: 0x10B981).opacity(0.32), lineWidth: 1))
                                    }
                                }
                            }
                        }
                    }
                    .padding(.top, 2)
                    .padding(.leading, belowBubbleInset)
                    .padding(.trailing, 40)
                }

                if !msg.reactions.isEmpty, let mid = msg.id {
                    SubcoreReactionsBar(reactions: msg.reactions, alignTrailing: false) { emoji in
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        Task { await hub.reactToChatMessage(messageId: mid, emoji: emoji) }
                    }
                    .padding(.leading, belowBubbleInset)
                    .padding(.trailing, 40)
                }
            }
        }
    }

    @ViewBuilder
    private func storyReplyCardView(_ story: StoryReplyCardPayload) -> some View {
        let accent = SubcoreTheme.storyMoodColor(for: story.moodColor, default: Color(hex: 0xA78BFA))
        let hasActiveStories = !(hub.snapshot?.stories?.activeStories.isEmpty ?? true)

        VStack(alignment: .trailing, spacing: 4) {
            HStack(spacing: 4) {
                Image(systemName: "sparkles")
                    .font(.system(size: 9.5, weight: .semibold))
                    .foregroundStyle(accent)
                Text("Replied to \(agentName)'s story")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(SubcoreTheme.secondary)
            }
            .padding(.trailing, 4)

            Button {
                if hasActiveStories {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    composerFocused = false
                    showStoryViewer = true
                }
            } label: {
                HStack(spacing: 10) {
                    RoundedRectangle(cornerRadius: 2, style: .continuous)
                        .fill(accent)
                        .frame(width: 3)

                    VStack(alignment: .leading, spacing: 3) {
                        if let title = story.title, !title.isEmpty {
                            Text(title)
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(accent)
                                .lineLimit(1)
                        }
                        Text(story.caption)
                            .font(.system(size: 12.5))
                            .foregroundStyle(SubcoreTheme.fg.opacity(0.88))
                            .lineLimit(3)
                            .multilineTextAlignment(.leading)
                    }

                    if let mediaPath = story.mediaPath, let url = hub.resolvedAssetURL(mediaPath) {
                        AsyncImage(url: url) { phase in
                            if case .success(let img) = phase {
                                img.resizable().scaledToFill()
                                    .frame(width: 44, height: 56)
                                    .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                            }
                        }
                    }
                }
                .padding(.horizontal, 11)
                .padding(.vertical, 9)
                .frame(maxWidth: 260, alignment: .leading)
                .background {
                    ZStack(alignment: .topLeading) {
                        Color(hex: 0x14151F)
                        RadialGradient(
                            colors: [accent.opacity(0.18), .clear],
                            center: .topLeading,
                            startRadius: 2,
                            endRadius: 120
                        )
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 15, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 15, style: .continuous)
                        .stroke(accent.opacity(0.28), lineWidth: 1)
                )
            }
            .buttonStyle(.plain)
            .disabled(!hasActiveStories)
        }
    }

    private func blueskyPostCardView(_ card: BskyPostCardPayload) -> some View {
        let handle = card.handle.trimmingCharacters(in: CharacterSet(charactersIn: "@"))
        let ownHandle = (hub.bluesky?.handle ?? "").trimmingCharacters(in: CharacterSet(charactersIn: "@")).lowercased()
        let isSelf = (card.isSelf ?? true) && (!ownHandle.isEmpty ? handle.lowercased() == ownHandle : true)
        let displayName = isSelf ? agentName : (card.authorName ?? String(handle.split(separator: ".").first ?? Substring(handle)))
        let urlStr = card.url ?? "https://bsky.app/profile/\(handle)"

        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 9) {
                if isSelf {
                    AgentAvatarView(
                        url: agentAvatarURL,
                        fallbackTint: Color(hex: 0x0085FF),
                        size: 30
                    )
                } else {
                    ZStack {
                        Circle()
                            .fill(Color(hex: 0x0085FF).opacity(0.22))
                            .frame(width: 30, height: 30)
                        Circle()
                            .stroke(Color(hex: 0x38BDF8).opacity(0.45), lineWidth: 1)
                            .frame(width: 30, height: 30)
                        Text(String(handle.prefix(1)).uppercased())
                            .font(.caption.weight(.bold))
                            .foregroundStyle(Color(hex: 0xBAE6FD))
                    }
                }
                VStack(alignment: .leading, spacing: 1) {
                    Text(displayName)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.white)
                    Text("@\(handle)")
                        .font(.caption)
                        .foregroundStyle(Color(hex: 0x7DD3FC))
                }
                Spacer()
                HStack(spacing: 4) {
                    Image(systemName: isSelf ? "paperplane.fill" : "arrowshape.turn.up.right.fill")
                        .font(.system(size: 10, weight: .semibold))
                    Text("Bluesky")
                        .font(.caption2.weight(.semibold))
                }
                .foregroundStyle(Color(hex: 0xBAE6FD))
                .padding(.horizontal, 9)
                .padding(.vertical, 4)
                .background(Color(hex: 0x0085FF).opacity(0.24), in: Capsule())
                .overlay(Capsule().stroke(Color(hex: 0x38BDF8).opacity(0.45), lineWidth: 1))
            }

            Text(card.text)
                .font(.system(size: 15.5))
                .lineSpacing(3)
                .foregroundStyle(Color(hex: 0xF1F5F9))
                .textSelection(.enabled)

            Divider().overlay(Color.white.opacity(0.08))

            HStack {
                Text(isSelf ? "Live on the open web" : "Shared from Bluesky")
                    .font(.caption2)
                    .foregroundStyle(Color(hex: 0x7DD3FC).opacity(0.75))
                Spacer()
                if let url = URL(string: urlStr) {
                    Link(destination: url) {
                        HStack(spacing: 3) {
                            Text("Open on Bluesky")
                            Image(systemName: "arrow.up.right")
                                .font(.system(size: 10, weight: .semibold))
                        }
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color(hex: 0x38BDF8))
                    }
                }
            }
        }
        .padding(14)
        .background(
            LinearGradient(
                colors: isSelf ? [
                    Color(hex: 0x0085FF).opacity(0.20),
                    Color(hex: 0x0F1524),
                    Color(hex: 0x0C101A),
                ] : [
                    Color(hex: 0x0EA5E9).opacity(0.14),
                    Color(hex: 0x131620),
                    Color(hex: 0x0D0F16),
                ],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            ),
            in: RoundedRectangle(cornerRadius: 18, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .stroke(Color(hex: 0x38BDF8).opacity(0.34), lineWidth: 1)
        )
        .shadow(color: Color(hex: 0x0085FF).opacity(0.18), radius: 12, x: 0, y: 6)
    }

    private func handleSandboxLink(_ action: SandboxLinkAction, ownerAgentId: String?) {
        subcoreDispatchSandboxLink(
            action,
            ownerAgentId: ownerAgentId,
            hub: hub,
            sandbox: &activeSandbox,
            media: &activeMedia,
            file: &activeFile
        )
    }

    private var composerBar: some View {
        ZStack(alignment: .topLeading) {
            // Snapchat-style peeking PFP behind the top rim of the chat box when present / thinking
            // (yields cleanly to the FlowStudioCard orb while a studio session is active)
            if hub.isConnected && !isStudioActive {
                peekingAgentAvatar
                    .padding(.leading, 22)
                    .offset(y: isAgentThinking ? -23 : -15)
                    .animation(.spring(response: 0.42, dampingFraction: 0.68), value: isAgentThinking)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
                    .zIndex(0)
            }

            let canSend = (!draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || pendingImageData != nil) && !hub.isSending

            SubcoreComposerPill(
                placeholder: "Message \(agentName)…",
                draft: $draft,
                isFocused: $composerFocused,
                canSend: canSend,
                accentColor: hub.agentBubbleColor,
                textScale: hub.chatTextScale,
                isHighlighted: isAgentThinking,
                mentionParticipants: hub.mentionParticipants(),
                onSubmit: submit,
                leading: {
                    SubcorePhotoPickerButton(
                        selection: $selectedPhotoItem,
                        hasAttachment: pendingImageData != nil,
                        accentColor: hub.agentBubbleColor,
                        accessibilityLabel: "Share a photo"
                    )
                },
                idleTrailing: {
                    if hub.isConfigured {
                        Button {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            composerFocused = false
                            showVoiceSheet = true
                        } label: {
                            Image(systemName: "waveform")
                                .font(.system(size: 14.5, weight: .semibold))
                                .foregroundStyle(SubcoreTheme.accent)
                                .frame(width: 34, height: 34)
                                .background(SubcoreTheme.accent.opacity(0.16), in: Circle())
                        }
                        .accessibilityLabel("Start hands-free voice session")
                    }
                }
            )
            .zIndex(1)
        }
        .padding(.horizontal, 12)
        .padding(.top, (hub.isConnected && !isStudioActive) ? 14 : 4)
        .padding(.bottom, 2)
        .animation(.spring(response: 0.35, dampingFraction: 0.78), value: hub.isConnected)
    }

    private var peekingAgentAvatar: some View {
        PeekingAgentAvatarView(
            avatarURL: agentAvatarURL,
            fallbackTint: SubcoreTheme.vibeColor(for: activeMode),
            accentColor: hub.agentBubbleColor,
            isThinking: isAgentThinking
        )
        .onTapGesture {
            UIImpactFeedbackGenerator(style: .soft).impactOccurred()
        }
    }

    private func submit() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let replyTargetId = pendingReply?.id
        if let imgData = pendingImageData {
            let preview = pendingImage
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            draft = ""
            pendingImageData = nil
            pendingImage = nil
            pendingReply = nil
            Task {
                await hub.sendImageMessage(
                    imageData: imgData,
                    previewImage: preview,
                    mimeType: "image/jpeg",
                    caption: text.isEmpty ? nil : text,
                    replyToId: replyTargetId
                )
            }
            return
        }
        guard !text.isEmpty else { return }
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        draft = ""
        pendingReply = nil
        Task { await hub.sendChatOrCommand(text, replyToId: replyTargetId) }
    }
}

/// GPU-driven peeking avatar pill (zero TimelineView ticks, zero ScrollView safeAreaInset invalidations).
private struct PeekingAgentAvatarView: View {
    let avatarURL: URL?
    let fallbackTint: Color
    let accentColor: Color
    let isThinking: Bool

    @State private var bobPhase = false

    var body: some View {
        ZStack(alignment: .topTrailing) {
            AgentAvatarView(
                url: avatarURL,
                fallbackTint: fallbackTint,
                size: 40
            )
            .overlay(
                Circle().stroke(
                    isThinking ? accentColor : Color.white.opacity(0.22),
                    lineWidth: isThinking ? 1.8 : 1.1
                )
            )
            .shadow(color: (isThinking ? accentColor : .black).opacity(0.45), radius: 8, y: 2)

            Circle()
                .fill(isThinking ? accentColor : Color(hex: 0x34D399))
                .frame(width: 9, height: 9)
                .overlay(Circle().stroke(SubcoreTheme.canvas, lineWidth: 1.5))
                .offset(x: 1, y: 1)
        }
        .rotationEffect(.degrees(bobPhase ? (isThinking ? 4.5 : 1.6) : (isThinking ? -4.5 : -1.6)))
        .offset(y: bobPhase ? (isThinking ? -2.4 : -1.0) : (isThinking ? 2.4 : 1.0))
        .animation(
            .easeInOut(duration: isThinking ? 0.72 : 1.85).repeatForever(autoreverses: true),
            value: bobPhase
        )
        .task(id: isThinking) {
            bobPhase = false
            await Task.yield()
            bobPhase = true
        }
    }
}

private enum ChatRegex {
    static let storyReplyStructured = try? NSRegularExpression(pattern: #"\[\[story_reply:(\{[^\n]*?\})\]\]"#, options: [])
    static let storyReplyLegacy = try? NSRegularExpression(pattern: #"^\(replying to your story:\s*"([\s\S]*?)"\)\s*"#, options: [.caseInsensitive])
    static let inlineImageMarker = try? NSRegularExpression(pattern: #"\[\[image:(/(?:gallery|sandbox)/[A-Za-z0-9._\-/]+)\]\]"#, options: [.caseInsensitive])
    static let markdownLinkedImage = try? NSRegularExpression(pattern: #"\[!\[[^\]]*\]\((/(?:gallery|sandbox)/[A-Za-z0-9._\-/]+\.(?:png|jpe?g|webp|gif|svg))\)\]\([^)]+\)"#, options: [.caseInsensitive])
    static let markdownStandaloneImage = try? NSRegularExpression(pattern: #"!\[[^\]]*\]\((/(?:gallery|sandbox)/[A-Za-z0-9._\-/]+\.(?:png|jpe?g|webp|gif|svg))\)"#, options: [.caseInsensitive])
    static let inlineSvgBlock = try? NSRegularExpression(pattern: #"(?:```(?:svg|xml|html)?\s*)?(<svg\b[\s\S]*?</svg>)(?:\s*```)?"#, options: [.caseInsensitive])
    static let bskyPost = try? NSRegularExpression(pattern: #"\[\[bsky_post:(\{[^\n]*?\})\]\]"#, options: [])
    static let fencedActionCard = try? NSRegularExpression(pattern: #"```[ \t]*action_card[ \t]*\r?\n([\s\S]*?)```"#, options: [.caseInsensitive])
    static let collapseBlankLines = try? NSRegularExpression(pattern: #"\n{3,}"#, options: [])
    static let trailingIncompleteActionCard = try? NSRegularExpression(pattern: #"\[\[action_card:[\s\S]*$"#, options: [.caseInsensitive])
    static let anyDoubleBracketMarker = try? NSRegularExpression(pattern: #"\[\[[^\]]+\]\]"#, options: [])
    static let salvagedActionCardTitle = try? NSRegularExpression(pattern: #""title"\s*:\s*("((?:\\.|[^"\\])+)")"#, options: [])
}

private let subcoreJSONDecoder = SubcoreJSON.decoder

private struct ParsedDMMessage {
    let peerDm: (meta: PeerDmMetadata, body: String)?
    let story: StoryReplyCardPayload?
    let images: [ExtractedChatMedia]
    let bskyCards: [BskyPostCardPayload]
    let actions: [ActionCardPayload]
    let sandboxPaths: [String]
    let cleaned: String
}

private struct ParsedBackchannelMessage {
    let paths: [String]
    let actions: [ActionCardPayload]
    let cleaned: String
}

private final class ParsedDMBox {
    let value: ParsedDMMessage
    init(_ value: ParsedDMMessage) { self.value = value }
}

private final class ParsedBackchannelBox {
    let value: ParsedBackchannelMessage
    init(_ value: ParsedBackchannelMessage) { self.value = value }
}

private enum ChatMessageParseCache {
    private static let dmCache: NSCache<NSString, ParsedDMBox> = {
        let c = NSCache<NSString, ParsedDMBox>()
        c.countLimit = 400
        return c
    }()

    private static let backchannelCache: NSCache<NSString, ParsedBackchannelBox> = {
        let c = NSCache<NSString, ParsedBackchannelBox>()
        c.countLimit = 400
        return c
    }()

    private static func peel<T>(_ regex: NSRegularExpression?, from text: inout String, makeItem: (String) -> T?) -> [T] {
        guard let regex else { return [] }
        let ns = text as NSString
        let matches = regex.matches(in: text, range: NSRange(location: 0, length: ns.length))
        guard !matches.isEmpty else { return [] }
        var found: [T] = []
        let mutable = NSMutableString(string: text)
        for m in matches.reversed() {
            if m.numberOfRanges >= 2, let item = makeItem(ns.substring(with: m.range(at: 1))) {
                found.insert(item, at: 0)
            }
            mutable.replaceCharacters(in: m.range, with: "")
        }
        text = mutable as String
        return found
    }

    fileprivate static func extractPeerDmMeta(from raw: String) -> (meta: PeerDmMetadata, body: String)? {
        let prefix = "[[peer_dm:"
        guard raw.hasPrefix(prefix), let endRange = raw.range(of: "]]") else { return nil }
        let jsonStr = String(raw[raw.index(raw.startIndex, offsetBy: prefix.count)..<endRange.lowerBound])
        guard let data = jsonStr.data(using: .utf8),
              let meta = try? subcoreJSONDecoder.decode(PeerDmMetadata.self, from: data)
        else { return nil }
        let body = String(raw[endRange.upperBound...]).trimmingCharacters(in: .whitespacesAndNewlines)
        return (meta, body)
    }

    fileprivate static func extractStoryReply(from raw: String) -> (cleaned: String, story: StoryReplyCardPayload?) {
        if raw.contains("[[story_reply:"), let regex = ChatRegex.storyReplyStructured {
            let ns = raw as NSString
            if let m = regex.firstMatch(in: raw, range: NSRange(location: 0, length: ns.length)), m.numberOfRanges >= 2 {
                let jsonStr = ns.substring(with: m.range(at: 1))
                if let data = jsonStr.data(using: .utf8),
                   let payload = try? subcoreJSONDecoder.decode(StoryReplyCardPayload.self, from: data) {
                    let mutable = NSMutableString(string: raw)
                    mutable.replaceCharacters(in: m.range, with: "")
                    return ((mutable as String).trimmingCharacters(in: .whitespacesAndNewlines), payload)
                }
            }
        }
        if raw.hasPrefix("("), let regex = ChatRegex.storyReplyLegacy {
            let ns = raw as NSString
            if let m = regex.firstMatch(in: raw, range: NSRange(location: 0, length: ns.length)), m.numberOfRanges >= 2 {
                let caption = ns.substring(with: m.range(at: 1))
                let rest = ns.substring(from: m.range.location + m.range.length)
                    .trimmingCharacters(in: .whitespacesAndNewlines)
                let payload = StoryReplyCardPayload(
                    id: nil, kind: "story", title: nil, caption: caption, mediaPath: nil, moodColor: "#A78BFA"
                )
                return (rest, payload)
            }
        }
        return (raw, nil)
    }

    fileprivate static func extractChatImages(from raw: String) -> (cleaned: String, images: [ExtractedChatMedia]) {
        guard raw.contains("[[image:") || raw.contains("![") || raw.contains("<svg") || raw.contains("<SVG") else {
            return (raw.trimmingCharacters(in: .whitespacesAndNewlines), [])
        }
        var text = raw
        var images: [ExtractedChatMedia] = []
        images.append(contentsOf: peel(ChatRegex.inlineImageMarker, from: &text) { .assetPath($0) })
        images.append(contentsOf: peel(ChatRegex.markdownLinkedImage, from: &text) { .assetPath($0) })
        images.append(contentsOf: peel(ChatRegex.markdownStandaloneImage, from: &text) { .assetPath($0) })
        images.append(contentsOf: peel(ChatRegex.inlineSvgBlock, from: &text) { .inlineSVG($0) })
        return (text.trimmingCharacters(in: .whitespacesAndNewlines), images)
    }

    fileprivate static func extractBskyCards(from raw: String) -> (cleaned: String, cards: [BskyPostCardPayload]) {
        guard raw.contains("[[bsky_post:"), let regex = ChatRegex.bskyPost else {
            return (raw, [])
        }
        var text = raw
        let cards: [BskyPostCardPayload] = peel(regex, from: &text) { jsonStr -> BskyPostCardPayload? in
            guard let data = jsonStr.data(using: .utf8) else { return nil }
            return try? subcoreJSONDecoder.decode(BskyPostCardPayload.self, from: data)
        }
        return (text.trimmingCharacters(in: .whitespacesAndNewlines), cards)
    }

    private static func sanitizedDisplayText(_ raw: String) -> String {
        if let range = raw.range(of: "<sandbox_", options: .caseInsensitive) {
            let prefix = raw[..<range.lowerBound].trimmingCharacters(in: .whitespacesAndNewlines)
            return prefix.isEmpty ? "_(Sandbox snippet was truncated)_" : "\(prefix)\n\n_(Sandbox snippet was truncated)_"
        }
        return raw
    }

    static func parseDM(content: String, isUser: Bool) -> ParsedDMMessage {
        let key = "\(isUser ? "u" : "a"):\(content)" as NSString
        if let hit = dmCache.object(forKey: key) {
            return hit.value
        }
        let parsed: ParsedDMMessage
        if let peerDm = extractPeerDmMeta(from: content) {
            parsed = ParsedDMMessage(peerDm: peerDm, story: nil, images: [], bskyCards: [], actions: [], sandboxPaths: [], cleaned: peerDm.body)
        } else if isUser {
            let storyRes = extractStoryReply(from: content)
            let imgRes = extractChatImages(from: storyRes.cleaned)
            parsed = ParsedDMMessage(peerDm: nil, story: storyRes.story, images: imgRes.images, bskyCards: [], actions: [], sandboxPaths: [], cleaned: imgRes.cleaned)
        } else {
            let imgRes = extractChatImages(from: sanitizedDisplayText(content))
            let bskyRes = extractBskyCards(from: imgRes.cleaned)
            let actionRes = subcoreExtractActionCards(from: bskyRes.cleaned)
            let sandboxPaths = SubcoreSandboxLinkHelper.extractPlayableSandboxPaths(from: content)
            parsed = ParsedDMMessage(
                peerDm: nil,
                story: nil,
                images: imgRes.images,
                bskyCards: bskyRes.cards,
                actions: actionRes.actions,
                sandboxPaths: sandboxPaths,
                cleaned: actionRes.cleaned
            )
        }
        dmCache.setObject(ParsedDMBox(parsed), forKey: key)
        return parsed
    }

    static func parseBackchannel(content: String, isUser: Bool) -> ParsedBackchannelMessage {
        let key = "\(isUser ? "u" : "a"):\(content)" as NSString
        if let hit = backchannelCache.object(forKey: key) {
            return hit.value
        }
        var text = content
        var paths: [String] = []
        if content.contains("[[image:") || content.contains("![") {
            paths.append(contentsOf: peel(ChatRegex.inlineImageMarker, from: &text) { $0 })
            paths.append(contentsOf: peel(ChatRegex.markdownStandaloneImage, from: &text) { $0 })
        }
        let imgCleaned = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let parsed: ParsedBackchannelMessage
        if isUser {
            parsed = ParsedBackchannelMessage(paths: paths, actions: [], cleaned: imgCleaned)
        } else {
            let actionRes = subcoreExtractActionCards(from: imgCleaned)
            parsed = ParsedBackchannelMessage(paths: paths, actions: actionRes.actions, cleaned: actionRes.cleaned)
        }
        backchannelCache.setObject(ParsedBackchannelBox(parsed), forKey: key)
        return parsed
    }
}

enum ChatTimeFormatter {
    private static let parseCache: NSCache<NSString, NSDate> = {
        let c = NSCache<NSString, NSDate>()
        c.countLimit = 600
        return c
    }()
    private static let clockFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "h:mm a"
        return f
    }()

    private static let weekdayFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "EEEE"
        return f
    }()

    private static let monthDayFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "MMM d"
        return f
    }()

    static func parse(_ raw: String) -> Date? {
        guard !raw.isEmpty else { return nil }
        let key = raw as NSString
        if let hit = parseCache.object(forKey: key) {
            return hit as Date
        }
        guard let date = RelativeTimeFormatter.parseISO(raw) else { return nil }
        parseCache.setObject(date as NSDate, forKey: key)
        return date
    }

    static func shouldShowDivider(previous: Date?, current: Date?) -> Bool {
        guard let current else { return false }
        guard let previous else { return true }
        if !Calendar.current.isDate(previous, inSameDayAs: current) {
            return true
        }
        return abs(current.timeIntervalSince(previous)) >= 15 * 60
    }

    static func dividerParts(for date: Date) -> (lead: String, tail: String) {
        let cal = Calendar.current
        let clock = clockFormatter.string(from: date)
        if cal.isDateInToday(date) {
            return ("Today", clock)
        }
        if cal.isDateInYesterday(date) {
            return ("Yesterday", clock)
        }
        if let days = cal.dateComponents([.day], from: cal.startOfDay(for: date), to: cal.startOfDay(for: Date())).day,
           days >= 2 && days < 7 {
            return (weekdayFormatter.string(from: date), clock)
        }
        return (monthDayFormatter.string(from: date), "at \(clock)")
    }

    static func shortClock(for date: Date) -> String {
        clockFormatter.string(from: date)
    }
}

// MARK: - 100% Local Voice Mode (On-Device STT + Acoustic Voiceprint + Local Mac Hub Voice)

@MainActor
final class LocalVoiceSessionController: NSObject, ObservableObject, AVAudioPlayerDelegate {
    enum Phase: Equatable {
        case idle
        case listening
        case thinking
        case speaking
        case paused
    }

    @Published var phase: Phase = .idle
    @Published var audioLevel: Double = 0.08
    @Published var liveTranscript = ""
    @Published var lastReply = ""
    @Published var speakerBadge = "Voiceprint ready"
    @Published var errorMessage: String?

    var isListening: Bool { phase == .listening }
    var isThinking: Bool { phase == .thinking }
    var isSpeaking: Bool { phase == .speaking }

    private var sessionActive = false
    private weak var activeHub: HubClient?
    private let audioEngine = AVAudioEngine()
    private var recognitionRequest: SFSpeechAudioBufferRecognitionRequest?
    private var recognitionTask: SFSpeechRecognitionTask?
    private var silenceTimer: Timer?
    private var audioPlayer: AVAudioPlayer?
    private let pcmLock = NSLock()
    private var pcmSamples: [Int16] = []

    func startSession(hub: HubClient) {
        activeHub = hub
        sessionActive = true
        errorMessage = nil
        startListening()
    }

    func togglePauseOrInterrupt(hub: HubClient) {
        activeHub = hub
        switch phase {
        case .speaking:
            audioPlayer?.stop()
            sessionActive = true
            startListening()
        case .listening:
            let tx = liveTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
            if !tx.isEmpty {
                stopAndSend(hub: hub)
            } else {
                tearDownCapture()
                phase = .paused
            }
        case .paused, .idle:
            sessionActive = true
            startListening()
        case .thinking:
            break
        }
    }

    func stopAll() {
        sessionActive = false
        silenceTimer?.invalidate()
        silenceTimer = nil
        audioPlayer?.stop()
        audioPlayer = nil
        tearDownCapture()
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        phase = .idle
        audioLevel = 0.06
    }

    private func tearDownCapture() {
        silenceTimer?.invalidate()
        silenceTimer = nil
        if audioEngine.isRunning {
            audioEngine.stop()
        }
        audioEngine.inputNode.removeTap(onBus: 0)
        audioEngine.reset()
        recognitionRequest?.endAudio()
        recognitionTask?.cancel()
        recognitionRequest = nil
        recognitionTask = nil
    }

    private func startListening() {
        guard sessionActive else { return }
        errorMessage = nil
        audioPlayer?.stop()
        SFSpeechRecognizer.requestAuthorization { [weak self] auth in
            Task { @MainActor in
                guard let self, self.sessionActive else { return }
                guard auth == .authorized else {
                    self.errorMessage = "Enable Speech Recognition in iOS Settings for Voice Mode."
                    self.phase = .paused
                    return
                }
                self.beginAudioCapture()
            }
        }
    }

    private func beginAudioCapture() {
        guard sessionActive else { return }
        tearDownCapture()
        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.playAndRecord, mode: .default, options: [.defaultToSpeaker, .allowBluetoothHFP, .allowBluetoothA2DP])
            try session.setActive(true)
            if session.currentRoute.outputs.contains(where: { $0.portType == .builtInReceiver }) {
                try? session.overrideOutputAudioPort(.speaker)
            }

            pcmLock.lock()
            pcmSamples.removeAll(keepingCapacity: true)
            pcmLock.unlock()

            liveTranscript = ""
            let req = SFSpeechAudioBufferRecognitionRequest()
            req.shouldReportPartialResults = true
            self.recognitionRequest = req

            let inputNode = audioEngine.inputNode
            let hwFormat = inputNode.outputFormat(forBus: 0)
            let srcRate = max(8000.0, hwFormat.sampleRate)
            let strideRatio = srcRate / 16000.0

            inputNode.removeTap(onBus: 0)
            inputNode.installTap(onBus: 0, bufferSize: 2048, format: hwFormat) { [weak self] buffer, _ in
                req.append(buffer)
                guard let self, let channel = buffer.floatChannelData?[0] else { return }
                let frames = Int(buffer.frameLength)
                var downsampled: [Int16] = []
                var pos = 0.0
                var sumSq: Double = 0.0
                var count = 0
                while Int(pos) < frames {
                    let v = Double(channel[Int(pos)])
                    sumSq += v * v
                    count += 1
                    let s = max(-1.0, min(1.0, v))
                    downsampled.append(Int16(s * 32767.0))
                    pos += strideRatio
                }
                let rms = count > 0 ? sqrt(sumSq / Double(count)) : 0.0
                let norm = min(1.0, rms * 5.2)
                Task { @MainActor [weak self] in
                    guard let self, self.phase == .listening else { return }
                    self.audioLevel = self.audioLevel * 0.62 + norm * 0.38
                }
                self.pcmLock.lock()
                if self.pcmSamples.count < 16000 * 12 {
                    self.pcmSamples.append(contentsOf: downsampled)
                }
                self.pcmLock.unlock()
            }

            audioEngine.prepare()
            try audioEngine.start()
            phase = .listening

            if let recognizer = SFSpeechRecognizer(locale: Locale(identifier: "en-US")) {
                recognitionTask = recognizer.recognitionTask(with: req) { [weak self] result, err in
                    guard let self else { return }
                    Task { @MainActor in
                        guard self.phase == .listening, self.sessionActive else { return }
                        if let result {
                            let tx = result.bestTranscription.formattedString
                            if !tx.isEmpty {
                                self.liveTranscript = tx
                                self.armEndOfSpeechTimer()
                            }
                            if result.isFinal, let hub = self.activeHub, !tx.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                self.stopAndSend(hub: hub)
                            }
                        } else if err != nil, self.liveTranscript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                            // Quietly restart recognizer if iOS ended due to brief initial silence
                            try? await Task.sleep(nanoseconds: 280_000_000)
                            if self.sessionActive && self.phase == .listening {
                                self.beginAudioCapture()
                            }
                        }
                    }
                }
            }
        } catch {
            errorMessage = "Mic capture failed: \(error.localizedDescription)"
            phase = .paused
        }
    }

    private func armEndOfSpeechTimer() {
        silenceTimer?.invalidate()
        silenceTimer = Timer.scheduledTimer(withTimeInterval: 1.35, repeats: false) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, self.sessionActive, self.phase == .listening, let hub = self.activeHub else { return }
                let tx = self.liveTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
                if !tx.isEmpty {
                    self.stopAndSend(hub: hub)
                }
            }
        }
    }

    private func stopAndSend(hub: HubClient) {
        tearDownCapture()
        audioLevel = 0.14

        let tx = liveTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !tx.isEmpty else {
            if sessionActive { startListening() }
            return
        }

        pcmLock.lock()
        let samples = pcmSamples
        pcmSamples.removeAll()
        pcmLock.unlock()

        let pcmB64: String? = samples.count >= 4000 ? samples.withUnsafeBufferPointer { ptr in
            Data(buffer: ptr).base64EncodedString()
        } : nil

        phase = .thinking
        Task {
            do {
                let res = try await hub.sendVoiceTurn(
                    transcript: tx,
                    pcm16Base64: pcmB64,
                    voice: hub.selectedVoice
                )
                guard self.sessionActive else { return }
                lastReply = res.replyText
                if let spk = res.speaker {
                    let tag = spk.isNovel ? "New voice" : "\(Int((spk.similarity * 100).rounded()))% match"
                    speakerBadge = "\(spk.label) (\(tag))"
                }
                if let b64 = res.audioBase64, let audioData = Data(base64Encoded: b64) {
                    let session = AVAudioSession.sharedInstance()
                    try? session.setCategory(.playback, mode: .default, options: [])
                    try? session.setActive(true)
                    let player = try AVAudioPlayer(data: audioData)
                    player.volume = 1.0
                    player.delegate = self
                    player.isMeteringEnabled = true
                    player.prepareToPlay()
                    self.audioPlayer = player
                    self.phase = .speaking
                    player.play()
                } else {
                    self.startListening()
                }
            } catch {
                self.errorMessage = error.localizedDescription
                self.phase = .paused
            }
        }
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        Task { @MainActor [weak self] in
            guard let self, self.sessionActive else { return }
            try? await Task.sleep(nanoseconds: 220_000_000)
            if self.sessionActive {
                self.startListening()
            }
        }
    }
}

private struct VoicePlasmaOrbView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    let phase: LocalVoiceSessionController.Phase
    let level: Double

    var body: some View {
        let paused = reduceMotion || scenePhase != .active || phase == .paused || phase == .idle
        TimelineView(.animation(minimumInterval: 1.0 / 45.0, paused: paused)) { timeline in
            let t = timeline.date.timeIntervalSinceReferenceDate
            Canvas { context, size in
                let cx = size.width * 0.5
                let cy = size.height * 0.5
                let minDim = min(size.width, size.height)

                let baseHue: Double
                let energy: Double
                switch phase {
                case .listening:
                    baseHue = (188 + sin(t * 1.3) * 18) / 360.0
                    energy = min(1.0, max(0.16, level * 1.45 + 0.14))
                case .thinking:
                    baseHue = (268 + sin(t * 2.1) * 22) / 360.0
                    energy = 0.54 + 0.18 * sin(t * 4.2)
                case .speaking:
                    baseHue = (344 + sin(t * 2.7) * 26).truncatingRemainder(dividingBy: 360.0) / 360.0
                    energy = 0.52 + 0.34 * abs(sin(t * 6.8) * cos(t * 3.4))
                case .paused, .idle:
                    baseHue = 220.0 / 360.0
                    energy = 0.08
                }

                context.blendMode = .plusLighter

                // Outer luminous bloom
                let haloR = minDim * (0.37 + energy * 0.11)
                let haloRect = CGRect(x: cx - haloR, y: cy - haloR, width: haloR * 2, height: haloR * 2)
                let haloGrad = Gradient(colors: [
                    Color(hue: baseHue, saturation: 0.90, brightness: 0.95).opacity(0.50),
                    Color(hue: (baseHue + 0.08).truncatingRemainder(dividingBy: 1.0), saturation: 0.85, brightness: 0.85).opacity(0.20),
                    .clear,
                ])
                context.fill(
                    Path(ellipseIn: haloRect),
                    with: .radialGradient(haloGrad, center: CGPoint(x: cx, y: cy), startRadius: 4, endRadius: haloR)
                )

                // 4 harmonic liquid-plasma wave rings
                for ring in 0..<4 {
                    var path = Path()
                    let rBase = minDim * (0.20 + Double(ring) * 0.048 + energy * 0.045)
                    let steps = 72
                    let speed = (phase == .thinking ? 3.8 : 2.3) + Double(ring) * 0.8
                    let lobes = Double(3 + ring)
                    for i in 0...steps {
                        let a = (Double(i) / Double(steps)) * .pi * 2.0
                        let wave = sin(a * lobes + t * speed) * (4.0 + energy * 13.0)
                            + cos(a * (lobes - 1) - t * speed * 0.7) * (2.5 + energy * 6.0)
                        let r = rBase + wave
                        let pt = CGPoint(x: cx + cos(a) * r, y: cy + sin(a) * r)
                        if i == 0 { path.move(to: pt) } else { path.addLine(to: pt) }
                    }
                    path.closeSubpath()
                    let ringHue = (baseHue + Double(ring) * 0.045).truncatingRemainder(dividingBy: 1.0)
                    context.stroke(
                        path,
                        with: .color(Color(hue: ringHue, saturation: 0.88, brightness: 0.98).opacity(0.68 - Double(ring) * 0.13)),
                        lineWidth: 2.2 - Double(ring) * 0.35
                    )
                }

                // Bright liquid nucleus
                let coreR = minDim * (0.14 + energy * 0.065)
                let coreRect = CGRect(x: cx - coreR, y: cy - coreR, width: coreR * 2, height: coreR * 2)
                let coreGrad = Gradient(colors: [
                    Color.white.opacity(0.95),
                    Color(hue: baseHue, saturation: 0.78, brightness: 1.0).opacity(0.75),
                    .clear,
                ])
                context.fill(
                    Path(ellipseIn: coreRect),
                    with: .radialGradient(coreGrad, center: CGPoint(x: cx - 4, y: cy - 4), startRadius: 1, endRadius: coreR)
                )
            }
        }
    }
}

struct LocalVoiceSheetView: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss
    let agentName: String

    @StateObject private var voice = LocalVoiceSessionController()

    private var phaseLabel: String {
        switch voice.phase {
        case .listening: return "Listening"
        case .thinking: return "\(agentName) is thinking"
        case .speaking: return "\(agentName) is speaking"
        case .paused: return "Paused — tap orb to resume"
        case .idle: return "Starting voice session"
        }
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 22) {
                Spacer()

                Button {
                    UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                    voice.togglePauseOrInterrupt(hub: hub)
                } label: {
                    VoicePlasmaOrbView(phase: voice.phase, level: voice.audioLevel)
                        .frame(width: 228, height: 228)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(phaseLabel)

                VStack(spacing: 8) {
                    Text(phaseLabel)
                        .font(.headline)
                        .foregroundStyle(SubcoreTheme.fg)

                    Text(voice.speakerBadge)
                        .font(.caption.weight(.medium))
                        .foregroundStyle(Color(hex: 0x5EEAD4))
                }

                if !voice.liveTranscript.isEmpty && (voice.isListening || voice.isThinking) {
                    Text("“\(voice.liveTranscript)”")
                        .font(.body)
                        .foregroundStyle(SubcoreTheme.fg)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 24)
                }

                if !voice.lastReply.isEmpty {
                    Text(voice.lastReply)
                        .font(.callout)
                        .foregroundStyle(SubcoreTheme.secondary)
                        .multilineTextAlignment(.center)
                        .padding(14)
                        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
                        .padding(.horizontal, 20)
                }

                if let err = voice.errorMessage {
                    Text(err)
                        .font(.caption)
                        .foregroundStyle(.orange)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 24)
                }

                Spacer()

                HStack(spacing: 12) {
                    Menu {
                        ForEach(KokoroVoiceOption.all) { opt in
                            Button {
                                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                hub.selectedVoice = opt.id
                                Task { await hub.saveVoiceSetting(opt.id) }
                            } label: {
                                if hub.selectedVoice == opt.id {
                                    Label(opt.label, systemImage: "checkmark")
                                } else {
                                    Text(opt.label)
                                }
                            }
                        }
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: "person.wave.2.fill")
                                .font(.system(size: 13, weight: .semibold))
                            Text(KokoroVoiceOption.label(for: hub.selectedVoice))
                                .font(.subheadline.weight(.medium))
                            Image(systemName: "chevron.up.chevron.down")
                                .font(.system(size: 10, weight: .semibold))
                                .opacity(0.7)
                        }
                        .foregroundStyle(SubcoreTheme.fg)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 10)
                        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
                    }

                    Button {
                        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                        voice.stopAll()
                        dismiss()
                    } label: {
                        Text("End Session")
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(.white)
                            .padding(.horizontal, 20)
                            .padding(.vertical, 10)
                            .background(Color.red.opacity(0.82), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    }
                }
                .padding(.bottom, 16)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(SubcoreTheme.canvas.ignoresSafeArea())
            .navigationTitle(agentName)
            .navigationBarTitleDisplayMode(.inline)
            .onAppear {
                voice.startSession(hub: hub)
            }
            .onDisappear {
                voice.stopAll()
            }
        }
    }
}

// MARK: - Rich Chat Media Thumbnail (Raster + SVG) & Full-Screen Lightbox Viewer

private struct ChatMediaThumbnailView: View {
    let url: URL?
    let svgMarkup: String?
    let maxDim: CGFloat

    private var isSVG: Bool {
        svgMarkup != nil || url?.pathExtension.lowercased() == "svg"
    }

    private var isGIF: Bool {
        url?.pathExtension.lowercased() == "gif"
    }

    var body: some View {
        ZStack(alignment: .bottomTrailing) {
            if isSVG {
                SVGPreviewWebView(url: url, svgMarkup: svgMarkup, interactive: false)
                    .frame(width: maxDim, height: maxDim * 0.66)
                    .background(Color(hex: 0x11121A))
                    .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(Color.white.opacity(0.14), lineWidth: 1))
            } else if isGIF, let url {
                AnimatedGIFThumbView(url: url, maxDim: maxDim)
                    .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(Color.white.opacity(0.14), lineWidth: 1))
            } else if let url {
                AsyncImage(url: url) { phase in
                    switch phase {
                    case .success(let image):
                        image
                            .resizable()
                            .scaledToFit()
                            .frame(maxWidth: maxDim, maxHeight: maxDim)
                            .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(Color.white.opacity(0.14), lineWidth: 1))
                    case .failure:
                        VStack(spacing: 6) {
                            Image(systemName: "photo")
                                .font(.title3)
                                .foregroundStyle(SubcoreTheme.secondary)
                            Text("Tap to open")
                                .font(.caption2)
                                .foregroundStyle(SubcoreTheme.faint)
                        }
                        .frame(width: 180, height: 130)
                        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(Color.white.opacity(0.10), lineWidth: 1))
                    default:
                        RoundedRectangle(cornerRadius: 16, style: .continuous)
                            .fill(SubcoreTheme.card)
                            .frame(width: 180, height: 140)
                            .overlay(ProgressView().tint(SubcoreTheme.secondary))
                    }
                }
            }

            Image(systemName: "arrow.up.left.and.arrow.down.right")
                .font(.system(size: 10, weight: .bold))
                .foregroundStyle(.white.opacity(0.9))
                .padding(6)
                .background(Color.black.opacity(0.55), in: Circle())
                .padding(8)
        }
    }
}

private struct AnimatedGIFThumbView: View {
    private static let cache: NSCache<NSURL, UIImage> = {
        let c = NSCache<NSURL, UIImage>()
        c.countLimit = 24
        return c
    }()

    let url: URL
    let maxDim: CGFloat
    @State private var animatedImage: UIImage?
    @State private var failed = false

    var body: some View {
        let resolvedImage = Self.cache.object(forKey: url as NSURL) ?? animatedImage
        Group {
            if let img = resolvedImage {
                let sz = img.size
                let scale = min(maxDim / max(sz.width, 1), maxDim / max(sz.height, 1), 1.0)
                let w = max(90, sz.width * scale)
                let h = max(70, sz.height * scale)
                UIKitAnimatedImageView(image: img)
                    .frame(width: w, height: h)
            } else if failed {
                VStack(spacing: 6) {
                    Image(systemName: "photo")
                        .font(.title3)
                        .foregroundStyle(SubcoreTheme.secondary)
                    Text("Tap to open")
                        .font(.caption2)
                        .foregroundStyle(SubcoreTheme.faint)
                }
                .frame(width: 180, height: 130)
                .background(SubcoreTheme.card)
            } else {
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .fill(SubcoreTheme.card)
                    .frame(width: 180, height: 140)
                    .overlay(ProgressView().tint(SubcoreTheme.secondary))
            }
        }
        .task(id: url) {
            let key = url as NSURL
            if Self.cache.object(forKey: key) != nil || animatedImage != nil { return }
            do {
                let (data, _) = try await URLSession.shared.data(from: url)
                let decoded = await Task.detached(priority: .userInitiated) {
                    Self.decodeAnimatedGIF(data)
                }.value
                if let img = decoded {
                    Self.cache.setObject(img, forKey: key)
                    animatedImage = img
                } else {
                    failed = true
                }
            } catch {
                failed = true
            }
        }
    }

    private nonisolated static func decodeAnimatedGIF(_ data: Data) -> UIImage? {
        guard let src = CGImageSourceCreateWithData(data as CFData, nil) else {
            return UIImage(data: data)
        }
        let count = CGImageSourceGetCount(src)
        guard count > 1 else { return UIImage(data: data) }
        var frames: [UIImage] = []
        var totalDuration: Double = 0
        for i in 0..<min(count, 90) {
            guard let cg = CGImageSourceCreateImageAtIndex(src, i, nil) else { continue }
            var frameDelay = 0.08
            if let props = CGImageSourceCopyPropertiesAtIndex(src, i, nil) as? [CFString: Any],
               let gifProps = props[kCGImagePropertyGIFDictionary] as? [CFString: Any] {
                if let unclamped = gifProps[kCGImagePropertyGIFUnclampedDelayTime] as? Double, unclamped > 0.01 {
                    frameDelay = unclamped
                } else if let clamped = gifProps[kCGImagePropertyGIFDelayTime] as? Double, clamped > 0.01 {
                    frameDelay = clamped
                }
            }
            totalDuration += frameDelay
            frames.append(UIImage(cgImage: cg))
        }
        guard !frames.isEmpty else { return UIImage(data: data) }
        return UIImage.animatedImage(with: frames, duration: max(totalDuration, 0.25))
    }
}

private struct UIKitAnimatedImageView: UIViewRepresentable {
    let image: UIImage

    func makeUIView(context: Context) -> UIImageView {
        let iv = UIImageView(image: image)
        iv.contentMode = .scaleAspectFit
        iv.clipsToBounds = true
        iv.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        iv.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        return iv
    }

    func updateUIView(_ uiView: UIImageView, context: Context) {
        if uiView.image !== image {
            uiView.image = image
        }
    }
}

private struct SVGPreviewWebView: UIViewRepresentable {
    let url: URL?
    let svgMarkup: String?
    let interactive: Bool

    private static func wrapSVGHTML(_ inner: String, interactive: Bool) -> String {
        let pad = interactive ? "16px" : "8px"
        return """
        <!doctype html><html><head><meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=5,user-scalable=\(interactive ? "yes" : "no")">
        <style>
          * { box-sizing: border-box; }
          html, body {
            margin: 0; padding: \(pad);
            width: 100vw; height: 100vh;
            background: transparent;
            display: flex; align-items: center; justify-content: center;
            overflow: \(interactive ? "auto" : "hidden");
          }
          svg, img {
            width: 100%; height: auto;
            max-width: 100%; max-height: 100%;
            object-fit: contain;
            display: block;
          }
        </style></head><body>\(inner)</body></html>
        """
    }

    func makeUIView(context: Context) -> WKWebView {
        let webView = WKWebView()
        webView.isOpaque = false
        webView.backgroundColor = .clear
        webView.scrollView.backgroundColor = .clear
        webView.scrollView.isScrollEnabled = interactive
        webView.scrollView.minimumZoomScale = 1.0
        webView.scrollView.maximumZoomScale = interactive ? 4.0 : 1.0
        webView.isUserInteractionEnabled = interactive
        return webView
    }

    func updateUIView(_ webView: WKWebView, context: Context) {
        if let markup = svgMarkup, !markup.isEmpty {
            let key = "markup:\(markup.hashValue):\(interactive)"
            if context.coordinator.lastKey != key {
                context.coordinator.lastKey = key
                webView.loadHTMLString(Self.wrapSVGHTML(markup, interactive: interactive), baseURL: nil)
            }
        } else if let url {
            let key = "url:\(url.absoluteString):\(interactive)"
            if context.coordinator.lastKey != key {
                context.coordinator.lastKey = key
                let escaped = url.absoluteString.replacingOccurrences(of: "\"", with: "&quot;")
                webView.loadHTMLString(Self.wrapSVGHTML("<img src=\"\(escaped)\" />", interactive: interactive), baseURL: url.deletingLastPathComponent())
            }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }
    final class Coordinator { var lastKey: String = "" }
}

struct MediaLightboxView: View {
    let media: MediaTarget
    @Environment(\.dismiss) private var dismiss

    @State private var loadedImage: UIImage?
    @State private var loadedSVGMarkup: String?
    @State private var rawData: Data?
    @State private var scale: CGFloat = 1.0
    @State private var lastScale: CGFloat = 1.0
    @State private var offset: CGSize = .zero
    @State private var lastOffset: CGSize = .zero
    @State private var saveToast: String?
    @State private var showShareSheet = false

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()

            Group {
                if media.isSVG {
                    SVGPreviewWebView(
                        url: media.url,
                        svgMarkup: media.svgMarkup ?? loadedSVGMarkup,
                        interactive: true
                    )
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .padding(.top, 56)
                    .padding(.bottom, 16)
                    .padding(.horizontal, 12)
                } else if let uiImg = loadedImage {
                    Image(uiImage: uiImg)
                        .resizable()
                        .scaledToFit()
                        .scaleEffect(scale)
                        .offset(offset)
                        .gesture(
                            MagnificationGesture()
                                .onChanged { val in
                                    scale = max(1.0, min(4.0, lastScale * val))
                                }
                                .onEnded { _ in
                                    lastScale = scale
                                    if scale <= 1.02 {
                                        withAnimation(.spring(response: 0.25)) {
                                            scale = 1.0
                                            lastScale = 1.0
                                            offset = .zero
                                            lastOffset = .zero
                                        }
                                    }
                                }
                        )
                        .simultaneousGesture(
                            DragGesture()
                                .onChanged { val in
                                    if scale > 1.05 {
                                        offset = CGSize(
                                            width: lastOffset.width + val.translation.width,
                                            height: lastOffset.height + val.translation.height
                                        )
                                    } else if val.translation.height > 110 {
                                        dismiss()
                                    }
                                }
                                .onEnded { _ in
                                    lastOffset = offset
                                }
                        )
                        .onTapGesture(count: 2) {
                            withAnimation(.spring(response: 0.28, dampingFraction: 0.8)) {
                                if scale > 1.1 {
                                    scale = 1.0
                                    lastScale = 1.0
                                    offset = .zero
                                    lastOffset = .zero
                                } else {
                                    scale = 2.2
                                    lastScale = 2.2
                                }
                            }
                        }
                } else {
                    ProgressView()
                        .tint(.white)
                }
            }

            // Floating Top Controls Bar
            VStack {
                HStack(spacing: 12) {
                    Button {
                        dismiss()
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 15, weight: .bold))
                            .foregroundStyle(.white)
                            .frame(width: 36, height: 36)
                            .background(.ultraThinMaterial, in: Circle())
                    }

                    Spacer()

                    if !media.isSVG, loadedImage != nil {
                        Button {
                            saveToPhotos()
                        } label: {
                            HStack(spacing: 5) {
                                Image(systemName: "square.and.arrow.down")
                                    .font(.system(size: 13, weight: .semibold))
                                Text("Save")
                                    .font(.subheadline.weight(.semibold))
                            }
                            .foregroundStyle(.white)
                            .padding(.horizontal, 13)
                            .padding(.vertical, 8)
                            .background(.ultraThinMaterial, in: Capsule())
                        }
                    }

                    if loadedImage != nil || rawData != nil {
                        Button {
                            showShareSheet = true
                        } label: {
                            Image(systemName: "square.and.arrow.up")
                                .font(.system(size: 15, weight: .semibold))
                                .foregroundStyle(.white)
                                .frame(width: 36, height: 36)
                                .background(.ultraThinMaterial, in: Circle())
                        }
                    }
                }
                .padding(.horizontal, 16)
                .padding(.top, 12)

                if let toast = saveToast {
                    Text(toast)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 7)
                        .background(Color(hex: 0x10B981).opacity(0.92), in: Capsule())
                        .padding(.top, 8)
                        .transition(.opacity.combined(with: .move(edge: .top)))
                }

                Spacer()
            }
        }
        .task {
            if let markup = media.svgMarkup {
                loadedSVGMarkup = markup
                rawData = markup.data(using: .utf8)
            } else if let url = media.url, let (data, _) = try? await URLSession.shared.data(from: url) {
                rawData = data
                if media.isSVG {
                    loadedSVGMarkup = String(data: data, encoding: .utf8)
                } else if let img = await Task.detached(priority: .userInitiated, operation: { UIImage(data: data) }).value {
                    loadedImage = img
                }
            }
        }
        .sheet(isPresented: $showShareSheet) {
            if let img = loadedImage {
                ActivityShareSheet(items: [img])
            } else if let rawData {
                let tmp = FileManager.default.temporaryDirectory.appendingPathComponent(media.filename)
                let _ = try? rawData.write(to: tmp)
                ActivityShareSheet(items: [tmp])
            }
        }
    }

    private func saveToPhotos() {
        guard let img = loadedImage else { return }
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        PHPhotoLibrary.requestAuthorization(for: .addOnly) { status in
            if status == .authorized || status == .limited {
                PHPhotoLibrary.shared().performChanges({
                    PHAssetChangeRequest.creationRequestForAsset(from: img)
                }) { ok, err in
                    Task { @MainActor in
                        withAnimation {
                            saveToast = ok ? "Saved to Photos" : (err?.localizedDescription ?? "Save failed")
                        }
                        try? await Task.sleep(nanoseconds: 2_000_000_000)
                        withAnimation { saveToast = nil }
                    }
                }
            } else {
                Task { @MainActor in
                    withAnimation {
                        saveToast = "Enable Photos access in iOS Settings"
                    }
                    try? await Task.sleep(nanoseconds: 2_500_000_000)
                    withAnimation { saveToast = nil }
                }
            }
        }
    }
}

private struct ActivityShareSheet: UIViewControllerRepresentable {
    let items: [Any]

    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: items, applicationActivities: nil)
    }

    func updateUIViewController(_ uiViewController: UIActivityViewController, context: Context) {}
}

/// Global multi-agent Backchannel group chat room for iOS.
// MARK: - Shared Chat Composer & Message Bubble Components (reused by 1-on-1 DM & Backchannel)

private final class CachedMarkdownBox {
    let attributed: AttributedString
    init(_ attributed: AttributedString) { self.attributed = attributed }
}

private enum SubcoreMarkdownCache {
    private static let cache: NSCache<NSString, CachedMarkdownBox> = {
        let c = NSCache<NSString, CachedMarkdownBox>()
        c.countLimit = 300
        return c
    }()

    static func attributedString(
        for text: String,
        isUser: Bool = false,
        userForeground: Color = .white,
        userColorHex: String = "",
        fontSize: CGFloat = 15.5,
        mentionParticipants: [MentionParticipant] = []
    ) -> AttributedString? {
        let hasMentionsCandidate = !mentionParticipants.isEmpty && text.contains("@")
        let partSig = hasMentionsCandidate ? MentionParticipant.signature(for: mentionParticipants) : ""
        let cacheKey = "\(isUser ? "u" : "a")|\(userColorHex)|\(Int((fontSize * 10).rounded()))|\(partSig)|\(text)" as NSString
        if let hit = cache.object(forKey: cacheKey) {
            return hit.attributed
        }
        let base: AttributedString
        if isUser {
            if let userLinked = SubcoreSandboxLinkHelper.attributedUserText(text) {
                base = userLinked
            } else if hasMentionsCandidate {
                base = AttributedString(text)
            } else {
                return nil
            }
        } else {
            let linked = SubcoreSandboxLinkHelper.autoLinkMarkdown(text)
            guard let parsed = try? AttributedString(
                markdown: linked,
                options: AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
            ) else {
                return nil
            }
            base = parsed
        }
        let styled = hasMentionsCandidate
            ? MentionStyler.styledAttributedString(
                from: base,
                isUser: isUser,
                userForeground: userForeground,
                fontSize: fontSize,
                participants: mentionParticipants
            )
            : base
        cache.setObject(CachedMarkdownBox(styled), forKey: cacheKey)
        return styled
    }
}

struct SubcoreMessageTextBubble: View {
    let text: String
    let isUser: Bool
    let userColor: Color
    let textScale: Double
    var mentionParticipants: [MentionParticipant] = []
    var onOpenSandboxLink: ((SandboxLinkAction) -> Void)? = nil

    var body: some View {
        let fg: Color = isUser ? userColor.contrastingForeground : SubcoreTheme.fg
        let bg: Color = isUser ? userColor : SubcoreTheme.incomingBubble
        let fontSize = 15.5 * textScale
        let styled = SubcoreMarkdownCache.attributedString(
            for: text,
            isUser: isUser,
            userForeground: fg,
            userColorHex: isUser ? userColor.toHexString() : "",
            fontSize: fontSize,
            mentionParticipants: mentionParticipants
        )
        Group {
            if let styled {
                Text(styled)
            } else {
                Text(text)
            }
        }
        .font(.system(size: fontSize))
        .lineSpacing(2.5)
        .lineLimit(nil)
        .fixedSize(horizontal: false, vertical: true)
        .foregroundStyle(fg)
        .tint(isUser ? fg : SubcoreTheme.accent)
        .textSelection(.enabled)
        .environment(\.openURL, OpenURLAction { url in
            if let handler = onOpenSandboxLink,
               let action = SubcoreSandboxLinkHelper.parseLinkAction(from: url) {
                handler(action)
                return .handled
            }
            return .systemAction
        })
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(RoundedRectangle(cornerRadius: 18, style: .continuous).fill(bg))
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .stroke(isUser ? Color.clear : SubcoreTheme.hairline, lineWidth: 1)
        )
    }
}

private enum SubcorePhotoAttachmentLoader {
    static func loadAndDownscale(_ item: PhotosPickerItem, maxDim: CGFloat = 1400) async throws -> (Data, UIImage)? {
        guard let raw = try await item.loadTransferable(type: Data.self) else { return nil }
        return await Task.detached(priority: .userInitiated) {
            guard let uiImg = UIImage(data: raw) else { return nil }
            let size = uiImg.size
            let longest = max(size.width, size.height)
            let scale = longest > maxDim ? (maxDim / longest) : 1.0
            let target = CGSize(width: max(1, (size.width * scale).rounded()), height: max(1, (size.height * scale).rounded()))
            let fmt = UIGraphicsImageRendererFormat()
            fmt.scale = 1.0
            fmt.opaque = false
            let resized = UIGraphicsImageRenderer(size: target, format: fmt).image { _ in
                uiImg.draw(in: CGRect(origin: .zero, size: target))
            }
            guard let jpeg = resized.jpegData(compressionQuality: 0.78) else { return nil }
            return (jpeg, resized)
        }.value
    }
}

private struct SubcorePendingImagePreviewBar: View {
    let image: UIImage
    let subtitle: String
    var thumbSize: CGFloat = 44
    var cornerRadius: CGFloat = 14
    let onRemove: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Image(uiImage: image)
                .resizable()
                .scaledToFill()
                .frame(width: thumbSize, height: thumbSize)
                .clipShape(RoundedRectangle(cornerRadius: max(8, cornerRadius - 4), style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: max(8, cornerRadius - 4), style: .continuous).stroke(Color.white.opacity(0.14), lineWidth: 1))
            VStack(alignment: .leading, spacing: 2) {
                Text("Photo attached")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Text(subtitle)
                    .font(.caption2)
                    .foregroundStyle(SubcoreTheme.secondary)
            }
            Spacer()
            Button(action: onRemove) {
                Image(systemName: "xmark")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(SubcoreTheme.secondary)
                    .frame(width: 24, height: 24)
                    .background(SubcoreTheme.elevated, in: Circle())
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }
}

struct SubcoreTimeDividerView: View {
    let date: Date
    var topPadding: CGFloat = 10
    var bottomPadding: CGFloat = 4

    var body: some View {
        let parts = ChatTimeFormatter.dividerParts(for: date)
        HStack(spacing: 4) {
            Text(parts.lead)
                .fontWeight(.semibold)
            Text(parts.tail)
        }
        .font(.system(size: 11))
        .foregroundStyle(SubcoreTheme.faint)
        .frame(maxWidth: .infinity)
        .padding(.top, topPadding)
        .padding(.bottom, bottomPadding)
    }
}

@MainActor
func subcoreDispatchSandboxLink(
    _ action: SandboxLinkAction,
    ownerAgentId: String?,
    hub: HubClient,
    sandbox: inout SandboxTarget?,
    media: inout MediaTarget?,
    file: inout WorkspaceFileTarget?
) {
    UIImpactFeedbackGenerator(style: .light).impactOccurred()
    switch action {
    case .sandbox(let title, let path):
        if let url = hub.resolvedAssetURL(path, ownerAgentId: ownerAgentId) {
            sandbox = SandboxTarget(title: title, url: url)
        }
    case .media(let title, let path):
        if let url = hub.resolvedAssetURL(path, ownerAgentId: ownerAgentId) {
            media = MediaTarget(url: url, svgMarkup: nil, filename: title)
        }
    case .file(let path):
        file = WorkspaceFileTarget(path: path, ownerAgentId: ownerAgentId)
    }
}

struct SubcoreThreadHeaderTitle: View {
    let title: String
    let subtitle: String?
    var isSubtitleActive: Bool = false
    var showChevron: Bool = false

    var body: some View {
        VStack(spacing: 1) {
            Text(title)
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(SubcoreTheme.fg)
                .lineLimit(1)
            if let subtitle, !subtitle.isEmpty {
                HStack(spacing: 3) {
                    Text(subtitle)
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(isSubtitleActive ? Color(hex: 0x34D399) : SubcoreTheme.secondary)
                        .lineLimit(1)
                    if showChevron {
                        Image(systemName: "chevron.down")
                            .font(.system(size: 8.5, weight: .semibold))
                            .foregroundStyle(SubcoreTheme.faint)
                    }
                }
            }
        }
        .fixedSize(horizontal: true, vertical: false)
    }
}

struct SubcoreScrollToBottomButton: View {
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: "chevron.down")
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(SubcoreTheme.fg)
                .frame(width: 34, height: 34)
                .background(SubcoreTheme.elevated.opacity(0.95), in: Circle())
                .overlay(Circle().stroke(SubcoreTheme.hairline, lineWidth: 1))
                .shadow(color: SubcoreTheme.floatingShadow, radius: 6, y: 2)
        }
        .buttonStyle(.plain)
        .padding(.trailing, 14)
        .padding(.bottom, 10)
        .accessibilityLabel("Jump to latest messages")
        .transition(.opacity.combined(with: .scale(scale: 0.85)))
    }
}

private struct BackchannelActiveWorkItem: Identifiable, Equatable {
    let id: String
    let name: String
    let accentHex: String
    let avatarPath: String?
    let taskTitle: String
    let summary: String
    let stepBadge: String?
    let participant: BackchannelParticipant

    static func studioSummary(
        title: String?,
        phase: String?,
        lastNote: String?,
        goal: String?,
        liveLabel: String?
    ) -> String {
        let cleanTitle = (title ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanPhase = (phase ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanNote = (lastNote ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanGoal = (goal ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanLive = (liveLabel ?? "").trimmingCharacters(in: .whitespacesAndNewlines)

        let meaningfulTitle = !cleanTitle.isEmpty && cleanTitle.lowercased() != "creative studio"
        let activeDetail = !cleanPhase.isEmpty ? cleanPhase : cleanLive
        if meaningfulTitle && !activeDetail.isEmpty {
            let lowerDetail = activeDetail.lowercased()
            let lowerTitle = cleanTitle.lowercased()
            if lowerDetail == lowerTitle || lowerDetail.hasPrefix(lowerTitle) {
                return activeDetail
            }
            return "\(cleanTitle): \(activeDetail)"
        }
        if !activeDetail.isEmpty { return activeDetail }
        if meaningfulTitle { return cleanTitle }
        if !cleanNote.isEmpty { return cleanNote }
        if !cleanGoal.isEmpty { return cleanGoal }
        return "Working in studio…"
    }

    static func build(
        participants: [BackchannelParticipant],
        activeAgents: [BackchannelAgentActivity]
    ) -> [BackchannelActiveWorkItem] {
        let liveById = Dictionary(activeAgents.map { ($0.agentId, $0) }, uniquingKeysWith: { first, _ in first })
        return participants.compactMap { p in
            guard let st = p.studio, st.active else { return nil }
            let taskTitle = FlowStudioCard.resolvedTaskTitle(
                title: st.title,
                goal: st.goal,
                phase: st.phase,
                lastNote: st.lastNote
            )
            let summary = studioSummary(
                title: st.title,
                phase: st.phase,
                lastNote: st.lastNote,
                goal: st.goal,
                liveLabel: liveById[p.id]?.label
            )
            let badge = st.maxSteps > 0 ? "\(st.step)/\(st.maxSteps)" : nil
            return BackchannelActiveWorkItem(
                id: p.id,
                name: p.name,
                accentHex: p.accent ?? "#38bdf8",
                avatarPath: p.avatarUrl,
                taskTitle: taskTitle,
                summary: summary,
                stepBadge: badge,
                participant: p
            )
        }
    }
}

struct BackchannelRoomView: View {
    @EnvironmentObject var hub: HubClient
    var roomId: String = "general"
    @State private var draft: String = ""
    @State private var isSparking: Bool = false
    @State private var pendingReply: ReplyPreview?
    @State private var selectedPhotoItem: PhotosPickerItem?
    @State private var pendingImageData: Data?
    @State private var pendingImage: UIImage?
    @State private var activeSandbox: SandboxTarget?
    @State private var activeFile: WorkspaceFileTarget?
    @State private var activeMedia: MediaTarget?
    @State private var inspectedStudioParticipant: BackchannelParticipant?
    @State private var pendingStudioParticipant: BackchannelParticipant?
    @State private var showRosterSheet: Bool = false
    @State private var showTasksSheet: Bool = false
    @State private var isNearBottom: Bool = true
    @State private var didInitialScroll: Bool = false
    @State private var composerFocused = false

    private var openTaskCount: Int {
        hub.backchannelTasks.filter { !$0.isDone }.count
    }

    private var hasStaleTask: Bool {
        hub.backchannelTasks.contains { !$0.isDone && ($0.isStaleClaim == true) }
    }

    private var activeWorkItems: [BackchannelActiveWorkItem] {
        BackchannelActiveWorkItem.build(
            participants: hub.backchannelParticipants,
            activeAgents: hub.backchannelActiveAgents
        )
    }

    private var headerSubtitle: (text: String, isActive: Bool)? {
        let replyingCount = hub.backchannelActiveAgents.count
        if replyingCount > 0 {
            return (replyingCount == 1 ? "1 replying" : "\(replyingCount) replying", true)
        }
        let studioCount = activeWorkItems.count
        if studioCount > 0 {
            return ("\(studioCount) in studio", true)
        }
        if !hub.backchannelAutoReply {
            return ("Paused", false)
        }
        let count = hub.backchannelParticipants.count
        guard count > 0 else { return nil }
        return (count == 1 ? "1 agent" : "\(count) agents", false)
    }

    private func insertMention(for name: String) {
        let tag = "@\(name) "
        if !draft.contains(tag) {
            draft = tag + draft
        }
        composerFocused = true
    }

    private func submitBackchannel() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let replyTo = pendingReply?.id
        if let imgData = pendingImageData {
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            draft = ""
            pendingImageData = nil
            pendingImage = nil
            pendingReply = nil
            Task {
                _ = await hub.sendBackchannelImage(
                    imageData: imgData,
                    mimeType: "image/jpeg",
                    caption: text.isEmpty ? nil : text,
                    replyTo: replyTo,
                    roomId: roomId
                )
            }
            return
        }
        guard !text.isEmpty else { return }
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        draft = ""
        pendingReply = nil
        Task { _ = await hub.sendBackchannelMessage(text, replyTo: replyTo, roomId: roomId) }
    }

    var body: some View {
        let liveWork = activeWorkItems
        VStack(spacing: 0) {
            if !liveWork.isEmpty {
                backchannelActiveWorkHeader(liveWork)
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
            ScrollViewReader { proxy in
                ZStack(alignment: .bottomTrailing) {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 14) {
                            if hub.backchannelMessages.isEmpty {
                                Text("No messages yet. Send a note below or prompt a reply from the menu.")
                                    .font(.subheadline)
                                    .foregroundStyle(SubcoreTheme.secondary)
                                    .multilineTextAlignment(.center)
                                    .frame(maxWidth: .infinity)
                                    .padding(.vertical, 40)
                            } else {
                                let msgs = hub.backchannelMessages
                                let participantsById = Dictionary(
                                    hub.backchannelParticipants.map { ($0.id, $0) },
                                    uniquingKeysWith: { first, _ in first }
                                )
                                ForEach(Array(msgs.enumerated()), id: \.element.id) { idx, msg in
                                    let msgDate = ChatTimeFormatter.parse(msg.timestamp)
                                    let prevDate = idx > 0 ? ChatTimeFormatter.parse(msgs[idx - 1].timestamp) : nil
                                    VStack(alignment: .leading, spacing: 6) {
                                        if let msgDate, ChatTimeFormatter.shouldShowDivider(previous: prevDate, current: msgDate) {
                                            SubcoreTimeDividerView(date: msgDate, topPadding: idx == 0 ? 4 : 10, bottomPadding: 2)
                                        }
                                        backchannelRow(msg, date: msgDate, liveParticipant: participantsById[msg.senderId])
                                    }
                                    .id(msg.id)
                                }
                            }
                            Color.clear
                                .frame(height: 10)
                                .id("bc-bottom-anchor")
                                .onAppear { isNearBottom = true }
                                .onDisappear { isNearBottom = false }
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 14)
                    }
                    .defaultScrollAnchor(.bottom)
                    .scrollDismissesKeyboard(.interactively)
                    .refreshable {
                        await hub.refreshRoom(roomId)
                    }
                    .onAppear {
                        if !hub.backchannelMessages.isEmpty {
                            didInitialScroll = true
                            DispatchQueue.main.async {
                                proxy.scrollTo("bc-bottom-anchor", anchor: .bottom)
                            }
                        }
                    }
                    .onChange(of: hub.backchannelMessages.last?.id) { oldId, newId in
                        guard let newId else { return }
                        hub.markThreadRead(kind: "room", id: roomId, messageId: newId)
                        let isInitialLoad = !didInitialScroll || oldId == nil
                        let sentByUser = hub.backchannelMessages.last?.senderId == "user"
                        if isInitialLoad {
                            didInitialScroll = true
                            DispatchQueue.main.async {
                                proxy.scrollTo("bc-bottom-anchor", anchor: .bottom)
                            }
                            DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) {
                                proxy.scrollTo("bc-bottom-anchor", anchor: .bottom)
                            }
                        } else if isNearBottom || sentByUser {
                            withAnimation(.easeOut(duration: 0.2)) {
                                proxy.scrollTo("bc-bottom-anchor", anchor: .bottom)
                            }
                        }
                    }
                    .onChange(of: composerFocused) { _, focused in
                        if focused && isNearBottom {
                            DispatchQueue.main.asyncAfter(deadline: .now() + 0.18) {
                                withAnimation(.easeOut(duration: 0.2)) {
                                    proxy.scrollTo("bc-bottom-anchor", anchor: .bottom)
                                }
                            }
                        }
                    }

                    if !isNearBottom && !hub.backchannelMessages.isEmpty {
                        SubcoreScrollToBottomButton {
                            withAnimation(.easeOut(duration: 0.22)) {
                                proxy.scrollTo("bc-bottom-anchor", anchor: .bottom)
                            }
                        }
                    }
                }
            }

            VStack(alignment: .leading, spacing: 8) {
                if !hub.backchannelActiveAgents.isEmpty {
                    backchannelTypingIndicatorRow(hub.backchannelActiveAgents)
                        .padding(.horizontal, 6)
                        .transition(.opacity.combined(with: .move(edge: .bottom)))
                }
                if let reply = pendingReply {
                    SubcoreReplyBannerView(
                        preview: reply,
                        onCancel: { pendingReply = nil }
                    )
                }
                if let uiImg = pendingImage {
                    SubcorePendingImagePreviewBar(
                        image: uiImg,
                        subtitle: "Shared with everyone in room",
                        thumbSize: 40,
                        cornerRadius: 12,
                        onRemove: {
                            pendingImageData = nil
                            pendingImage = nil
                        }
                    )
                }
                if !hub.backchannelParticipants.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(hub.backchannelParticipants) { p in
                                let isBusy = (p.studio?.active == true)
                                    || hub.backchannelActiveAgents.contains(where: { $0.agentId == p.id })
                                let accentColor = Color(hexString: p.accent ?? "#38bdf8")
                                Button {
                                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                    insertMention(for: p.name)
                                } label: {
                                    Text("@\(p.name)")
                                        .font(.caption.weight(.medium))
                                        .foregroundStyle(isBusy ? accentColor : SubcoreTheme.fg)
                                        .lineLimit(1)
                                        .padding(.horizontal, 10)
                                        .padding(.vertical, 5)
                                        .background(
                                            (isBusy ? accentColor.opacity(0.14) : SubcoreTheme.chipFill),
                                            in: Capsule()
                                        )
                                        .overlay(
                                            Capsule().stroke(
                                                isBusy ? accentColor.opacity(0.42) : SubcoreTheme.chipStroke,
                                                lineWidth: 1
                                            )
                                        )
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                    .padding(.horizontal, 4)
                }

                // Reuses the exact same SubcoreComposerPill + PhotosPicker as 1-on-1 DM chat
                SubcoreComposerPill(
                    placeholder: "Message the room… (@name)",
                    draft: $draft,
                    isFocused: $composerFocused,
                    canSend: !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || pendingImageData != nil,
                    accentColor: hub.agentBubbleColor,
                    textScale: hub.chatTextScale,
                    mentionParticipants: hub.mentionParticipants(),
                    onSubmit: submitBackchannel,
                    leading: {
                        SubcorePhotoPickerButton(
                            selection: $selectedPhotoItem,
                            hasAttachment: pendingImageData != nil,
                            accentColor: hub.agentBubbleColor,
                            accessibilityLabel: "Share a photo in Backchannel"
                        )
                    },
                    idleTrailing: { EmptyView() }
                )
            }
            .padding(.horizontal, 12)
            .padding(.top, 6)
            .padding(.bottom, 6)
            .background(SubcoreTheme.canvas)
        }
        .animation(.easeOut(duration: 0.2), value: liveWork)
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .navigationBarTitleDisplayMode(.inline)
        .subcoreChatAttachments(
            hub: hub, activeSandbox: $activeSandbox, activeFile: $activeFile, activeMedia: $activeMedia,
            selectedPhotoItem: $selectedPhotoItem, pendingImageData: $pendingImageData, pendingImage: $pendingImage
        )
        .sheet(item: $inspectedStudioParticipant) { participant in
            let liveParticipant = hub.backchannelParticipants.first(where: { $0.id == participant.id }) ?? participant
            backchannelStudioSheet(liveParticipant)
                .presentationDetents([.fraction(0.48), .medium])
                .presentationDragIndicator(.visible)
        }
        .sheet(isPresented: $showRosterSheet, onDismiss: {
            if let pending = pendingStudioParticipant {
                pendingStudioParticipant = nil
                inspectedStudioParticipant = pending
            }
        }) {
            backchannelRosterSheet(activeWork: liveWork)
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
        }
        .sheet(isPresented: $showTasksSheet) {
            BackchannelTasksSheet(roomName: hub.roomName(for: roomId))
                .environmentObject(hub)
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
        }
        .toolbar {
            ToolbarItem(placement: .principal) {
                Button {
                    if !hub.backchannelParticipants.isEmpty {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        showRosterSheet = true
                    }
                } label: {
                    SubcoreThreadHeaderTitle(
                        title: hub.roomName(for: roomId),
                        subtitle: headerSubtitle?.text,
                        isSubtitleActive: headerSubtitle?.isActive == true,
                        showChevron: !hub.backchannelParticipants.isEmpty
                    )
                }
                .buttonStyle(.plain)
                .disabled(hub.backchannelParticipants.isEmpty)
                .accessibilityLabel("Backchannel\(headerSubtitle.map { ", \($0.text)" } ?? "")")
            }

            ToolbarItemGroup(placement: .topBarTrailing) {
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    showTasksSheet = true
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "checklist")
                            .font(.system(size: 13.5, weight: .semibold))
                        if openTaskCount > 0 {
                            Text("\(openTaskCount)")
                                .font(.caption2.weight(.semibold).monospacedDigit())
                        }
                    }
                    .foregroundStyle(hasStaleTask ? Color(hex: 0xF59E0B) : SubcoreTheme.fg)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 5)
                    .background(SubcoreTheme.chipFill, in: Capsule())
                    .overlay(Capsule().stroke(hasStaleTask ? Color(hex: 0xF59E0B).opacity(0.45) : SubcoreTheme.chipStroke, lineWidth: 1))
                }
                .buttonStyle(.plain)
                .accessibilityLabel(openTaskCount > 0 ? "Tasks, \(openTaskCount) open" : "Tasks")

                Menu {
                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        Task { await hub.toggleBackchannelAutoReply(roomId: roomId) }
                    } label: {
                        Label(
                            hub.backchannelAutoReply ? "Auto-reply: On" : "Auto-reply: Paused",
                            systemImage: hub.backchannelAutoReply ? "checkmark.circle.fill" : "pause.circle"
                        )
                    }

                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        isSparking = true
                        Task {
                            await hub.sparkBackchannel(roomId: roomId)
                            isSparking = false
                        }
                    } label: {
                        Label(
                            isSparking ? "Prompting…" : "Prompt a reply",
                            systemImage: "bolt"
                        )
                    }
                    .disabled(isSparking)

                    if !hub.backchannelParticipants.isEmpty {
                        Divider()
                        Button {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            showRosterSheet = true
                        } label: {
                            Label(
                                "Agents (\(hub.backchannelParticipants.count))",
                                systemImage: "person.2"
                            )
                        }
                    }
                } label: {
                    Image(systemName: isSparking ? "ellipsis" : "slider.horizontal.3")
                        .font(.system(size: 15, weight: .medium))
                        .foregroundStyle(hub.backchannelAutoReply ? SubcoreTheme.fg : SubcoreTheme.secondary)
                }
                .accessibilityLabel("Room settings")
            }
        }
        .task(id: roomId) {
            await hub.selectRoom(roomId)
            if let lastId = hub.backchannelMessages.last?.id {
                hub.markThreadRead(kind: "room", id: roomId, messageId: lastId)
            }
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2))
                await hub.refreshRoom(roomId)
            }
        }
    }

    private func backchannelTypingIndicatorRow(_ active: [BackchannelAgentActivity]) -> some View {
        let participantsById = Dictionary(
            hub.backchannelParticipants.map { ($0.id, $0) },
            uniquingKeysWith: { first, _ in first }
        )
        let resolved: [(id: String, name: String, accent: Color, avatarURL: URL?, kind: String, label: String)] = active.map { item in
            let p = participantsById[item.agentId]
            let name = (p?.name ?? item.name).trimmingCharacters(in: .whitespacesAndNewlines)
            let accent = Color(hexString: p?.accent ?? item.accent ?? "#38bdf8")
            let avPath = p?.avatarUrl ?? item.avatarUrl
            let avURL = avPath.flatMap { hub.resolvedAssetURL($0, ownerAgentId: item.agentId) }
            let cleanLabel = item.label.trimmingCharacters(in: .whitespacesAndNewlines)
            return (
                id: item.agentId,
                name: name.isEmpty ? "Agent" : name,
                accent: accent,
                avatarURL: avURL,
                kind: item.kind,
                label: cleanLabel.isEmpty ? "Thinking…" : cleanLabel
            )
        }

        let namesText: String = {
            switch resolved.count {
            case 0: return ""
            case 1: return resolved[0].name
            case 2: return "\(resolved[0].name) and \(resolved[1].name)"
            case 3: return "\(resolved[0].name), \(resolved[1].name), and \(resolved[2].name)"
            default: return "\(resolved[0].name), \(resolved[1].name), and \(resolved.count - 2) others"
            }
        }()

        let statusText: String = {
            if resolved.count == 1 {
                return resolved[0].label
            }
            let firstNorm = resolved.first?.label.lowercased() ?? ""
            if !firstNorm.isEmpty && resolved.allSatisfy({ $0.label.lowercased() == firstNorm }) {
                return resolved[0].label
            }
            let specific = resolved.filter { item in
                if item.kind == "tool" { return true }
                let norm = item.label
                    .lowercased()
                    .trimmingCharacters(in: CharacterSet(charactersIn: ".… "))
                return !norm.isEmpty && norm != "thinking" && norm != "typing"
            }
            if specific.isEmpty { return "Thinking…" }
            var parts = specific.prefix(2).map { "\($0.name): \($0.label)" }
            if specific.count > 2 {
                parts.append("+\(specific.count - 2) more")
            }
            return parts.joined(separator: " · ")
        }()

        return HStack(spacing: 6) {
            HStack(spacing: -5) {
                ForEach(Array(resolved.prefix(3).enumerated()), id: \.element.id) { idx, item in
                    AgentAvatarView(url: item.avatarURL, fallbackTint: item.accent, size: 17)
                        .overlay(Circle().stroke(SubcoreTheme.canvas, lineWidth: 1.5))
                        .zIndex(Double(3 - idx))
                }
            }
            Text(namesText)
                .font(.caption2.weight(.semibold))
                .foregroundStyle(resolved.count == 1 ? resolved[0].accent : SubcoreTheme.fg.opacity(0.92))
                .lineLimit(1)
                .layoutPriority(1)
            SubcorePulsingDots(
                dotSize: 4,
                spacing: 2.5,
                lift: 1.8,
                color: SubcoreTheme.secondary,
                baseOpacity: 0.35,
                peakOpacity: 0.95
            )
            Text(statusText)
                .font(.caption2)
                .foregroundStyle(SubcoreTheme.secondary)
                .lineLimit(1)
                .truncationMode(.tail)
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(namesText), \(statusText)")
    }

    private var participantPaletteMap: [String: [Double]] {
        FlowStudioCard.distinctPaletteMap(
            for: hub.backchannelParticipants.map { ($0.id, $0.accent) }
        )
    }

    private func backchannelActiveWorkHeader(_ items: [BackchannelActiveWorkItem]) -> some View {
        let palettes = participantPaletteMap
        return VStack(spacing: 0) {
            if items.count == 1, let item = items.first {
                activeWorkCard(item, fullWidth: true, palettes: palettes)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
            } else {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(alignment: .center, spacing: 8) {
                        ForEach(items) { item in
                            activeWorkCard(item, fullWidth: false, palettes: palettes)
                        }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                }
            }
            Rectangle()
                .fill(SubcoreTheme.hairline)
                .frame(height: 0.5)
        }
        .background(SubcoreTheme.canvas)
    }

    private func activeWorkCard(
        _ item: BackchannelActiveWorkItem,
        fullWidth: Bool,
        palettes: [String: [Double]]
    ) -> some View {
        let accent = Color(hexString: item.accentHex)
        let avatarURL = item.avatarPath.flatMap { hub.resolvedAssetURL($0, ownerAgentId: item.id) }
        let stops = palettes[item.id] ?? FlowStudioCard.paletteStops(for: item.id, accentHex: item.accentHex)
        return BackchannelFlowStudioCard(
            cardId: item.id,
            taskTitle: item.taskTitle,
            agentName: item.name,
            detailAccessibilityText: item.summary,
            avatarURL: avatarURL,
            fallbackTint: accent,
            hueStops: stops,
            fullWidth: fullWidth,
            showsChevron: true,
            onTap: {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                inspectedStudioParticipant = item.participant
            }
        )
    }

    private func backchannelRosterSheet(activeWork: [BackchannelActiveWorkItem]) -> some View {
        let activeById = Dictionary(activeWork.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let orderedParticipants = hub.backchannelParticipants.sorted { lhs, rhs in
            let lhsRank = lhs.studio?.active == true ? 0 : (activeById[lhs.id] != nil ? 1 : 2)
            let rhsRank = rhs.studio?.active == true ? 0 : (activeById[rhs.id] != nil ? 1 : 2)
            return lhsRank < rhsRank
        }
        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Agents")
                    .font(.headline)
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                Text(activeWork.isEmpty ? "\(orderedParticipants.count) in room" : "\(activeWork.count) working")
                    .font(.caption.weight(.medium))
                    .foregroundStyle(activeWork.isEmpty ? SubcoreTheme.secondary : Color(hex: 0x34D399))
            }
            ScrollView {
                LazyVStack(spacing: 6) {
                    ForEach(orderedParticipants) { p in
                        let accent = Color(hexString: p.accent ?? "#38bdf8")
                        let avURL = p.avatarUrl.flatMap { hub.resolvedAssetURL($0, ownerAgentId: p.id) }
                        let work = activeById[p.id]
                        Button {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            if work != nil {
                                pendingStudioParticipant = p
                            } else {
                                insertMention(for: p.name)
                            }
                            showRosterSheet = false
                        } label: {
                            HStack(spacing: 10) {
                                AgentAvatarView(url: avURL, fallbackTint: accent, size: 32)
                                    .overlay(
                                        Circle().stroke(
                                            work != nil ? accent.opacity(0.8) : Color.clear,
                                            lineWidth: 1.5
                                        )
                                    )
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(p.name)
                                        .font(.subheadline.weight(.semibold))
                                        .foregroundStyle(work != nil ? accent : SubcoreTheme.fg)
                                        .lineLimit(1)
                                    if let work {
                                        Text(work.summary)
                                            .font(.caption)
                                            .foregroundStyle(SubcoreTheme.secondary)
                                            .lineLimit(2)
                                    }
                                }
                                Spacer(minLength: 6)
                                if let step = work?.stepBadge {
                                    Text(step)
                                        .font(.caption2.monospacedDigit())
                                        .foregroundStyle(SubcoreTheme.secondary)
                                }
                                if work != nil {
                                    Image(systemName: "chevron.right")
                                        .font(.system(size: 11, weight: .semibold))
                                        .foregroundStyle(SubcoreTheme.faint)
                                }
                            }
                            .padding(.horizontal, 12)
                            .padding(.vertical, 9)
                            .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 12, style: .continuous)
                                    .stroke(work != nil ? accent.opacity(0.28) : SubcoreTheme.hairline, lineWidth: 1)
                            )
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
        .padding(18)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(SubcoreTheme.canvas)
    }

    private func backchannelStudioSheet(_ participant: BackchannelParticipant) -> some View {
        let st = participant.studio
        let accent = Color(hexString: participant.accent ?? "#38bdf8")
        let avURL = participant.avatarUrl.flatMap { hub.resolvedAssetURL($0, ownerAgentId: participant.id) }
        let activeWorkers = hub.backchannelParticipants.filter { $0.studio?.active == true }
        let titleText = FlowStudioCard.resolvedTaskTitle(
            title: st?.title,
            goal: st?.goal,
            phase: st?.phase,
            lastNote: st?.lastNote
        )
        let phaseText = (st?.phase ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let bodyStatus = !phaseText.isEmpty ? phaseText : (st?.lastNote ?? "Working in studio…")
        return VStack(alignment: .leading, spacing: 14) {
            if activeWorkers.count > 1 {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(activeWorkers) { worker in
                            let selected = worker.id == participant.id
                            let wAccent = Color(hexString: worker.accent ?? "#38bdf8")
                            Button {
                                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                inspectedStudioParticipant = worker
                            } label: {
                                Text(worker.name)
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(selected ? SubcoreTheme.fg : SubcoreTheme.secondary)
                                    .lineLimit(1)
                                    .padding(.horizontal, 11)
                                    .padding(.vertical, 6)
                                    .background(
                                        selected ? wAccent.opacity(0.22) : SubcoreTheme.card,
                                        in: Capsule()
                                    )
                                    .overlay(
                                        Capsule().stroke(
                                            selected ? wAccent.opacity(0.65) : SubcoreTheme.hairline,
                                            lineWidth: 1
                                        )
                                    )
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
            let statusBadge: String = {
                if let st, st.active {
                    return "Step \(st.step)/\(max(st.maxSteps, 1))"
                }
                return "Finished"
            }()
            let sheetStops = participantPaletteMap[participant.id]
                ?? FlowStudioCard.paletteStops(for: participant.id, accentHex: participant.accent)
            BackchannelFlowStudioSheetHeader(
                cardId: participant.id,
                title: titleText,
                agentName: participant.name,
                statusBadge: statusBadge,
                bodyStatus: bodyStatus,
                avatarURL: avURL,
                fallbackTint: accent,
                hueStops: sheetStops,
                isActive: st?.active == true
            )
            if let steps = st?.recentSteps, !steps.isEmpty {
                let recent = Array(steps.suffix(5))
                VStack(alignment: .leading, spacing: 7) {
                    ForEach(Array(recent.enumerated()), id: \.element.id) { idx, step in
                        let isLatest = idx == recent.count - 1
                        HStack(alignment: .top, spacing: 8) {
                            Circle()
                                .fill(accent.opacity(isLatest ? 0.95 : 0.45))
                                .frame(width: isLatest ? 6 : 5, height: isLatest ? 6 : 5)
                                .padding(.top, 5)
                            Text(step.phase)
                                .font(.caption.weight(isLatest ? .medium : .regular))
                                .foregroundStyle(isLatest ? SubcoreTheme.fg : SubcoreTheme.secondary)
                                .lineLimit(2)
                        }
                    }
                }
                .padding(.horizontal, 4)
            }
            Spacer(minLength: 0)
        }
        .padding(18)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(SubcoreTheme.canvas)
    }

    private func handleBackchannelSandboxLink(_ action: SandboxLinkAction, ownerAgentId: String?) {
        subcoreDispatchSandboxLink(
            action,
            ownerAgentId: ownerAgentId,
            hub: hub,
            sandbox: &activeSandbox,
            media: &activeMedia,
            file: &activeFile
        )
    }

    @ViewBuilder
    private func backchannelRow(_ msg: BackchannelMessageItem, date: Date?, liveParticipant: BackchannelParticipant?) -> some View {
        let clockStr = date.map { ChatTimeFormatter.shortClock(for: $0) } ?? ""
        let isUser = msg.senderId == "user"
        let parsed = ChatMessageParseCache.parseBackchannel(content: msg.content, isUser: isUser)

        Group {
            if isUser {
                HStack(alignment: .bottom, spacing: 6) {
                    Spacer(minLength: 42)
                    VStack(alignment: .trailing, spacing: 4) {
                        if let quote = msg.replyPreview {
                            SubcoreQuotedReplyChip(preview: quote, agentName: "", alignTrailing: true)
                        }
                        ForEach(parsed.paths, id: \.self) { path in
                            SubcoreChatMediaButton(item: .assetPath(path), maxDim: 220, activeMedia: $activeMedia)
                        }
                        if !parsed.cleaned.isEmpty {
                            SubcoreMessageTextBubble(
                                text: parsed.cleaned,
                                isUser: true,
                                userColor: hub.agentBubbleColor,
                                textScale: hub.chatTextScale,
                                mentionParticipants: hub.mentionParticipants(),
                                onOpenSandboxLink: { action in
                                    handleBackchannelSandboxLink(action, ownerAgentId: nil)
                                }
                            )
                        }
                        if !msg.reactions.isEmpty {
                            SubcoreReactionsBar(reactions: msg.reactions, alignTrailing: true) { emoji in
                                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                Task { await hub.reactToBackchannelMessage(messageId: msg.id, emoji: emoji, roomId: roomId) }
                            }
                        }
                        if !clockStr.isEmpty {
                            Text(clockStr)
                                .font(.system(size: 10, weight: .regular))
                                .monospacedDigit()
                                .foregroundStyle(SubcoreTheme.faint)
                                .padding(.trailing, 4)
                        }
                    }
                }
            } else {
                let accent = Color(hexString: msg.senderAccent ?? "#38bdf8")
                let avPath = liveParticipant?.avatarUrl ?? msg.senderAvatarUrl
                let avURL = avPath.flatMap { hub.resolvedAssetURL($0, ownerAgentId: msg.senderId) }
                let cleanedText = parsed.cleaned
                let actionCards = parsed.actions
                let hasPrimaryContent = !cleanedText.isEmpty || !parsed.paths.isEmpty
                let avatarSize: CGFloat = 26
                let avatarGap: CGFloat = 8
                let belowBubbleInset = avatarSize + avatarGap

                VStack(alignment: .leading, spacing: 5) {
                    HStack(alignment: .bottom, spacing: avatarGap) {
                        AgentAvatarView(url: avURL, fallbackTint: accent, size: avatarSize)
                        VStack(alignment: .leading, spacing: 5) {
                            HStack(spacing: 6) {
                                Text(msg.senderName)
                                    .font(.caption2.weight(.semibold))
                                    .foregroundStyle(accent)
                                if !clockStr.isEmpty {
                                    Text(clockStr)
                                        .font(.system(size: 10, weight: .regular))
                                        .monospacedDigit()
                                        .foregroundStyle(SubcoreTheme.faint)
                                }
                            }
                            .padding(.leading, 4)
                            if let quote = msg.replyPreview {
                                SubcoreQuotedReplyChip(preview: quote, agentName: "", alignTrailing: false)
                            }
                            if !cleanedText.isEmpty {
                                SubcoreMessageTextBubble(
                                    text: cleanedText,
                                    isUser: false,
                                    userColor: hub.agentBubbleColor,
                                    textScale: hub.chatTextScale,
                                    mentionParticipants: hub.mentionParticipants(),
                                    onOpenSandboxLink: { action in
                                        handleBackchannelSandboxLink(action, ownerAgentId: msg.senderId)
                                    }
                                )
                            }
                            ForEach(parsed.paths, id: \.self) { path in
                                SubcoreChatMediaButton(item: .assetPath(path), maxDim: 250, activeMedia: $activeMedia)
                            }
                            if !hasPrimaryContent && !actionCards.isEmpty {
                                VStack(alignment: .leading, spacing: 6) {
                                    ForEach(Array(actionCards.enumerated()), id: \.offset) { _, action in
                                        SubcoreActionCardChip(action: action, ownerAgentId: msg.senderId, onOpenSandboxURL: { activeSandbox = SandboxTarget(title: $0, url: $1) })
                                    }
                                }
                                .padding(.top, 2)
                            }
                        }
                        Spacer(minLength: 36)
                    }
                    if hasPrimaryContent && !actionCards.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            ForEach(Array(actionCards.enumerated()), id: \.offset) { _, action in
                                SubcoreActionCardChip(action: action, ownerAgentId: msg.senderId, onOpenSandboxURL: { activeSandbox = SandboxTarget(title: $0, url: $1) })
                            }
                        }
                        .padding(.top, 2)
                        .padding(.leading, belowBubbleInset)
                        .padding(.trailing, 36)
                    }
                    if !msg.reactions.isEmpty {
                        SubcoreReactionsBar(reactions: msg.reactions, alignTrailing: false) { emoji in
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            Task { await hub.reactToBackchannelMessage(messageId: msg.id, emoji: emoji, roomId: roomId) }
                        }
                        .padding(.leading, belowBubbleInset)
                        .padding(.trailing, 36)
                    }
                }
            }
        }
        .modifier(
            SubcoreSwipeToReplyModifier(enabled: true) {
                pendingReply = subcoreBuildReplyPreview(
                    id: msg.id,
                    sender: isUser ? "You" : msg.senderName,
                    rawContent: msg.content
                )
                composerFocused = true
            }
        )
        .contextMenu {
            Section("React") {
                ForEach(SubcoreQuickReactions, id: \.self) { emoji in
                    Button(emoji) {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        Task { await hub.reactToBackchannelMessage(messageId: msg.id, emoji: emoji, roomId: roomId) }
                    }
                }
            }
            Button {
                pendingReply = subcoreBuildReplyPreview(
                    id: msg.id,
                    sender: isUser ? "You" : msg.senderName,
                    rawContent: msg.content
                )
                composerFocused = true
            } label: {
                Label("Reply", systemImage: "arrowshape.turn.up.left")
            }
            let copyable = subcorePlainSnippet(msg.content, maxLen: 2000)
            if !copyable.isEmpty {
                Button {
                    UIPasteboard.general.string = copyable
                } label: {
                    Label("Copy", systemImage: "doc.on.doc")
                }
            }
        }
    }
}

private let SubcoreQuickReactions: [String] = ["❤️", "😂", "🔥", "👍", "👀", "💀"]

private func subcoreFindBalancedJsonObjectEnd(in chars: [Character], from openIdx: Int) -> Int? {
    guard openIdx < chars.count, chars[openIdx] == "{" else { return nil }
    var depth = 0
    var inString = false
    var escaped = false
    for i in openIdx..<chars.count {
        let ch = chars[i]
        if inString {
            if escaped {
                escaped = false
            } else if ch == "\\" {
                escaped = true
            } else if ch == "\"" {
                inString = false
            }
            continue
        }
        if ch == "\"" {
            inString = true
        } else if ch == "{" {
            depth += 1
        } else if ch == "}" {
            depth -= 1
            if depth == 0 { return i }
        }
    }
    return nil
}

private func subcoreExtractActionCards(from raw: String) -> (cleaned: String, actions: [ActionCardPayload]) {
    guard !raw.isEmpty else { return ("", []) }
    let hasInline = raw.contains("[[action_card:")
    let hasFenced = raw.contains("```") && raw.range(of: "action_card", options: .caseInsensitive) != nil
    guard hasInline || hasFenced else {
        return subcoreExtractLegacyDeployCards(from: raw.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    var intermediate: String
    var actions: [ActionCardPayload] = []

    if hasInline {
        let prefix = Array("[[action_card:")
        let chars = Array(raw)
        let count = chars.count
        var out: [Character] = []
        out.reserveCapacity(count)

        func matchesPrefix(at idx: Int) -> Bool {
            guard idx + prefix.count <= count else { return false }
            for offset in 0..<prefix.count {
                if chars[idx + offset] != prefix[offset] { return false }
            }
            return true
        }

        var cursor = 0
        while cursor < count {
            if matchesPrefix(at: cursor) {
                var jsonStart = cursor + prefix.count
                while jsonStart < count && chars[jsonStart].isWhitespace {
                    jsonStart += 1
                }
                if let jsonEnd = subcoreFindBalancedJsonObjectEnd(in: chars, from: jsonStart) {
                    var closeIdx = jsonEnd + 1
                    while closeIdx < count && chars[closeIdx].isWhitespace {
                        closeIdx += 1
                    }
                    if closeIdx + 1 < count && chars[closeIdx] == "]" && chars[closeIdx + 1] == "]" {
                        let jsonStr = String(chars[jsonStart...jsonEnd])
                        if let data = jsonStr.data(using: .utf8),
                           let payload = try? subcoreJSONDecoder.decode(ActionCardPayload.self, from: data) {
                            actions.append(payload)
                            cursor = closeIdx + 2
                            continue
                        }
                    }
                }
                out.append(contentsOf: prefix)
                cursor += prefix.count
                continue
            }
            out.append(chars[cursor])
            cursor += 1
        }
        intermediate = String(out)
    } else {
        intermediate = raw
    }

    if hasFenced, let regex = ChatRegex.fencedActionCard {
        let ns = intermediate as NSString
        let matches = regex.matches(in: intermediate, range: NSRange(location: 0, length: ns.length))
        if !matches.isEmpty {
            let mutable = NSMutableString(string: intermediate)
            var fencedActions: [ActionCardPayload] = []
            for m in matches.reversed() {
                guard m.numberOfRanges >= 2 else { continue }
                let body = ns.substring(with: m.range(at: 1)).trimmingCharacters(in: .whitespacesAndNewlines)
                if let data = body.data(using: .utf8),
                   let payload = try? subcoreJSONDecoder.decode(ActionCardPayload.self, from: data) {
                    fencedActions.insert(payload, at: 0)
                    mutable.replaceCharacters(in: m.range, with: "")
                }
            }
            actions.append(contentsOf: fencedActions)
            intermediate = mutable as String
        }
    }

    if intermediate.contains("\n\n\n"), let collapseRegex = ChatRegex.collapseBlankLines {
        let ns = intermediate as NSString
        intermediate = collapseRegex.stringByReplacingMatches(
            in: intermediate,
            range: NSRange(location: 0, length: ns.length),
            withTemplate: "\n\n"
        )
    }
    return (intermediate.trimmingCharacters(in: .whitespacesAndNewlines), actions)
}


@MainActor
private func subcoreSafeActionCardURL(_ rawUrl: String?, hub: HubClient, ownerAgentId: String? = nil) -> URL? {
    guard let trimmed = rawUrl?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
        return nil
    }
    if trimmed.hasPrefix("/") && !trimmed.hasPrefix("//") {
        return hub.resolvedAssetURL(trimmed, ownerAgentId: ownerAgentId)
    }
    guard let url = URL(string: trimmed),
          let scheme = url.scheme?.lowercased(),
          scheme == "http" || scheme == "https" else {
        return nil
    }
    return url
}

private struct SubcoreActionCardChip: View {
    @EnvironmentObject private var hub: HubClient
    let action: ActionCardPayload
    var ownerAgentId: String? = nil
    var onOpenSandboxURL: ((String, URL) -> Void)? = nil

    var body: some View {
        let descriptor = action.elementDescriptor
        let style = descriptor.style
        if action.isRichCard {
            SubcoreRichActionCard(
                action: action,
                icon: style.icon,
                tint: style.tint,
                ownerAgentId: ownerAgentId,
                onOpenSandboxURL: onOpenSandboxURL
            )
        } else {
            compactChipBody(descriptor: descriptor, style: style)
        }
    }

    @ViewBuilder
    private func compactChipBody(descriptor: SubcoreChatElementDescriptor, style: SubcoreChatElementStyle) -> some View {
        let safeURL = subcoreSafeActionCardURL(action.url, hub: hub, ownerAgentId: ownerAgentId)
        let chipBody = HStack(spacing: 9) {
            ZStack {
                Circle()
                    .fill(style.tint.opacity(0.20))
                    .frame(width: 26, height: 26)
                Image(systemName: style.icon)
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(style.tint)
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(descriptor.title)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                    .lineLimit(1)
                if !descriptor.blurb.isEmpty {
                    Text(descriptor.blurb)
                        .font(.caption2)
                        .foregroundStyle(SubcoreTheme.secondary)
                        .lineLimit(2)
                }
            }
            if safeURL != nil {
                Spacer(minLength: 4)
                Image(systemName: "arrow.up.right")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(style.tint)
            }
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 7)
        .background(style.tint.opacity(0.11), in: RoundedRectangle(cornerRadius: 13, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 13, style: .continuous)
                .stroke(style.tint.opacity(0.30), lineWidth: 1)
        )

        if let url = safeURL {
            Link(destination: url) { chipBody }
        } else {
            chipBody
        }
    }
}

extension ExtractedChatMedia: SubcoreChatElementDescribable {
    var elementDescriptor: SubcoreChatElementDescriptor {
        switch self {
        case .assetPath: return SubcoreChatElementDescriptor(kind: "image", icon: "photo", title: "Photo", blurb: "")
        case .inlineSVG: return SubcoreChatElementDescriptor(kind: "graphic", icon: "graphic", title: "Graphic", blurb: "")
        }
    }
}

extension StoryReplyCardPayload: SubcoreChatElementDescribable {
    var elementDescriptor: SubcoreChatElementDescriptor {
        let t = subcoreCollapseWS(title ?? "")
        return SubcoreChatElementDescriptor(kind: "story_reply", icon: "story", title: t.isEmpty ? "Story reply" : t, blurb: subcoreCollapseWS(caption))
    }
}

private func subcoreSalvageJsonField(_ raw: String, key: String) -> String? {
    guard let re = try? NSRegularExpression(pattern: "\"\(key)\"\\s*:\\s*(\"((?:\\\\.|[^\"\\\\])+)\")") else { return nil }
    let ns = raw as NSString
    guard let m = re.firstMatch(in: raw, range: NSRange(location: 0, length: ns.length)), m.numberOfRanges >= 2,
          let data = ns.substring(with: m.range(at: 1)).data(using: .utf8),
          let decoded = try? subcoreJSONDecoder.decode(String.self, from: data) else { return nil }
    let trimmed = subcoreCollapseWS(decoded)
    return trimmed.isEmpty ? nil : trimmed
}

private func subcoreHumanizeTag(_ tag: String) -> String {
    let j = tag.split(separator: "_").filter { !$0.isEmpty }.joined(separator: " ")
    return j.isEmpty ? "Card" : j.prefix(1).uppercased() + j.dropFirst()
}

private func subcoreSummarizeMessageForReply(_ raw: String, maxLen: Int = 110) -> SubcoreReplyPreviewDisplay {
    var working = raw
    var descriptors: [SubcoreChatElementDescriptor] = []
    if let peer = ChatMessageParseCache.extractPeerDmMeta(from: working) {
        descriptors.append(peer.meta.elementDescriptor)
        working = peer.body
    }
    let storyRes = ChatMessageParseCache.extractStoryReply(from: working)
    if let story = storyRes.story { descriptors.append(story.elementDescriptor) }
    working = storyRes.cleaned
    let imgRes = ChatMessageParseCache.extractChatImages(from: working)
    working = imgRes.cleaned
    let bskyRes = ChatMessageParseCache.extractBskyCards(from: working)
    working = bskyRes.cleaned
    let actRes = subcoreExtractActionCards(from: working)
    working = actRes.cleaned

    var ordered: [SubcoreChatElementDescriptor] = actRes.actions.map(\.elementDescriptor) + bskyRes.cards.map(\.elementDescriptor) + descriptors
    if working.contains("[["), let re = try? NSRegularExpression(pattern: #"\[\[([a-z0-9_]{1,32}):([\s\S]*?)\]\]"#, options: [.caseInsensitive]) {
        let ns = working as NSString; let ms = re.matches(in: working, range: NSRange(location: 0, length: ns.length))
        if !ms.isEmpty {
            let mut = NSMutableString(string: working)
            for m in ms.reversed() where m.numberOfRanges >= 3 {
                let tag = ns.substring(with: m.range(at: 1))
                let payload = ns.substring(with: m.range(at: 2)).trimmingCharacters(in: .whitespacesAndNewlines)
                if tag.lowercased() == "image" {
                    ordered.append(ExtractedChatMedia.assetPath(payload).elementDescriptor)
                } else {
                    let obj = payload.data(using: .utf8).flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
                    let t = ["title", "label", "name"].compactMap { obj?[$0] as? String }.map(subcoreCollapseWS).first { !$0.isEmpty } ?? subcoreHumanizeTag(tag)
                    let b = ["subtitle", "text", "summary", "caption"].compactMap { obj?[$0] as? String }.map(subcoreCollapseWS).first { !$0.isEmpty } ?? ""
                    let icon = (obj?["icon"] as? String).map(subcoreCollapseWS).flatMap { $0.isEmpty ? nil : $0 } ?? "action"
                    ordered.append(SubcoreChatElementDescriptor(kind: "card", icon: icon, title: t, blurb: b))
                }
                mut.replaceCharacters(in: m.range, with: "")
            }
            working = mut as String
        }
    }
    if let r = working.range(of: "[[") {
        let tail = String(working[r.lowerBound...]), low = tail.lowercased()
        if ordered.isEmpty {
            if low.hasPrefix("[[action_card:") {
                let k = subcoreSalvageJsonField(tail, key: "kind") ?? "action"
                ordered.append(ActionCardPayload(kind: k, icon: subcoreSalvageJsonField(tail, key: "icon"), title: subcoreSalvageJsonField(tail, key: "title") ?? subcoreFallbackTitle(forKind: k), subtitle: subcoreSalvageJsonField(tail, key: "subtitle")).elementDescriptor)
            } else if low.hasPrefix("[[bsky_post:") {
                ordered.append(BskyPostCardPayload(handle: subcoreSalvageJsonField(tail, key: "handle") ?? "", authorName: nil, text: subcoreSalvageJsonField(tail, key: "text") ?? "", url: nil, createdAt: nil, isSelf: nil).elementDescriptor)
            } else if low.hasPrefix("[[story_reply:") {
                ordered.append(StoryReplyCardPayload(id: nil, kind: "story", title: subcoreSalvageJsonField(tail, key: "title"), caption: subcoreSalvageJsonField(tail, key: "caption") ?? "", mediaPath: nil, moodColor: nil).elementDescriptor)
            } else if let re = try? NSRegularExpression(pattern: #"^\[\[([a-z0-9_]{1,32}):"#, options: [.caseInsensitive]),
                      let m = re.firstMatch(in: tail, range: NSRange(location: 0, length: (tail as NSString).length)), m.numberOfRanges >= 2 {
                let tag = (tail as NSString).substring(with: m.range(at: 1))
                ordered.append(SubcoreChatElementDescriptor(kind: "card", icon: subcoreSalvageJsonField(tail, key: "icon") ?? "action", title: subcoreSalvageJsonField(tail, key: "title") ?? subcoreHumanizeTag(tag), blurb: subcoreSalvageJsonField(tail, key: "subtitle") ?? ""))
            }
        }
        working = String(working[..<r.lowerBound])
    }
    ordered.append(contentsOf: imgRes.images.map(\.elementDescriptor))
    let prose = subcoreCollapseWS(working)
    if !prose.isEmpty {
        let media = imgRes.images.first?.elementDescriptor
        let clipped = subcoreTruncate(prose, maxLen)
        return SubcoreReplyPreviewDisplay(kind: media?.kind, icon: media?.icon, title: nil, blurb: clipped, text: clipped)
    }
    if let d = ordered.first {
        return SubcoreReplyPreviewDisplay(kind: d.kind, icon: d.icon, title: d.title.isEmpty ? nil : d.title, blurb: d.blurb, text: subcoreJoinTitleBlurb(d.title, d.blurb, maxLen))
    }
    return SubcoreReplyPreviewDisplay(kind: nil, icon: nil, title: nil, blurb: "", text: "")
}

private func subcoreBuildReplyPreview(id: Int, sender: String, rawContent: String) -> ReplyPreview {
    let s = subcoreSummarizeMessageForReply(rawContent, maxLen: 110)
    return ReplyPreview(id: id, sender: sender, snippet: s.text.isEmpty ? (s.title ?? "Message") : s.text, kind: s.kind, icon: s.icon, title: s.title, blurb: s.blurb.isEmpty ? nil : s.blurb)
}

private func subcoreResolveReplyPreview(_ preview: ReplyPreview, maxLen: Int = 90) -> SubcoreReplyPreviewDisplay {
    let explicitKind = preview.kind?.trimmingCharacters(in: .whitespacesAndNewlines)
    let explicitIcon = preview.icon?.trimmingCharacters(in: .whitespacesAndNewlines)
    let explicitTitle = preview.title.map(subcoreCollapseWS)
    if let kind = explicitKind, !kind.isEmpty {
        var blurb = subcoreCollapseWS(preview.blurb ?? "")
        if blurb.isEmpty {
            let clean = subcoreCollapseWS(preview.snippet)
            if let t = explicitTitle, !t.isEmpty {
                let prefix = "\(t) — "
                if clean.hasPrefix(prefix) { blurb = subcoreCollapseWS(String(clean.dropFirst(prefix.count))) }
                else if clean.caseInsensitiveCompare(t) != .orderedSame { blurb = clean }
            } else { blurb = clean }
        }
        let title: String? = (explicitTitle?.isEmpty == false) ? explicitTitle : (blurb.isEmpty ? subcoreFallbackTitle(forKind: kind) : nil)
        let text = subcoreJoinTitleBlurb(title ?? "", blurb, maxLen)
        return SubcoreReplyPreviewDisplay(kind: kind, icon: (explicitIcon?.isEmpty == false) ? explicitIcon : subcoreIconKey(forKind: kind), title: title, blurb: blurb, text: text.isEmpty ? subcoreFallbackTitle(forKind: kind) : text)
    }
    let parsed = subcoreSummarizeMessageForReply(preview.snippet, maxLen: maxLen)
    if parsed.kind != nil || !parsed.text.isEmpty {
        return SubcoreReplyPreviewDisplay(kind: parsed.kind, icon: parsed.icon, title: parsed.title, blurb: parsed.blurb, text: parsed.text.isEmpty ? (parsed.title ?? "Message") : parsed.text)
    }
    if let t = explicitTitle, !t.isEmpty { let c = subcoreTruncate(t, maxLen); return SubcoreReplyPreviewDisplay(kind: nil, icon: nil, title: c, blurb: "", text: c) }
    return SubcoreReplyPreviewDisplay(kind: nil, icon: nil, title: nil, blurb: "Message", text: "Message")
}

private func subcorePlainSnippet(_ raw: String, maxLen: Int = 110) -> String {
    subcoreSummarizeMessageForReply(raw, maxLen: maxLen).text
}

/// Non-publishing gesture state box so vertical ScrollView drags never schedule SwiftUI body diffs.
private final class SwipeAxisTracker {
    /// 0 = undecided, 1 = horizontal reply swipe, -1 = vertical scroll (yield to ScrollView)
    var axisLock: Int = 0
}

private struct SubcoreSwipeToReplyModifier: ViewModifier {
    let enabled: Bool
    let onReply: () -> Void

    @State private var offsetX: CGFloat = 0
    @State private var armed: Bool = false
    @State private var tracker = SwipeAxisTracker()

    private let triggerThreshold: CGFloat = 46
    private let maxPull: CGFloat = 66

    func body(content: Content) -> some View {
        content
            .offset(x: offsetX)
            .background(alignment: .leading) {
                if offsetX > 3 {
                    let progress = min(1.0, Double(offsetX / triggerThreshold))
                    Image(systemName: "arrowshape.turn.up.left.fill")
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(armed ? Color.white : SubcoreTheme.accent)
                        .frame(width: 28, height: 28)
                        .background(
                            (armed ? SubcoreTheme.accent : SubcoreTheme.accent.opacity(0.16)),
                            in: Circle()
                        )
                        .scaleEffect(0.65 + progress * 0.35)
                        .opacity(progress)
                        .padding(.leading, 4)
                }
            }
            .simultaneousGesture(
                DragGesture(minimumDistance: 16, coordinateSpace: .local)
                    .onChanged { value in
                        guard enabled else { return }
                        let dx = value.translation.width
                        let dy = value.translation.height
                        if tracker.axisLock == 0 {
                            if dx > 14 && dx > abs(dy) * 1.8 {
                                tracker.axisLock = 1
                            } else {
                                tracker.axisLock = -1
                            }
                        }
                        guard tracker.axisLock == 1 else { return }
                        guard dx > 0 else {
                            if offsetX > 0 { offsetX = 0; armed = false }
                            return
                        }
                        let pulled = min(maxPull, dx * 0.65)
                        offsetX = pulled
                        let nowArmed = pulled >= triggerThreshold
                        if nowArmed && !armed {
                            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                        }
                        armed = nowArmed
                    }
                    .onEnded { _ in
                        let wasReplyDrag = tracker.axisLock == 1 && offsetX > 0
                        let shouldFire = wasReplyDrag && armed
                        tracker.axisLock = 0
                        if armed { armed = false }
                        if offsetX > 0 {
                            withAnimation(.spring(response: 0.28, dampingFraction: 0.72)) {
                                offsetX = 0
                            }
                        }
                        if shouldFire {
                            onReply()
                        }
                    }
            )
    }
}

private struct SubcoreReplyBannerView: View {
    let preview: ReplyPreview
    let onCancel: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            RoundedRectangle(cornerRadius: 2, style: .continuous)
                .fill(SubcoreTheme.accent)
                .frame(width: 3, height: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text("Replying to \(preview.sender)")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.accent)
                    .lineLimit(1)
                SubcoreReplyPreviewContentLine(display: subcoreResolveReplyPreview(preview, maxLen: 90), fontSize: 12, lineLimit: 1)
            }
            Spacer()
            Button(action: onCancel) {
                Image(systemName: "xmark")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(SubcoreTheme.secondary)
                    .frame(width: 24, height: 24)
                    .background(SubcoreTheme.elevated, in: Circle())
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 7)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .stroke(SubcoreTheme.hairline, lineWidth: 1)
        )
    }
}

private struct SubcoreQuotedReplyChip: View {
    let preview: ReplyPreview
    let agentName: String
    let alignTrailing: Bool

    private var displaySender: String {
        if preview.sender == "assistant" { return agentName.isEmpty ? "Agent" : agentName }
        if preview.sender == "user" { return "You" }
        return preview.sender
    }

    var body: some View {
        HStack(spacing: 7) {
            RoundedRectangle(cornerRadius: 2, style: .continuous)
                .fill(SubcoreTheme.accent.opacity(0.85))
                .frame(width: 2.5)
            VStack(alignment: .leading, spacing: 1) {
                Text(displaySender)
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(SubcoreTheme.accent)
                    .lineLimit(1)
                SubcoreReplyPreviewContentLine(display: subcoreResolveReplyPreview(preview, maxLen: 110), fontSize: 11.5, lineLimit: 2)
            }
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 5)
        .background(SubcoreTheme.chipFill, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 11, style: .continuous)
                .stroke(SubcoreTheme.hairline, lineWidth: 1)
        )
        .frame(maxWidth: 260, alignment: alignTrailing ? .trailing : .leading)
    }
}

private struct SubcoreReactionsBar: View {
    let reactions: [MessageReaction]
    let alignTrailing: Bool
    let onTap: (String) -> Void

    private func shortWhoLabel(_ by: [String]) -> String {
        let cleaned = by.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        guard !cleaned.isEmpty else { return "" }
        if cleaned.count == 1 { return cleaned[0] }
        if cleaned.count == 2 { return "\(cleaned[0]), \(cleaned[1])" }
        return "\(cleaned[0]) +\(cleaned.count - 1)"
    }

    var body: some View {
        HStack(spacing: 5) {
            if alignTrailing { Spacer(minLength: 0) }
            ForEach(reactions) { r in
                let whoLabel = shortWhoLabel(r.by)
                Button {
                    onTap(r.emoji)
                } label: {
                    HStack(spacing: 4) {
                        Text(r.emoji)
                            .font(.system(size: 13))
                        if !whoLabel.isEmpty {
                            Text(whoLabel)
                                .font(.system(size: 10.5, weight: .medium))
                                .foregroundStyle(SubcoreTheme.secondary)
                                .lineLimit(1)
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(SubcoreTheme.elevated, in: Capsule())
                    .overlay(
                        Capsule().stroke(SubcoreTheme.chipStroke, lineWidth: 1)
                    )
                }
                .buttonStyle(.plain)
                .contextMenu {
                    Section("Reacted with \(r.emoji)") {
                        ForEach(r.by, id: \.self) { person in
                            Text(person)
                        }
                    }
                    Button("Toggle my \(r.emoji)") {
                        onTap(r.emoji)
                    }
                }
            }
            if !alignTrailing { Spacer(minLength: 0) }
        }
    }
}
