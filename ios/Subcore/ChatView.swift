import SwiftUI

struct ChatView: View {
    @EnvironmentObject var hub: HubClient
    let onOpenSettings: () -> Void

    @State private var draft = ""
    @State private var activeSandbox: SandboxTarget?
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
                    if let studio = hub.snapshot?.studio, studio.active {
                        FlowStudioCard(
                            studio: studio,
                            avatarURL: agentAvatarURL,
                            onPause: {
                                Task { await hub.stopStudioLoop() }
                            }
                        )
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

                    let messages = hub.snapshot?.chatHistory ?? []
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
            // (yields cleanly to the FlowStudioCard orb while a studio session is active)
            if hub.isConnected && !isStudioActive {
                peekingAgentAvatar
                    .padding(.leading, 22)
                    .offset(y: (hub.isSending || hub.isExploring) ? -27 : -18)
                    .animation(.spring(response: 0.42, dampingFraction: 0.68), value: hub.isSending || hub.isExploring)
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
        .padding(.top, (hub.isConnected && !isStudioActive) ? 24 : 10)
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

    private func submit() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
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
