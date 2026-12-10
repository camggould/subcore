import AVFoundation
import PhotosUI
import Speech
import SwiftUI

struct ChatView: View {
    @EnvironmentObject var hub: HubClient
    let onOpenSettings: () -> Void

    @State private var draft = ""
    @State private var selectedPhotoItem: PhotosPickerItem?
    @State private var pendingImageData: Data?
    @State private var activeSandbox: SandboxTarget?
    @State private var showVoiceSheet = false
    @State private var timestampReveal: CGFloat = 0
    @FocusState private var composerFocused: Bool

    private var activeMode: String {
        hub.snapshot?.policy.mode ?? "Clear"
    }

    private var hrLabel: String? {
        guard let hr = hub.snapshot?.latestTick?.hrBpm else { return nil }
        return "\(Int(hr.rounded())) bpm"
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                headerBar

                if !hub.isConfigured {
                    unconfiguredEmptyState
                } else {
                    chatStream
                    if let imgData = pendingImageData, let uiImg = UIImage(data: imgData) {
                        pendingImagePreviewBar(uiImg)
                    }
                    ZStack(alignment: .bottom) {
                        VStack(spacing: 0) {
                            if let studio = hub.snapshot?.studio, studio.active {
                                FlowStudioCard(
                                    studio: studio,
                                    avatarURL: agentAvatarURL,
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
            }
            .background(SubcoreTheme.canvas.ignoresSafeArea())
            .toolbar(.hidden, for: .navigationBar)
            .sheet(item: $activeSandbox) { target in
                SandboxSheetView(title: target.title, url: target.url)
            }
            .sheet(isPresented: $showVoiceSheet) {
                LocalVoiceSheetView(agentName: agentName)
                    .environmentObject(hub)
            }
            .onChange(of: selectedPhotoItem) { _, item in
                guard let item else { return }
                Task {
                    if let raw = try? await item.loadTransferable(type: Data.self),
                       let uiImg = UIImage(data: raw) {
                        let resized = Self.downscaleImage(uiImg, maxDim: 1600)
                        if let jpeg = resized.jpegData(compressionQuality: 0.82) {
                            await MainActor.run {
                                pendingImageData = jpeg
                            }
                        }
                    }
                    await MainActor.run {
                        selectedPhotoItem = nil
                    }
                }
            }
        }
    }

    private static func downscaleImage(_ image: UIImage, maxDim: CGFloat) -> UIImage {
        let size = image.size
        let longest = max(size.width, size.height)
        guard longest > maxDim else { return image }
        let scale = maxDim / longest
        let target = CGSize(width: size.width * scale, height: size.height * scale)
        let renderer = UIGraphicsImageRenderer(size: target)
        return renderer.image { _ in
            image.draw(in: CGRect(origin: .zero, size: target))
        }
    }

    private func pendingImagePreviewBar(_ image: UIImage) -> some View {
        HStack(spacing: 10) {
            Image(uiImage: image)
                .resizable()
                .scaledToFill()
                .frame(width: 44, height: 44)
                .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(Color.white.opacity(0.14), lineWidth: 1))
            VStack(alignment: .leading, spacing: 2) {
                Text("Photo attached")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Text("\(agentName) will view this image")
                    .font(.caption2)
                    .foregroundStyle(SubcoreTheme.secondary)
            }
            Spacer()
            Button {
                pendingImageData = nil
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(SubcoreTheme.secondary)
                    .frame(width: 24, height: 24)
                    .background(SubcoreTheme.elevated, in: Circle())
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
        .padding(.horizontal, 14)
        .padding(.top, 6)
    }

    private var agentName: String {
        let n = hub.snapshot?.identity?.name.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return n.isEmpty ? "Subcore" : n
    }

    private var agentAvatarURL: URL? {
        guard let avPath = hub.snapshot?.identity?.avatarUrl else { return nil }
        return hub.resolvedAssetURL(avPath)
    }

    private var isStudioActive: Bool {
        hub.snapshot?.studio?.active == true
    }

    private var isAgentThinking: Bool {
        hub.isSending || hub.isExploring || (hub.snapshot?.chatInFlight == true) || isStudioActive
    }

    private var shouldShowPendingOutgoing: Bool {
        guard let pending = hub.pendingOutgoingMessage else { return false }
        let tail = (hub.snapshot?.chatHistory ?? []).suffix(6)
        if tail.contains(where: { $0.role == "user" && $0.content.trimmingCharacters(in: .whitespacesAndNewlines) == pending }) {
            return false
        }
        return true
    }

    private var headerBar: some View {
        HStack(spacing: 12) {
            HStack(spacing: 9) {
                AgentAvatarView(
                    url: agentAvatarURL,
                    fallbackTint: SubcoreTheme.vibeColor(for: activeMode),
                    size: 28
                )
                Text(agentName)
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(SubcoreTheme.fg)
            }

            Spacer()

            if hub.isConfigured {
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    showVoiceSheet = true
                } label: {
                    Image(systemName: "waveform")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(SubcoreTheme.accent)
                        .frame(width: 30, height: 30)
                        .background(SubcoreTheme.card, in: Circle())
                        .overlay(Circle().stroke(SubcoreTheme.hairline, lineWidth: 1))
                }
                .accessibilityLabel("Local Voice Mode")
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(SubcoreTheme.surface)
        .overlay(alignment: .bottom) {
            Rectangle().fill(SubcoreTheme.hairline).frame(height: 0.5)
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
                        Text(hub.snapshot?.identity?.tagline ?? hub.snapshot?.policy.rationale ?? "Tuned to your live vibe from COROS biometrics and iPhone signals.")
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
                                imessageTimeDivider(for: msgDate)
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

                    if shouldShowPendingOutgoing || hub.pendingOutgoingImageData != nil {
                        let userBubbleBg = hub.agentBubbleColor
                        let userBubbleFg = userBubbleBg.contrastingForeground
                        HStack {
                            Spacer(minLength: 48)
                            VStack(alignment: .trailing, spacing: 6) {
                                if let data = hub.pendingOutgoingImageData, let img = UIImage(data: data) {
                                    Image(uiImage: img)
                                        .resizable()
                                        .scaledToFill()
                                        .frame(maxWidth: 220, maxHeight: 220)
                                        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                                }
                                if let pending = hub.pendingOutgoingMessage, !pending.isEmpty {
                                    Text(pending)
                                        .font(.system(size: 15))
                                        .foregroundStyle(userBubbleFg)
                                        .padding(.horizontal, 14)
                                        .padding(.vertical, 10)
                                        .background(userBubbleBg, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                                }
                            }
                        }
                        .id("pending-outgoing")
                    }

                    if hub.isSending || hub.isExploring || (hub.snapshot?.chatInFlight == true) {
                        ImessageTypingIndicator(
                            avatarURL: agentAvatarURL,
                            fallbackTint: SubcoreTheme.vibeColor(for: activeMode),
                            bubbleTint: Color(hex: 0x22222A)
                        )
                        .id("sending-indicator")
                    }

                    Color.clear.frame(height: 2).id("bottom-anchor")
                }
                .padding(.horizontal, 16)
                .padding(.top, 10)
                .padding(.bottom, 6)
            }
            .simultaneousGesture(
                DragGesture(minimumDistance: 16, coordinateSpace: .local)
                    .onChanged { value in
                        let dx = value.translation.width
                        let dy = value.translation.height
                        guard abs(dx) > abs(dy) * 1.35 else { return }
                        if dx < 0 {
                            timestampReveal = min(58, max(0, -dx * 0.75))
                        } else if timestampReveal > 0 {
                            timestampReveal = max(0, timestampReveal - dx * 0.6)
                        }
                    }
                    .onEnded { _ in
                        withAnimation(.spring(response: 0.28, dampingFraction: 0.85)) {
                            timestampReveal = 0
                        }
                    }
            )
            .scrollDismissesKeyboard(.interactively)
            .refreshable {
                await hub.refreshSnapshot()
            }
            .onChange(of: hub.snapshot?.chatHistory.last?.stableId) { _, newLastId in
                guard let newLastId else { return }
                withAnimation(.easeOut(duration: 0.22)) {
                    proxy.scrollTo(newLastId, anchor: .bottom)
                }
            }
            .onChange(of: hub.isSending) { _, sending in
                if sending {
                    withAnimation(.easeOut(duration: 0.2)) {
                        proxy.scrollTo("sending-indicator", anchor: .bottom)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func imessageTimeDivider(for date: Date) -> some View {
        let parts = ChatTimeFormatter.dividerParts(for: date)
        HStack(spacing: 4) {
            Spacer()
            Text(parts.lead)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(SubcoreTheme.faint)
            Text(parts.tail)
                .font(.system(size: 11, weight: .regular))
                .foregroundStyle(SubcoreTheme.faint)
            Spacer()
        }
        .padding(.top, 10)
        .padding(.bottom, 4)
    }

    @ViewBuilder
    private func messageRow(_ msg: ChatMessage, date: Date?, showSenderLabel: Bool, showAvatar: Bool) -> some View {
        let clockLabel = date.map { ChatTimeFormatter.shortClock(for: $0) }
        let revealProgress = min(1.0, Double(timestampReveal / 48.0))

        ZStack(alignment: .trailing) {
            if let clockLabel, timestampReveal > 2 {
                Text(clockLabel)
                    .font(.system(size: 11, weight: .medium))
                    .monospacedDigit()
                    .foregroundStyle(SubcoreTheme.faint)
                    .opacity(revealProgress)
                    .frame(width: 54, alignment: .trailing)
                    .offset(x: 54 - timestampReveal)
            }

            messageRowBody(msg, showSenderLabel: showSenderLabel, showAvatar: showAvatar)
                .offset(x: -timestampReveal)
        }
        .clipped()
    }

    @ViewBuilder
    private func messageRowBody(_ msg: ChatMessage, showSenderLabel: Bool, showAvatar: Bool) -> some View {
        if msg.role == "user" {
            let parsedImgs = extractChatImages(from: msg.content)
            let userBubbleBg = hub.agentBubbleColor
            let userBubbleFg = userBubbleBg.contrastingForeground
            HStack {
                Spacer(minLength: 52)
                VStack(alignment: .trailing, spacing: 6) {
                    ForEach(parsedImgs.images, id: \.self) { imgPath in
                        if let imgURL = hub.resolvedAssetURL(imgPath) {
                            AsyncImage(url: imgURL) { phase in
                                switch phase {
                                case .success(let image):
                                    image
                                        .resizable()
                                        .scaledToFill()
                                        .frame(maxWidth: 230, maxHeight: 230)
                                        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                                        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(Color.white.opacity(0.14), lineWidth: 1))
                                default:
                                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                                        .fill(SubcoreTheme.card)
                                        .frame(width: 180, height: 140)
                                }
                            }
                        }
                    }
                    if !parsedImgs.cleaned.isEmpty {
                        Text(parsedImgs.cleaned)
                            .font(.system(size: 15))
                            .foregroundStyle(userBubbleFg)
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                            .background(userBubbleBg, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                    }
                }
            }
        } else {
            let parsedImgs = extractChatImages(from: sanitizedDisplayText(msg.content))
            let parsedBsky = extractBskyCards(from: parsedImgs.cleaned)
            let parsedActions = extractActionCards(from: parsedBsky.cleaned)
            let cleaned = parsedActions.cleaned
            let bskyCards = parsedBsky.cards
            let actionCards = parsedActions.actions
            let sandboxPaths = extractSandboxPaths(from: msg.content)
            let bubbleBg = Color(hex: 0x1D1D24)
            let bubbleFg = SubcoreTheme.fg

            HStack(alignment: .bottom, spacing: 8) {
                if showAvatar {
                    AgentAvatarView(
                        url: agentAvatarURL,
                        fallbackTint: SubcoreTheme.vibeColor(for: activeMode),
                        size: 26
                    )
                } else {
                    Color.clear.frame(width: 26, height: 1)
                }

                VStack(alignment: .leading, spacing: 6) {
                    if showSenderLabel {
                        Text(agentName)
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(SubcoreTheme.secondary)
                            .padding(.leading, 4)
                    }

                    ForEach(parsedImgs.images, id: \.self) { imgPath in
                        if let imgURL = hub.resolvedAssetURL(imgPath) {
                            AsyncImage(url: imgURL) { phase in
                                switch phase {
                                case .success(let image):
                                    image
                                        .resizable()
                                        .scaledToFill()
                                        .frame(maxWidth: 240, maxHeight: 240)
                                        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                                default:
                                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                                        .fill(SubcoreTheme.card)
                                        .frame(width: 180, height: 140)
                                }
                            }
                        }
                    }

                    if !cleaned.isEmpty {
                        Group {
                            if let md = try? AttributedString(
                                markdown: cleaned,
                                options: AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
                            ) {
                                Text(md)
                            } else {
                                Text(cleaned)
                            }
                        }
                        .font(.system(size: 15.5))
                        .lineSpacing(2.5)
                        .foregroundStyle(bubbleFg)
                        .tint(Color(hex: 0x7DD3FC))
                        .textSelection(.enabled)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 10)
                        .background(
                            RoundedRectangle(cornerRadius: 18, style: .continuous)
                                .fill(bubbleBg)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 18, style: .continuous)
                                .stroke(Color.white.opacity(0.08), lineWidth: 1)
                        )
                    }

                    ForEach(bskyCards) { card in
                        blueskyPostCardView(card)
                    }

                    if !actionCards.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            ForEach(actionCards) { action in
                                actionCardChipView(action)
                            }
                        }
                        .padding(.top, 2)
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
                    }
                }

                Spacer(minLength: 40)
            }
        }
    }

    private func extractChatImages(from raw: String) -> (cleaned: String, images: [String]) {
        let pattern = #"\[\[image:(/gallery/[A-Za-z0-9._\-]+)\]\]"#
        guard let regex = try? NSRegularExpression(pattern: pattern, options: []) else {
            return (raw, [])
        }
        let ns = raw as NSString
        let matches = regex.matches(in: raw, range: NSRange(location: 0, length: ns.length))
        if matches.isEmpty { return (raw, []) }
        var images: [String] = []
        let mutable = NSMutableString(string: raw)
        for m in matches.reversed() {
            if m.numberOfRanges >= 2 {
                images.insert(ns.substring(with: m.range(at: 1)), at: 0)
            }
            mutable.replaceCharacters(in: m.range, with: "")
        }
        let cleaned = (mutable as String).trimmingCharacters(in: .whitespacesAndNewlines)
        return (cleaned, images)
    }

    private func extractBskyCards(from raw: String) -> (cleaned: String, cards: [BskyPostCardPayload]) {
        let pattern = #"\[\[bsky_post:(\{[^\n]*?\})\]\]"#
        guard let regex = try? NSRegularExpression(pattern: pattern, options: []) else {
            return (raw, [])
        }
        let ns = raw as NSString
        let matches = regex.matches(in: raw, range: NSRange(location: 0, length: ns.length))
        if matches.isEmpty { return (raw, []) }

        var cards: [BskyPostCardPayload] = []
        let mutable = NSMutableString(string: raw)
        for m in matches.reversed() {
            if m.numberOfRanges >= 2 {
                let jsonStr = ns.substring(with: m.range(at: 1))
                if let data = jsonStr.data(using: .utf8),
                   let payload = try? JSONDecoder().decode(BskyPostCardPayload.self, from: data) {
                    cards.insert(payload, at: 0)
                }
            }
            mutable.replaceCharacters(in: m.range, with: "")
        }
        let cleaned = (mutable as String).trimmingCharacters(in: .whitespacesAndNewlines)
        return (cleaned, cards)
    }

    private func extractActionCards(from raw: String) -> (cleaned: String, actions: [ActionCardPayload]) {
        let pattern = #"\[\[action_card:(\{[^\n]*?\})\]\]"#
        guard let regex = try? NSRegularExpression(pattern: pattern, options: []) else {
            return (raw, [])
        }
        let ns = raw as NSString
        let matches = regex.matches(in: raw, range: NSRange(location: 0, length: ns.length))
        if matches.isEmpty { return (raw, []) }

        var actions: [ActionCardPayload] = []
        let mutable = NSMutableString(string: raw)
        for m in matches.reversed() {
            if m.numberOfRanges >= 2 {
                let jsonStr = ns.substring(with: m.range(at: 1))
                if let data = jsonStr.data(using: .utf8),
                   let payload = try? JSONDecoder().decode(ActionCardPayload.self, from: data) {
                    actions.insert(payload, at: 0)
                }
            }
            mutable.replaceCharacters(in: m.range, with: "")
        }
        let cleaned = (mutable as String).trimmingCharacters(in: .whitespacesAndNewlines)
        return (cleaned, actions)
    }

    private func actionChipStyle(for kind: String) -> (icon: String, tint: Color) {
        switch kind {
        case "bluesky_like": return ("heart.fill", Color(hex: 0xF472B6))
        case "bluesky_repost": return ("arrow.2.squarepath", Color(hex: 0x34D399))
        case "bluesky_follow": return ("person.badge.plus", Color(hex: 0x38BDF8))
        case "bluesky_unfollow": return ("person.badge.minus", Color(hex: 0x94A3B8))
        case "bluesky_profile": return ("sparkles", Color(hex: 0x38BDF8))
        case "bluesky_scroll": return ("wind", Color(hex: 0x38BDF8))
        case "music_play": return ("play.circle.fill", Color(hex: 0xFB7185))
        case "music_queue": return ("music.note", Color(hex: 0xFB7185))
        case "playlist_add", "playlist_remove", "playlist_rename": return ("music.note.list", Color(hex: 0xF43F5E))
        case "totem_home": return ("house.fill", Color(hex: 0xFBBF24))
        case "schedule": return ("bell.badge.fill", Color(hex: 0xA78BFA))
        case "studio_complete": return ("checkmark.seal.fill", Color(hex: 0x34D399))
        case "studio_halt": return ("pause.circle.fill", Color(hex: 0xFBBF24))
        default: return ("bolt.fill", Color(hex: 0x93C5FD))
        }
    }

    @ViewBuilder
    private func actionCardChipView(_ action: ActionCardPayload) -> some View {
        let style = actionChipStyle(for: action.kind)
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
                Text(action.title)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                if let sub = action.subtitle, !sub.isEmpty {
                    Text(sub)
                        .font(.caption2)
                        .foregroundStyle(SubcoreTheme.secondary)
                        .lineLimit(1)
                }
            }
            if action.url != nil {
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

        if let urlStr = action.url, let url = URL(string: urlStr) {
            Link(destination: url) { chipBody }
        } else {
            chipBody
        }
    }

    private func blueskyPostCardView(_ card: BskyPostCardPayload) -> some View {
        let handle = card.handle.trimmingCharacters(in: CharacterSet(charactersIn: "@"))
        let isSelf = (card.isSelf ?? true) && handle.lowercased() == "subcortical.org"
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

    private func sanitizedDisplayText(_ raw: String) -> String {
        if let range = raw.range(of: "<sandbox_", options: .caseInsensitive) {
            let prefix = raw[..<range.lowerBound].trimmingCharacters(in: .whitespacesAndNewlines)
            return prefix.isEmpty ? "_(Sandbox snippet was truncated)_" : "\(prefix)\n\n_(Sandbox snippet was truncated)_"
        }
        return raw
    }

    private func extractSandboxPaths(from text: String) -> [String] {
        let pattern = "/sandbox/[A-Za-z0-9._\\-/]+\\.(?:html|svg)"
        guard let regex = try? NSRegularExpression(pattern: pattern, options: .caseInsensitive) else {
            return []
        }
        let ns = text as NSString
        let matches = regex.matches(in: text, range: NSRange(location: 0, length: ns.length))
        var seen = Set<String>()
        var out: [String] = []
        for m in matches {
            let path = ns.substring(with: m.range)
            if seen.insert(path).inserted {
                out.append(path)
            }
        }
        return out
    }

    private var composerBar: some View {
        ZStack(alignment: .topLeading) {
            // Snapchat-style peeking PFP behind the top rim of the chat box when present / thinking
            // (yields cleanly to the FlowStudioCard orb while a studio session is active)
            if hub.isConnected && !isStudioActive {
                peekingAgentAvatar
                    .padding(.leading, 22)
                    .offset(y: isAgentThinking ? -27 : -18)
                    .animation(.spring(response: 0.42, dampingFraction: 0.68), value: isAgentThinking)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
                    .zIndex(0)
            }

            HStack(alignment: .bottom, spacing: 10) {
                PhotosPicker(selection: $selectedPhotoItem, matching: .images) {
                    Image(systemName: "plus")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(pendingImageData != nil ? hub.agentBubbleColor : SubcoreTheme.secondary)
                        .frame(width: 32, height: 32)
                        .background(SubcoreTheme.elevated, in: Circle())
                }
                .accessibilityLabel("Share a photo")

                TextField("Message \(agentName)…", text: $draft, axis: .vertical)
                    .lineLimit(1...5)
                    .font(.system(size: 15))
                    .foregroundStyle(SubcoreTheme.fg)
                    .focused($composerFocused)
                    .submitLabel(.send)
                    .onSubmit(submit)

                let canSend = (!draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || pendingImageData != nil) && !hub.isSending
                Button(action: submit) {
                    Image(systemName: "arrow.up")
                        .font(.system(size: 14, weight: .bold))
                        .foregroundStyle(
                            canSend
                                ? hub.agentBubbleColor.contrastingForeground
                                : Color.white
                        )
                        .frame(width: 32, height: 32)
                        .background(
                            canSend
                                ? hub.agentBubbleColor
                                : SubcoreTheme.elevated,
                            in: Circle()
                        )
                }
                .disabled(!canSend)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
            .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 22, style: .continuous)
                    .stroke(isAgentThinking ? hub.agentBubbleColor.opacity(0.42) : SubcoreTheme.hairline, lineWidth: 1)
            )
            .zIndex(1)
        }
        .padding(.horizontal, 14)
        .padding(.top, (hub.isConnected && !isStudioActive) ? 24 : 0)
        .padding(.bottom, 10)
        .background(isStudioActive ? Color.clear : SubcoreTheme.canvas)
        .animation(.spring(response: 0.35, dampingFraction: 0.78), value: hub.isConnected)
    }

    private var peekingAgentAvatar: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { timeline in
            let t = timeline.date.timeIntervalSinceReferenceDate
            let bob = isAgentThinking ? sin(t * 4.4) * 2.4 : sin(t * 1.7) * 1.1
            let tilt = isAgentThinking ? sin(t * 2.8) * 5.5 : sin(t * 1.1) * 1.8

            ZStack(alignment: .topTrailing) {
                AgentAvatarView(
                    url: agentAvatarURL,
                    fallbackTint: SubcoreTheme.vibeColor(for: activeMode),
                    size: 40
                )
                .overlay(
                    Circle().stroke(
                        isAgentThinking ? hub.agentBubbleColor : Color.white.opacity(0.22),
                        lineWidth: isAgentThinking ? 1.8 : 1.1
                    )
                )
                .shadow(color: (isAgentThinking ? hub.agentBubbleColor : .black).opacity(0.45), radius: 8, y: 2)

                Circle()
                    .fill(isAgentThinking ? hub.agentBubbleColor : Color(hex: 0x34D399))
                    .frame(width: 9, height: 9)
                    .overlay(Circle().stroke(SubcoreTheme.canvas, lineWidth: 1.5))
                    .offset(x: 1, y: 1)
            }
            .rotationEffect(.degrees(tilt))
            .offset(y: bob)
        }
        .onTapGesture {
            UIImpactFeedbackGenerator(style: .soft).impactOccurred()
        }
    }

    private func submit() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        if let imgData = pendingImageData {
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            draft = ""
            pendingImageData = nil
            Task { await hub.sendImageMessage(imageData: imgData, mimeType: "image/jpeg", caption: text.isEmpty ? nil : text) }
            return
        }
        guard !text.isEmpty else { return }
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        draft = ""
        Task { await hub.sendChatOrCommand(text) }
    }
}

private enum ChatTimeFormatter {
    private static let isoFractional: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()

    private static let isoPlain: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime]
        return f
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
        isoFractional.date(from: raw) ?? isoPlain.date(from: raw)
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
final class LocalVoiceSessionController: ObservableObject {
    @Published var isListening = false
    @Published var isThinking = false
    @Published var liveTranscript = ""
    @Published var lastReply = ""
    @Published var speakerBadge = "Acoustic voiceprint ready"
    @Published var errorMessage: String?

    private let audioEngine = AVAudioEngine()
    private var recognitionRequest: SFSpeechAudioBufferRecognitionRequest?
    private var recognitionTask: SFSpeechRecognitionTask?
    private var audioPlayer: AVAudioPlayer?
    private let pcmLock = NSLock()
    private var pcmSamples: [Int16] = []

    func toggleListening(hub: HubClient) {
        if isListening {
            stopAndSend(hub: hub)
        } else {
            startListening()
        }
    }

    func stopAll() {
        audioPlayer?.stop()
        if isListening {
            audioEngine.stop()
            audioEngine.inputNode.removeTap(onBus: 0)
            recognitionRequest?.endAudio()
            recognitionTask?.cancel()
            isListening = false
        }
    }

    private func startListening() {
        errorMessage = nil
        audioPlayer?.stop()
        SFSpeechRecognizer.requestAuthorization { [weak self] auth in
            Task { @MainActor in
                guard let self else { return }
                guard auth == .authorized else {
                    self.errorMessage = "Enable Speech Recognition in iOS Settings for Voice Mode."
                    return
                }
                self.beginAudioCapture()
            }
        }
    }

    private func beginAudioCapture() {
        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.playAndRecord, mode: .spokenAudio, options: [.defaultToSpeaker, .allowBluetooth])
            try session.setActive(true, options: .notifyOthersOnDeactivation)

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
                while Int(pos) < frames {
                    let s = max(-1.0, min(1.0, channel[Int(pos)]))
                    downsampled.append(Int16(s * 32767.0))
                    pos += strideRatio
                }
                self.pcmLock.lock()
                if self.pcmSamples.count < 16000 * 12 {
                    self.pcmSamples.append(contentsOf: downsampled)
                }
                self.pcmLock.unlock()
            }

            audioEngine.prepare()
            try audioEngine.start()
            isListening = true

            if let recognizer = SFSpeechRecognizer(locale: Locale(identifier: "en-US")) {
                recognitionTask = recognizer.recognitionTask(with: req) { [weak self] result, _ in
                    guard let self, let result else { return }
                    Task { @MainActor in
                        self.liveTranscript = result.bestTranscription.formattedString
                    }
                }
            }
        } catch {
            errorMessage = "Mic capture failed: \(error.localizedDescription)"
            isListening = false
        }
    }

    private func stopAndSend(hub: HubClient) {
        audioEngine.stop()
        audioEngine.inputNode.removeTap(onBus: 0)
        recognitionRequest?.endAudio()
        recognitionTask?.cancel()
        recognitionRequest = nil
        recognitionTask = nil
        isListening = false

        let tx = liveTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !tx.isEmpty else {
            errorMessage = "Didn't catch any speech — tap the mic to try again."
            return
        }

        pcmLock.lock()
        let samples = pcmSamples
        pcmSamples.removeAll()
        pcmLock.unlock()

        let pcmB64: String? = samples.count >= 4000 ? samples.withUnsafeBufferPointer { ptr in
            Data(buffer: ptr).base64EncodedString()
        } : nil

        isThinking = true
        Task {
            defer { isThinking = false }
            do {
                let res = try await hub.sendVoiceTurn(transcript: tx, pcm16Base64: pcmB64)
                lastReply = res.replyText
                if let spk = res.speaker {
                    let tag = spk.isNovel ? "New voice" : "\(Int((spk.similarity * 100).rounded()))% match"
                    speakerBadge = "\(spk.label) · \(tag) · trust \(Int((spk.trust * 100).rounded()))%"
                }
                if let b64 = res.audioBase64, let audioData = Data(base64Encoded: b64) {
                    try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .spokenAudio)
                    audioPlayer = try? AVAudioPlayer(data: audioData)
                    audioPlayer?.play()
                }
            } catch {
                errorMessage = error.localizedDescription
            }
        }
    }
}

struct LocalVoiceSheetView: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss
    let agentName: String

    @StateObject private var voice = LocalVoiceSessionController()

    var body: some View {
        NavigationStack {
            VStack(spacing: 22) {
                Spacer()

                ZStack {
                    Circle()
                        .fill(
                            (voice.isListening ? Color(hex: 0x38BDF8) : SubcoreTheme.accent)
                                .opacity(voice.isListening ? 0.22 : 0.12)
                        )
                        .frame(width: 148, height: 148)
                        .scaleEffect(voice.isListening ? 1.1 : 1.0)
                        .animation(.easeInOut(duration: 0.9).repeatForever(autoreverses: true), value: voice.isListening)

                    Button {
                        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                        voice.toggleListening(hub: hub)
                    } label: {
                        Image(systemName: voice.isListening ? "stop.fill" : "mic.fill")
                            .font(.system(size: 36, weight: .semibold))
                            .foregroundStyle(.white)
                            .frame(width: 96, height: 96)
                            .background(voice.isListening ? Color.red.opacity(0.85) : SubcoreTheme.accent, in: Circle())
                    }
                    .disabled(voice.isThinking)
                }

                Text(voice.speakerBadge)
                    .font(.caption.weight(.medium))
                    .foregroundStyle(Color(hex: 0x5EEAD4))
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(Color(hex: 0x14B8A6).opacity(0.14), in: Capsule())

                if voice.isThinking {
                    HStack(spacing: 8) {
                        ProgressView().tint(SubcoreTheme.accent)
                        Text("\(agentName) is thinking…")
                            .font(.subheadline)
                            .foregroundStyle(SubcoreTheme.secondary)
                    }
                } else if !voice.liveTranscript.isEmpty {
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

                Text("100% local · on-device speech + pure-Rust voiceprint + Mac Hub audio")
                    .font(.caption2)
                    .foregroundStyle(SubcoreTheme.faint)
                    .padding(.bottom, 12)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(SubcoreTheme.canvas.ignoresSafeArea())
            .navigationTitle("Voice · \(agentName)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") {
                        voice.stopAll()
                        dismiss()
                    }
                }
            }
            .onDisappear {
                voice.stopAll()
            }
        }
    }
}
