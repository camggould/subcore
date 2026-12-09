import SwiftUI

struct ChatView: View {
    @EnvironmentObject var hub: HubClient
    let onOpenSettings: () -> Void

    @State private var draft = ""
    @State private var activeSandbox: SandboxTarget?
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

    private var headerBar: some View {
        HStack(spacing: 12) {
            HStack(spacing: 8) {
                if let avPath = hub.snapshot?.identity?.avatarUrl,
                   let avUrl = hub.resolvedAssetURL(avPath) {
                    AsyncImage(url: avUrl) { img in
                        img.resizable().scaledToFill()
                    } placeholder: {
                        Image(systemName: "brain.head.profile")
                            .foregroundStyle(SubcoreTheme.vibeColor(for: activeMode))
                    }
                    .frame(width: 26, height: 26)
                    .clipShape(Circle())
                    .overlay(Circle().stroke(Color.white.opacity(0.14), lineWidth: 1))
                } else {
                    Image(systemName: "brain.head.profile")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(SubcoreTheme.vibeColor(for: activeMode))
                }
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

                    ForEach(hub.snapshot?.chatHistory ?? [], id: \.stableId) { msg in
                        messageRow(msg)
                            .id(msg.stableId)
                    }

                    if let pending = hub.pendingOutgoingMessage {
                        HStack {
                            Spacer(minLength: 48)
                            Text(pending)
                                .font(.system(size: 15))
                                .foregroundStyle(SubcoreTheme.fg.opacity(0.9))
                                .padding(.horizontal, 14)
                                .padding(.vertical, 10)
                                .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 18, style: .continuous)
                                        .stroke(SubcoreTheme.accent.opacity(0.35), lineWidth: 1)
                                )
                        }
                        .id("pending-outgoing")
                    }

                    if hub.isSending {
                        HStack(spacing: 8) {
                            ProgressView()
                                .controlSize(.small)
                                .tint(SubcoreTheme.accent)
                            Text("Thinking…")
                                .font(.footnote)
                                .foregroundStyle(SubcoreTheme.secondary)
                        }
                        .id("sending-indicator")
                    }

                    Color.clear.frame(height: 4).id("bottom-anchor")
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
    private func messageRow(_ msg: ChatMessage) -> some View {
        if msg.role == "user" {
            HStack {
                Spacer(minLength: 48)
                Text(msg.content)
                    .font(.system(size: 15))
                    .foregroundStyle(SubcoreTheme.fg)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 10)
                    .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 18, style: .continuous)
                            .stroke(SubcoreTheme.hairline, lineWidth: 1)
                    )
            }
        } else {
            let cleaned = sanitizedDisplayText(msg.content)
            let sandboxPaths = extractSandboxPaths(from: msg.content)
            VStack(alignment: .leading, spacing: 6) {
                if msg.proactive || msg.mode != nil {
                    Text(msg.proactive ? "Check-in · \(msg.mode ?? "Subcore")" : (msg.mode ?? "Subcore"))
                        .font(.caption2.weight(.medium))
                        .foregroundStyle(SubcoreTheme.faint)
                }
                if let md = try? AttributedString(
                    markdown: cleaned,
                    options: AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
                ) {
                    Text(md)
                        .font(.system(size: 15.5))
                        .lineSpacing(3)
                        .foregroundStyle(Color(hex: 0xDCDCE2))
                        .textSelection(.enabled)
                } else {
                    Text(cleaned)
                        .font(.system(size: 15.5))
                        .lineSpacing(3)
                        .foregroundStyle(Color(hex: 0xDCDCE2))
                        .textSelection(.enabled)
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
            .frame(maxWidth: .infinity, alignment: .leading)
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
        VStack(spacing: 8) {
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

                TextField("Ask anything or /note…", text: $draft, axis: .vertical)
                    .lineLimit(1...5)
                    .font(.system(size: 15))
                    .foregroundStyle(SubcoreTheme.fg)
                    .focused($composerFocused)
                    .submitLabel(.send)
                    .onSubmit(submit)

                Button(action: submit) {
                    Image(systemName: "arrow.up")
                        .font(.system(size: 14, weight: .bold))
                        .foregroundStyle(.white)
                        .frame(width: 32, height: 32)
                        .background(
                            draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || hub.isSending
                                ? SubcoreTheme.elevated
                                : SubcoreTheme.accent,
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
                    .stroke(SubcoreTheme.hairline, lineWidth: 1)
            )
        }
        .padding(.horizontal, 14)
        .padding(.top, 8)
        .padding(.bottom, 10)
        .background(SubcoreTheme.canvas)
    }

    private func submit() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        draft = ""
        Task { await hub.sendChatOrCommand(text) }
    }
}
