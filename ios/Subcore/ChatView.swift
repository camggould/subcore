import SwiftUI

struct ChatView: View {
    @EnvironmentObject var hub: HubClient
    let onOpenSettings: () -> Void

    @State private var draft = ""
    @State private var activeSandbox: SandboxTarget?
    @State private var studioExpanded = false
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
                    if let studio = hub.snapshot?.studio, studio.active {
                        liveStudioCard(studio)
                            .padding(.horizontal, 14)
                            .padding(.top, 6)
                            .transition(.move(edge: .bottom).combined(with: .opacity))
                    }
                    composerBar
                }
            }
            .background(SubcoreTheme.canvas.ignoresSafeArea())
            .toolbar(.hidden, for: .navigationBar)
            .sheet(item: $activeSandbox) { target in
                SandboxSheetView(title: target.title, url: target.url)
            }
        }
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
        hub.isSending || hub.isExploring || isStudioActive
    }

    private var shouldShowPendingOutgoing: Bool {
        guard let pending = hub.pendingOutgoingMessage else { return false }
        if let last = hub.snapshot?.chatHistory.last,
           last.role == "user",
           last.content.trimmingCharacters(in: .whitespacesAndNewlines) == pending {
            return false
        }
        return true
    }

    private var headerBar: some View {
        HStack(spacing: 12) {
            HStack(spacing: 8) {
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

            Button {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                Task { await hub.syncCorosNow() }
            } label: {
                HStack(spacing: 6) {
                    if hub.isSyncing {
                        ProgressView()
                            .controlSize(.mini)
                            .tint(SubcoreTheme.accent)
                    } else {
                        Circle()
                            .fill(hub.isConnected ? SubcoreTheme.vibeColor(for: activeMode) : SubcoreTheme.faint)
                            .frame(width: 7, height: 7)
                    }
                    Text(hrLabel.map { "\(activeMode) · \($0)" } ?? activeMode)
                        .font(.system(size: 12, weight: .medium))
                        .monospacedDigit()
                        .foregroundStyle(SubcoreTheme.fg)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .background(SubcoreTheme.card, in: Capsule())
                .overlay(Capsule().stroke(SubcoreTheme.hairline, lineWidth: 1))
            }
            .disabled(!hub.isConfigured || hub.isSyncing)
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
                LazyVStack(alignment: .leading, spacing: 18) {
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

                    let messages = hub.snapshot?.chatHistory ?? []
                    ForEach(Array(messages.enumerated()), id: \.element.stableId) { idx, msg in
                        let prevRole = idx > 0 ? messages[idx - 1].role : nil
                        let nextRole = idx + 1 < messages.count ? messages[idx + 1].role : nil
                        let isFirstInGroup = prevRole != msg.role
                        let isLastInGroup = nextRole != msg.role
                        messageRow(
                            msg,
                            showSenderLabel: isFirstInGroup,
                            showAvatar: isLastInGroup
                        )
                        .id(msg.stableId)
                    }

                    if shouldShowPendingOutgoing, let pending = hub.pendingOutgoingMessage {
                        HStack {
                            Spacer(minLength: 48)
                            Text(pending)
                                .font(.system(size: 15))
                                .foregroundStyle(SubcoreTheme.fg.opacity(0.92))
                                .padding(.horizontal, 14)
                                .padding(.vertical, 10)
                                .background(Color(hex: 0x22222A), in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 18, style: .continuous)
                                        .stroke(SubcoreTheme.hairline, lineWidth: 1)
                                )
                        }
                        .id("pending-outgoing")
                    }

                    if hub.isSending || hub.isExploring {
                        ImessageTypingIndicator(
                            avatarURL: agentAvatarURL,
                            fallbackTint: SubcoreTheme.vibeColor(for: activeMode),
                            bubbleTint: hub.agentBubbleColor
                        )
                        .id("sending-indicator")
                    }

                    Color.clear.frame(height: 14).id("bottom-anchor")
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
            }
            .scrollDismissesKeyboard(.interactively)
            .refreshable {
                await hub.refreshSnapshot()
            }
            .onChange(of: hub.snapshot?.chatHistory.count) { _, _ in
                withAnimation(.easeOut(duration: 0.2)) {
                    proxy.scrollTo("bottom-anchor", anchor: .bottom)
                }
            }
            .onChange(of: hub.isSending) { _, sending in
                if sending {
                    withAnimation { proxy.scrollTo("bottom-anchor", anchor: .bottom) }
                }
            }
        }
    }

    @ViewBuilder
    private func messageRow(_ msg: ChatMessage, showSenderLabel: Bool, showAvatar: Bool) -> some View {
        if msg.role == "user" {
            HStack {
                Spacer(minLength: 52)
                Text(msg.content)
                    .font(.system(size: 15))
                    .foregroundStyle(SubcoreTheme.fg)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 10)
                    .background(Color(hex: 0x22222A), in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 18, style: .continuous)
                            .stroke(SubcoreTheme.hairline, lineWidth: 1)
                    )
            }
        } else {
            let cleaned = sanitizedDisplayText(msg.content)
            let sandboxPaths = extractSandboxPaths(from: msg.content)
            let bubbleBg = hub.agentBubbleColor
            let bubbleFg = bubbleBg.contrastingForeground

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

                VStack(alignment: .leading, spacing: 5) {
                    if showSenderLabel || msg.proactive {
                        Text(msg.proactive ? "\(agentName) · Check-in" : agentName)
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(SubcoreTheme.secondary)
                            .padding(.leading, 4)
                    }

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
                    .tint(bubbleFg.opacity(0.9))
                    .textSelection(.enabled)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 10)
                    .background(
                        RoundedRectangle(cornerRadius: 18, style: .continuous)
                            .fill(bubbleBg)
                    )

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
            if hub.isConnected {
                peekingAgentAvatar
                    .padding(.leading, 22)
                    .offset(y: isAgentThinking ? -27 : -18)
                    .animation(.spring(response: 0.42, dampingFraction: 0.68), value: isAgentThinking)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
                    .zIndex(0)
            }

            HStack(alignment: .bottom, spacing: 10) {
                Menu {
                    Button("/tinker Build a sandbox toy") {
                        Task { await hub.triggerCuriosityForage(topic: nil, mode: "sandbox_tinker") }
                    }
                    Button("/art Look at artwork") {
                        Task { await hub.triggerCuriosityForage(topic: nil, mode: "visual_art") }
                    }
                    Button("/explore Follow curiosity") {
                        Task { await hub.triggerCuriosityForage(topic: nil, mode: nil) }
                    }
                    Button("/note Log episodic context") {
                        draft = "/note "
                        composerFocused = true
                    }
                    Button("/sync Sync COROS now") {
                        Task { await hub.syncCorosNow() }
                    }
                    Button("/dream Run sleep consolidation") {
                        Task { await hub.triggerDreamCycle() }
                    }
                } label: {
                    Image(systemName: "plus")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(SubcoreTheme.secondary)
                        .frame(width: 32, height: 32)
                        .background(SubcoreTheme.elevated, in: Circle())
                }

                TextField("Message \(agentName) or /note…", text: $draft, axis: .vertical)
                    .lineLimit(1...5)
                    .font(.system(size: 15))
                    .foregroundStyle(SubcoreTheme.fg)
                    .focused($composerFocused)
                    .submitLabel(.send)
                    .onSubmit(submit)

                Button(action: submit) {
                    Image(systemName: "arrow.up")
                        .font(.system(size: 14, weight: .bold))
                        .foregroundStyle(
                            draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || hub.isSending
                                ? Color.white
                                : hub.agentBubbleColor.contrastingForeground
                        )
                        .frame(width: 32, height: 32)
                        .background(
                            draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || hub.isSending
                                ? SubcoreTheme.elevated
                                : hub.agentBubbleColor,
                            in: Circle()
                        )
                }
                .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || hub.isSending)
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
        .padding(.top, hub.isConnected ? 24 : 8)
        .padding(.bottom, 10)
        .background(SubcoreTheme.canvas)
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

    private func liveStudioCard(_ studio: StudioLoopStatus) -> some View {
        let accent = hub.agentBubbleColor
        let titleText = (studio.title?.isEmpty == false ? studio.title! : "Creative Studio")
        let phaseText = (studio.phase?.isEmpty == false ? studio.phase! : studio.lastNote) ?? "Iterating in sandbox…"
        let steps = studio.recentSteps ?? []

        return VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: 10) {
                ZStack {
                    Circle()
                        .fill(accent.opacity(0.18))
                        .frame(width: 34, height: 34)
                    AgentAvatarView(
                        url: agentAvatarURL,
                        fallbackTint: accent,
                        size: 28
                    )
                }

                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Circle()
                            .fill(accent)
                            .frame(width: 7, height: 7)
                        Text(titleText)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(SubcoreTheme.fg)
                            .lineLimit(1)
                        Text(studio.effort.uppercased())
                            .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                            .foregroundStyle(accent)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(accent.opacity(0.16), in: Capsule())
                    }

                    HStack(spacing: 6) {
                        Text("Step \(max(1, studio.step)) / \(studio.maxSteps)")
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle(SubcoreTheme.secondary)
                        if let started = studio.startedAt, let elapsed = formattedElapsed(since: started) {
                            Text("· \(elapsed)")
                                .font(.caption2.monospacedDigit())
                                .foregroundStyle(SubcoreTheme.faint)
                        }
                    }
                }

                Spacer(minLength: 4)

                if !steps.isEmpty {
                    Button {
                        withAnimation(.spring(response: 0.28, dampingFraction: 0.82)) {
                            studioExpanded.toggle()
                        }
                    } label: {
                        Image(systemName: studioExpanded ? "chevron.down" : "chevron.up")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(SubcoreTheme.secondary)
                            .frame(width: 28, height: 28)
                            .background(SubcoreTheme.elevated, in: Circle())
                    }
                }

                Button {
                    UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                    Task { await hub.stopStudioLoop() }
                } label: {
                    Text("Stop")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(Color.red.opacity(0.75), in: Capsule())
                }
            }

            Text(phaseText)
                .font(.caption)
                .foregroundStyle(Color(hex: 0xC8C8D2))
                .lineLimit(studioExpanded ? 6 : 2)

            // Live progress bar (determinate if agent reported progress, else smooth shimmer sweep)
            TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { timeline in
                GeometryReader { geo in
                    let w = geo.size.width
                    ZStack(alignment: .leading) {
                        Capsule().fill(Color.white.opacity(0.08))
                        if let prog = studio.progress {
                            Capsule()
                                .fill(accent)
                                .frame(width: max(12, w * CGFloat(min(1, max(0, prog)))))
                                .animation(.easeInOut(duration: 0.35), value: prog)
                        } else {
                            let t = timeline.date.timeIntervalSinceReferenceDate
                            let pos = (t.truncatingRemainder(dividingBy: 1.8)) / 1.8
                            let segW = w * 0.36
                            Capsule()
                                .fill(
                                    LinearGradient(
                                        colors: [accent.opacity(0.15), accent, accent.opacity(0.15)],
                                        startPoint: .leading,
                                        endPoint: .trailing
                                    )
                                )
                                .frame(width: segW)
                                .offset(x: CGFloat(pos) * (w + segW) - segW)
                        }
                    }
                }
                .frame(height: 4)
                .clipShape(Capsule())
            }

            if studioExpanded && !steps.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Divider().overlay(SubcoreTheme.hairline)
                    ForEach(steps.suffix(5)) { entry in
                        HStack(alignment: .top, spacing: 8) {
                            Text("#\(entry.step)")
                                .font(.caption2.monospacedDigit())
                                .foregroundStyle(accent)
                                .frame(width: 24, alignment: .leading)
                            Text(entry.phase)
                                .font(.caption2)
                                .foregroundStyle(SubcoreTheme.secondary)
                                .lineLimit(2)
                        }
                    }
                }
                .padding(.top, 2)
            }
        }
        .padding(12)
        .background(SubcoreTheme.surface, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .stroke(accent.opacity(0.35), lineWidth: 1)
        )
        .shadow(color: accent.opacity(0.12), radius: 12, y: 4)
    }

    private func formattedElapsed(since isoString: String) -> String? {
        let fmt = ISO8601DateFormatter()
        fmt.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        let date = fmt.date(from: isoString) ?? ISO8601DateFormatter().date(from: isoString)
        guard let start = date else { return nil }
        let secs = max(0, Int(Date().timeIntervalSince(start)))
        let m = secs / 60
        let s = secs % 60
        return m > 0 ? "\(m)m \(s)s" : "\(s)s"
    }

    private func submit() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        draft = ""
        Task { await hub.sendChatOrCommand(text) }
    }
}
