import AVFoundation
import SwiftUI

struct SettingsView: View {
    @EnvironmentObject var hub: HubClient
    @ObservedObject private var pushManager = PushNotificationManager.shared
    @ObservedObject private var music = MusicController.shared

    var body: some View {
        List {
            Section {
                    NavigationLink {
                        HubConnectionSettingsView()
                    } label: {
                        settingsRow(
                            icon: "network",
                            tint: hub.isConnected ? Color(hex: 0x10B981) : .orange,
                            title: "Mac Hub",
                            value: hub.isConnected ? "Connected" : "Offline"
                        )
                    }

                    NavigationLink {
                        AppearanceSettingsView()
                    } label: {
                        HStack(spacing: 12) {
                            settingsIcon("paintbrush.fill", tint: hub.agentBubbleColor)
                            Text("Appearance")
                                .foregroundStyle(SubcoreTheme.fg)
                            Spacer()
                            Circle()
                                .fill(hub.agentBubbleColor)
                                .frame(width: 16, height: 16)
                                .overlay(Circle().stroke(Color.white.opacity(0.25), lineWidth: 1))
                        }
                    }
                }

                Section {
                    NavigationLink {
                        ConnectionsSettingsView()
                    } label: {
                        settingsRow(
                            icon: "puzzlepiece.extension.fill",
                            tint: Color(hex: 0x6366F1),
                            title: "Connections",
                            value: connectionsShortStatus
                        )
                    }

                    NavigationLink {
                        VoiceSettingsView()
                    } label: {
                        settingsRow(
                            icon: "waveform",
                            tint: Color(hex: 0x38BDF8),
                            title: "Voice",
                            value: KokoroVoiceOption.label(for: hub.selectedVoice)
                        )
                    }

                    NavigationLink {
                        MusicAuxSettingsView()
                    } label: {
                        settingsRow(
                            icon: "music.note",
                            tint: Color(hex: 0xFA2D48),
                            title: "Apple Music Aux",
                            value: music.auxMode.label
                        )
                    }

                    NavigationLink {
                        LiveVisionSettingsView()
                    } label: {
                        settingsRow(
                            icon: "video.fill",
                            tint: Color(hex: 0x34D399),
                            title: "Live Vision",
                            value: "\(hub.liveVisionResolution)px"
                        )
                    }

                    NavigationLink {
                        NotificationsSettingsView()
                    } label: {
                        settingsRow(
                            icon: "bell.badge.fill",
                            tint: Color(hex: 0x3B76FF),
                            title: "Notifications",
                            value: pushShortStatus
                        )
                    }

                    NavigationLink {
                        ScheduledCheckinsSettingsView()
                    } label: {
                        let enabledCount = hub.checkins.filter(\.enabled).count
                        settingsRow(
                            icon: "clock.badge.checkmark",
                            tint: Color(hex: 0xA78BFA),
                            title: "Scheduled Check-ins",
                            value: hub.checkins.isEmpty ? "None" : "\(enabledCount) on"
                        )
                    }

                    NavigationLink {
                        ShortcutsGuideSettingsView()
                    } label: {
                        settingsRow(
                            icon: "bolt.horizontal.circle.fill",
                            tint: Color(hex: 0x38BDF8),
                            title: "iPhone & Shortcuts",
                            value: ""
                        )
                    }

                    HStack(spacing: 12) {
                        settingsIcon("brain", tint: Color(hex: 0x10B981))
                        VStack(alignment: .leading, spacing: 1) {
                            Text("Adaptive Learning")
                                .foregroundStyle(SubcoreTheme.fg)
                            Text((hub.snapshot?.state.plasticityLocked ?? false) ? "Weights frozen" : "\(hub.snapshot?.policy.learnedHours ?? 0)h modeled")
                                .font(.caption2)
                                .foregroundStyle(SubcoreTheme.secondary)
                        }
                        Spacer()
                        Toggle("", isOn: Binding(
                            get: { !(hub.snapshot?.state.plasticityLocked ?? false) },
                            set: { _ in
                                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                Task { await hub.togglePlasticity() }
                            }
                        ))
                        .labelsHidden()
                        .tint(Color(hex: 0x10B981))
                    }
                }

            Section {
                LabeledContent("Version", value: appVersionLabel)
                LabeledContent("Bundle ID", value: Bundle.main.bundleIdentifier ?? "com.subcore.companion")
            }
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(SubcoreTheme.canvas)
        .navigationTitle("Settings")
        .navigationBarTitleDisplayMode(.large)
        .task {
            if hub.isConnected && hub.activeConnections.isEmpty {
                await hub.refreshConnections()
            }
        }
    }

    private func settingsIcon(_ systemName: String, tint: Color) -> some View {
        ZStack {
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .fill(tint.opacity(0.18))
                .frame(width: 28, height: 28)
            Image(systemName: systemName)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(tint)
        }
    }

    private func settingsRow(icon: String, tint: Color, title: String, value: String) -> some View {
        HStack(spacing: 12) {
            settingsIcon(icon, tint: tint)
            Text(title)
                .foregroundStyle(SubcoreTheme.fg)
            Spacer()
            Text(value)
                .font(.subheadline)
                .foregroundStyle(SubcoreTheme.secondary)
        }
    }

    private var appVersionLabel: String {
        let short = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.4.0"
        let build = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "1"
        return "\(short) (\(build))"
    }

    private var connectionsShortStatus: String {
        if !hub.activeConnectionItems.isEmpty {
            let onCount = hub.activeConnectionItems.filter { !$0.isOff }.count
            return "\(onCount) on"
        }
        if !hub.activeConnections.isEmpty {
            let onCount = hub.activeConnections.values.filter(\.enabled).count
            return "\(onCount) on"
        }
        return ""
    }

    private var pushShortStatus: String {
        if pushManager.deviceToken != nil {
            return pushManager.lastSyncedHubURL != nil ? "Active" : "Pending"
        }
        return pushManager.authorizationStatus == .denied ? "Denied" : "Off"
    }
}

// MARK: - Sub-screen: Mac Hub Connection

private struct HubConnectionSettingsView: View {
    @EnvironmentObject var hub: HubClient

    var body: some View {
        Form {
            Section {
                TextField("https://your-mac.ts.net", text: $hub.hubBaseURL)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .keyboardType(.URL)

                SecureField("Shared token (optional)", text: $hub.iosIngestToken)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()

                HStack {
                    Button {
                        Task { await hub.refreshAll() }
                    } label: {
                        HStack(spacing: 8) {
                            if hub.isSyncing {
                                ProgressView().controlSize(.small)
                            }
                            Text(hub.isSyncing ? "Connecting…" : "Connect & Sync")
                        }
                    }
                    .disabled(hub.isSyncing)

                    Spacer()
                    HStack(spacing: 6) {
                        Circle()
                            .fill(hub.isConnected ? Color.green : Color.orange)
                            .frame(width: 8, height: 8)
                        Text(hub.isConnected ? "Connected" : "Offline")
                            .font(.caption)
                            .foregroundStyle(SubcoreTheme.secondary)
                    }
                }

                if let err = hub.lastError, !hub.isConnected {
                    Text(err)
                        .font(.caption)
                        .foregroundStyle(.orange)
                }
            } footer: {
                Text("Use your Mac's Tailscale URL (HTTPS via Tailscale Serve or http://<ip>:8080).")
            }
        }
        .scrollContentBackground(.hidden)
        .background(SubcoreTheme.canvas)
        .navigationTitle("Mac Hub")
        .navigationBarTitleDisplayMode(.inline)
    }
}

// MARK: - Sub-screen: Appearance

private struct AppearanceSettingsView: View {
    @EnvironmentObject var hub: HubClient

    var body: some View {
        let previewName = hub.snapshot?.identity?.name ?? "Subcore"
        let previewAvatar = hub.snapshot?.identity?.avatarUrl.flatMap { hub.resolvedAssetURL($0) }
        let bubbleColor = hub.agentBubbleColor

        Form {
            Section("Theme") {
                Picker("Appearance", selection: $hub.themeMode) {
                    ForEach(SubcoreThemeMode.allCases) { mode in
                        Text(mode.label).tag(mode)
                    }
                }
                .pickerStyle(.segmented)
            }

            Section("Preview") {
                let previewFontSize = 15.5 * hub.chatTextScale
                VStack(spacing: 10) {
                    HStack {
                        Spacer()
                        Text("hey — how does this look?")
                            .font(.system(size: previewFontSize))
                            .foregroundStyle(bubbleColor.contrastingForeground)
                            .padding(.horizontal, 13)
                            .padding(.vertical, 8)
                            .background(bubbleColor, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    }

                    HStack(alignment: .bottom, spacing: 8) {
                        AgentAvatarView(
                            url: previewAvatar,
                            fallbackTint: SubcoreTheme.accent,
                            size: 26
                        )
                        VStack(alignment: .leading, spacing: 3) {
                            Text(previewName)
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(SubcoreTheme.secondary)
                                .padding(.leading, 4)
                            Text("clean. way easier on the eyes.")
                                .font(.system(size: previewFontSize))
                                .foregroundStyle(SubcoreTheme.fg)
                                .padding(.horizontal, 13)
                                .padding(.vertical, 8)
                                .background(SubcoreTheme.incomingBubble, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
                        }
                        Spacer()
                    }
                }
                .padding(.vertical, 4)
            }

            Section("Chat Text Size") {
                HStack(spacing: 8) {
                    ForEach([("Compact", 0.94), ("Default", 1.06), ("Large", 1.18), ("XL", 1.32)], id: \.0) { label, val in
                        let selected = abs(hub.chatTextScale - val) < 0.04
                        Button {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            hub.chatTextScale = val
                        } label: {
                            Text(label)
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(selected ? .white : SubcoreTheme.secondary)
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 7)
                                .background(selected ? SubcoreTheme.accent : SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.vertical, 2)

                HStack(spacing: 12) {
                    Text("A")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(SubcoreTheme.secondary)
                    Slider(value: $hub.chatTextScale, in: 0.88...1.38, step: 0.02)
                        .tint(SubcoreTheme.accent)
                    Text("A")
                        .font(.system(size: 19, weight: .semibold))
                        .foregroundStyle(SubcoreTheme.fg)
                }
            }

            Section("Your Bubble Color") {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 12) {
                        ForEach(SubcoreTheme.bubblePresets) { preset in
                            let selected = hub.agentBubbleColorHex.caseInsensitiveCompare(preset.hex) == .orderedSame
                            Button {
                                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                hub.agentBubbleColorHex = preset.hex
                            } label: {
                                Circle()
                                    .fill(Color(hexString: preset.hex))
                                    .frame(width: 28, height: 28)
                                    .overlay(
                                        Circle()
                                            .stroke(Color.white, lineWidth: selected ? 2.5 : 0)
                                            .padding(-3)
                                    )
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(preset.name)
                        }
                    }
                    .padding(.vertical, 4)
                    .padding(.horizontal, 2)
                }

                ColorPicker(
                    "Custom color",
                    selection: Binding(
                        get: { hub.agentBubbleColor },
                        set: { newColor in
                            hub.agentBubbleColorHex = newColor.toHexString()
                        }
                    ),
                    supportsOpacity: false
                )
            }
        }
        .scrollContentBackground(.hidden)
        .background(SubcoreTheme.canvas)
        .navigationTitle("Appearance")
        .navigationBarTitleDisplayMode(.inline)
    }
}

// MARK: - Sub-screen: Voice

@MainActor
private final class VoicePreviewPlayer: NSObject, ObservableObject, AVAudioPlayerDelegate {
    @Published var loadingAgentId: String?
    @Published var playingAgentId: String?
    @Published var errorMessage: String?

    private var player: AVAudioPlayer?
    private var fetchTask: Task<Void, Never>?

    func stop() {
        fetchTask?.cancel()
        fetchTask = nil
        player?.stop()
        player = nil
        loadingAgentId = nil
        playingAgentId = nil
    }

    func togglePreview(hub: HubClient, agentId: String, voiceId: String) {
        if playingAgentId == agentId || loadingAgentId == agentId {
            stop()
            return
        }
        stop()
        errorMessage = nil
        loadingAgentId = agentId
        fetchTask = Task { [weak self] in
            guard let self else { return }
            do {
                let audioData = try await hub.previewVoice(voiceId, agentId: agentId)
                guard !Task.isCancelled else { return }
                let session = AVAudioSession.sharedInstance()
                try? session.setCategory(.playback, mode: .default, options: [.defaultToSpeaker])
                try? session.setActive(true)
                let avPlayer = try AVAudioPlayer(data: audioData)
                avPlayer.delegate = self
                avPlayer.prepareToPlay()
                self.player = avPlayer
                self.loadingAgentId = nil
                self.playingAgentId = agentId
                avPlayer.play()
            } catch {
                guard !Task.isCancelled else { return }
                self.loadingAgentId = nil
                self.playingAgentId = nil
                self.errorMessage = error.localizedDescription
            }
        }
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            self.player = nil
            self.playingAgentId = nil
        }
    }
}

private struct VoiceSettingsView: View {
    @EnvironmentObject var hub: HubClient
    @StateObject private var previewer = VoicePreviewPlayer()

    private struct VoiceAgentRow: Identifiable {
        let id: String
        let name: String
        let accent: String
        let avatarPath: String?
    }

    private var companionRows: [VoiceAgentRow] {
        if !hub.agents.isEmpty {
            return hub.agents.map {
                VoiceAgentRow(
                    id: $0.id,
                    name: $0.name.isEmpty ? $0.id : $0.name,
                    accent: $0.accent ?? "#38bdf8",
                    avatarPath: $0.avatarUrl
                )
            }
        }
        if !hub.inboxDms.isEmpty {
            return hub.inboxDms.map {
                VoiceAgentRow(
                    id: $0.agentId,
                    name: $0.name.isEmpty ? $0.agentId : $0.name,
                    accent: $0.accent,
                    avatarPath: $0.avatarUrl
                )
            }
        }
        return [
            VoiceAgentRow(
                id: hub.activeAgentId,
                name: hub.snapshot?.identity?.name ?? "Companion",
                accent: "#38bdf8",
                avatarPath: hub.snapshot?.identity?.avatarUrl
            )
        ]
    }

    var body: some View {
        Form {
            ForEach(companionRows) { agent in
                let selectedVoice = hub.voice(for: agent.id)
                let isLoading = previewer.loadingAgentId == agent.id
                let isPlaying = previewer.playingAgentId == agent.id

                Section {
                    HStack(spacing: 10) {
                        AgentAvatarView(
                            url: agent.avatarPath.flatMap { hub.resolvedAssetURL($0, ownerAgentId: agent.id) },
                            fallbackTint: Color(hexString: agent.accent),
                            size: 28
                        )
                        Text(agent.name)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(SubcoreTheme.fg)
                        Spacer()
                        Picker("", selection: Binding(
                            get: { hub.voice(for: agent.id) },
                            set: { newVoice in
                                previewer.stop()
                                Task { await hub.saveVoiceSetting(newVoice, for: agent.id) }
                            }
                        )) {
                            ForEach(KokoroVoiceOption.all) { opt in
                                Text("\(opt.label) · \(opt.accent)").tag(opt.id)
                            }
                        }
                        .labelsHidden()
                        .pickerStyle(.menu)
                    }

                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        previewer.togglePreview(hub: hub, agentId: agent.id, voiceId: selectedVoice)
                    } label: {
                        HStack(spacing: 8) {
                            if isLoading {
                                ProgressView().controlSize(.small)
                            } else {
                                Image(systemName: isPlaying ? "stop.circle.fill" : "play.circle.fill")
                            }
                            Text(isLoading ? "Generating preview…" : (isPlaying ? "Stop preview" : "Preview \(KokoroVoiceOption.label(for: selectedVoice))"))
                        }
                    }
                    .disabled(!hub.isConnected)
                }
            }

            if let err = previewer.errorMessage {
                Section {
                    Text(err)
                        .font(.caption)
                        .foregroundStyle(.orange)
                }
            }
        }
        .scrollContentBackground(.hidden)
        .background(SubcoreTheme.canvas)
        .navigationTitle("Voice")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            await hub.refreshAgents()
            await hub.refreshVoiceSetting()
        }
        .onDisappear {
            previewer.stop()
        }
    }
}

// MARK: - Sub-screen: Live Vision

private struct LiveVisionSettingsView: View {
    @EnvironmentObject var hub: HubClient
    @State private var worldModelLabel = "Heuristic"

    var body: some View {
        Form {
            Section {
                Picker("Frame Resolution", selection: $hub.liveVisionResolution) {
                    Text("192 × 192").tag(192)
                    Text("256 × 256").tag(256)
                    Text("320 × 320").tag(320)
                }

                Toggle("Thermal Auto-Fallback", isOn: $hub.liveVisionThermalFallback)
                    .tint(Color(hex: 0x34D399))

                Toggle("Local / Tailscale Only", isOn: $hub.liveVisionLocalOnlyLock)
                    .tint(Color(hex: 0x34D399))

                LabeledContent("World Model", value: worldModelLabel)
            } footer: {
                Text("Frames stay strictly in volatile Mac RAM during an active call and are cleared immediately when you hang up or leave the app. Thermal fallback steps cadence from 8 Hz to 2 Hz to audio-only when the phone warms up.")
            }
        }
        .scrollContentBackground(.hidden)
        .background(SubcoreTheme.canvas)
        .navigationTitle("Live Vision")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            guard let snap = await hub.fetchVjepaStatus() else { return }
            if !snap.enabled { worldModelLabel = "Heuristic" }
            else if snap.reachable {
                let dev = snap.health?.device
                worldModelLabel = (dev != nil && dev != "unloaded") ? "V-JEPA 2 · \(dev!)" : "V-JEPA 2 · Standby"
            } else { worldModelLabel = "Offline · Heuristic" }
        }
    }
}

// MARK: - Sub-screen: Apple Music Aux

private struct MusicAuxSettingsView: View {
    @EnvironmentObject var hub: HubClient
    @ObservedObject private var music = MusicController.shared

    var body: some View {
        Form {
            Section {
                Picker("Aux Access", selection: $music.auxMode) {
                    ForEach(AuxAccessMode.allCases) { mode in
                        Text(mode.label).tag(mode)
                    }
                }

                HStack {
                    Text("Now Playing")
                    Spacer()
                    if music.isPlaying, let title = music.currentTitle {
                        Text(music.currentArtist.map { "\(title) · \($0)" } ?? title)
                            .font(.caption)
                            .foregroundStyle(.green)
                            .lineLimit(1)
                    } else {
                        Text(music.authorizationStatus == .authorized ? "Not playing" : "Permission needed")
                            .font(.caption)
                            .foregroundStyle(SubcoreTheme.secondary)
                    }
                }

                if let note = music.lastActionNote {
                    Text(note)
                        .font(.caption)
                        .foregroundStyle(SubcoreTheme.secondary)
                }

                if music.authorizationStatus != .authorized {
                    Button("Allow Apple Music Access") {
                        music.requestPermission()
                    }
                } else {
                    Button("Sync Now Playing") {
                        Task { await music.syncNowPlayingToHub() }
                    }
                    .disabled(!hub.isConnected)
                }
            } footer: {
                Text(music.auxMode.description + " Takeovers only run while Apple Music is actively playing.")
            }
        }
        .scrollContentBackground(.hidden)
        .background(SubcoreTheme.canvas)
        .navigationTitle("Apple Music Aux")
        .navigationBarTitleDisplayMode(.inline)
    }
}

// MARK: - Sub-screen: Notifications

private struct NotificationsSettingsView: View {
    @ObservedObject private var pushManager = PushNotificationManager.shared

    var body: some View {
        Form {
            Section {
                HStack {
                    Text("APNs Status")
                    Spacer()
                    Text(pushStatusLabel)
                        .font(.caption.monospaced())
                        .foregroundStyle(pushManager.deviceToken != nil ? .green : .orange)
                }
                if let err = pushManager.registrationError {
                    Text(err)
                        .font(.caption)
                        .foregroundStyle(.orange)
                }
                Button("Register Device") {
                    pushManager.requestPermissionAndRegister()
                    Task { await pushManager.syncTokenToHubIfPossible(force: true) }
                }
            }
        }
        .scrollContentBackground(.hidden)
        .background(SubcoreTheme.canvas)
        .navigationTitle("Notifications")
        .navigationBarTitleDisplayMode(.inline)
    }

    private var pushStatusLabel: String {
        if let tok = pushManager.deviceToken {
            let short = String(tok.prefix(8))
            let synced = pushManager.lastSyncedHubURL != nil ? "synced" : "pending"
            return "\(pushManager.apnsEnvironment) · \(short)… (\(synced))"
        }
        switch pushManager.authorizationStatus {
        case .denied: return "denied in iOS Settings"
        case .authorized, .provisional, .ephemeral: return "registering…"
        default: return "not enabled"
        }
    }
}

// MARK: - Sub-screen: Scheduled Check-ins

private struct ScheduledCheckinsSettingsView: View {
    @EnvironmentObject var hub: HubClient
    @State private var newLabel = ""
    @State private var newTime = "20:30"
    @State private var newPrompt = ""

    var body: some View {
        Form {
            Section("Active Check-ins") {
                if hub.checkins.isEmpty {
                    Text("Connect to your Mac Hub to manage proactive triggers and daily check-ins.")
                        .font(.footnote)
                        .foregroundStyle(SubcoreTheme.secondary)
                } else {
                    ForEach(hub.checkins, id: \.triggerKey) { item in
                        HStack(alignment: .center) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text(item.label)
                                    .font(.subheadline.weight(.medium))
                                Text(item.kind == "daily" ? "Daily · \(item.triggerKey)" : "Trigger · \(item.triggerKey.replacingOccurrences(of: "_", with: " "))")
                                    .font(.caption2)
                                    .foregroundStyle(SubcoreTheme.secondary)
                                Text(item.prompt)
                                    .font(.caption)
                                    .foregroundStyle(SubcoreTheme.faint)
                                    .lineLimit(2)
                            }
                            Spacer()
                            Toggle("", isOn: Binding(
                                get: { item.enabled },
                                set: { nextVal in
                                    var updated = item
                                    updated.enabled = nextVal
                                    Task { await hub.upsertCheckin(updated) }
                                }
                            ))
                            .labelsHidden()
                        }
                        .swipeActions(edge: .trailing) {
                            if item.kind == "daily", let id = item.id {
                                Button(role: .destructive) {
                                    Task { await hub.deleteCheckin(id: id) }
                                } label: {
                                    Label("Delete", systemImage: "trash")
                                }
                            }
                        }
                    }
                }
            }

            Section("Add daily check-in") {
                TextField("Label (e.g. Evening Wind-Down)", text: $newLabel)
                TextField("Time (24h HH:MM)", text: $newTime)
                    .keyboardType(.numbersAndPunctuation)
                TextField("What should your companion check in about?", text: $newPrompt)
                Button("Add Check-in") {
                    let lbl = newLabel.trimmingCharacters(in: .whitespacesAndNewlines)
                    let tm = newTime.trimmingCharacters(in: .whitespacesAndNewlines)
                    let pr = newPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !lbl.isEmpty, !tm.isEmpty, !pr.isEmpty else { return }
                    let item = ScheduledCheckin(
                        id: nil,
                        label: lbl,
                        kind: "daily",
                        triggerKey: tm,
                        prompt: pr,
                        cooldownMin: 1440,
                        enabled: true,
                        lastFiredAt: nil
                    )
                    newLabel = ""
                    newPrompt = ""
                    Task { await hub.upsertCheckin(item) }
                }
                .disabled(!hub.isConnected || newLabel.isEmpty || newPrompt.isEmpty)
            }
        }
        .scrollContentBackground(.hidden)
        .background(SubcoreTheme.canvas)
        .navigationTitle("Scheduled Check-ins")
        .navigationBarTitleDisplayMode(.inline)
    }
}

// MARK: - Sub-screen: iPhone & Shortcuts

private struct ShortcutsGuideSettingsView: View {
    @EnvironmentObject var hub: HubClient
    @State private var firingEvent: String?
    @State private var sentEvent: String?
    @State private var showShortcutsSetup = false
    @State private var selectedPresetId = "arrived_home"
    @State private var copiedTarget: String?

    private struct SignalPreset: Identifiable {
        let id: String
        let title: String
        let shortTitle: String
        let icon: String
        let tint: Color
        let payload: IosSignalPayload
        let sampleJSON: String
    }

    private static let presets: [SignalPreset] = [
        SignalPreset(
            id: "arrived_home",
            title: "Arrived Home",
            shortTitle: "Home",
            icon: "house.fill",
            tint: Color(hex: 0x34D399),
            payload: IosSignalPayload(eventType: "arrived_home", locationContext: "home", focusMode: "none", isCharging: nil),
            sampleJSON: """
            {
              "event_type": "arrived_home",
              "location_context": "home",
              "focus_mode": "none",
              "is_charging": false
            }
            """
        ),
        SignalPreset(
            id: "left_home",
            title: "Left Home",
            shortTitle: "Leave",
            icon: "figure.walk",
            tint: Color(hex: 0x38BDF8),
            payload: IosSignalPayload(eventType: "left_home", locationContext: "away", focusMode: "none", isCharging: nil),
            sampleJSON: """
            {
              "event_type": "left_home",
              "location_context": "away",
              "focus_mode": "none",
              "is_charging": false
            }
            """
        ),
        SignalPreset(
            id: "focus_work",
            title: "Focus On",
            shortTitle: "Focus",
            icon: "moon.stars.fill",
            tint: Color(hex: 0xA78BFA),
            payload: IosSignalPayload(eventType: "focus_changed", locationContext: nil, focusMode: "work", isCharging: nil),
            sampleJSON: """
            {
              "event_type": "focus_changed",
              "focus_mode": "work"
            }
            """
        ),
        SignalPreset(
            id: "bedtime",
            title: "Wind Down",
            shortTitle: "Night",
            icon: "bed.double.fill",
            tint: Color(hex: 0xF59E0B),
            payload: IosSignalPayload(eventType: "bedtime", locationContext: "home", focusMode: "sleep", isCharging: true),
            sampleJSON: """
            {
              "event_type": "bedtime",
              "location_context": "home",
              "focus_mode": "sleep",
              "is_charging": true
            }
            """
        ),
    ]

    private var activePreset: SignalPreset {
        Self.presets.first(where: { $0.id == selectedPresetId }) ?? Self.presets[0]
    }

    private var ingestEndpoint: String {
        (hub.normalizedBaseURL?.absoluteString ?? "https://your-mac.ts.net") + "/api/ingest/ios"
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Quick Signals")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.secondary)

                    LazyVGrid(columns: [GridItem(.flexible(), spacing: 10), GridItem(.flexible(), spacing: 10)], spacing: 10) {
                        ForEach(Self.presets) { item in
                            Button {
                                UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                                firingEvent = item.id
                                Task {
                                    hub.lastError = nil
                                    await hub.sendIosSignal(item.payload)
                                    firingEvent = nil
                                    if hub.lastError == nil {
                                        sentEvent = item.id
                                        try? await Task.sleep(for: .seconds(1.6))
                                        if sentEvent == item.id { sentEvent = nil }
                                    }
                                }
                            } label: {
                                HStack(spacing: 8) {
                                    if firingEvent == item.id {
                                        ProgressView().controlSize(.mini).tint(item.tint)
                                    } else if sentEvent == item.id {
                                        Image(systemName: "checkmark.circle.fill")
                                            .font(.system(size: 13, weight: .semibold))
                                            .foregroundStyle(Color(hex: 0x34D399))
                                    } else {
                                        Image(systemName: item.icon)
                                            .font(.system(size: 13, weight: .semibold))
                                            .foregroundStyle(item.tint)
                                    }
                                    Text(item.title)
                                        .font(.subheadline.weight(.medium))
                                        .foregroundStyle(SubcoreTheme.fg)
                                        .lineLimit(1)
                                    Spacer()
                                }
                                .padding(.horizontal, 12)
                                .padding(.vertical, 12)
                                .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
                            }
                            .buttonStyle(.plain)
                            .disabled(!hub.isConnected || firingEvent != nil)
                        }
                    }
                }

                DisclosureGroup(isExpanded: $showShortcutsSetup) {
                    VStack(alignment: .leading, spacing: 12) {
                        VStack(spacing: 0) {
                            refCopyRow(label: "POST", value: ingestEndpoint, copyId: "url", copyValue: ingestEndpoint)
                            Divider().overlay(SubcoreTheme.hairline)
                            refCopyRow(label: "Header", value: "X-Subcore-Token", copyId: "header", copyValue: "X-Subcore-Token")
                        }
                        .background(SubcoreTheme.canvas, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))

                        Text("In Shortcuts → Automation → +, add Get Contents of URL (POST) with the shared token from Mac Preferences → iPhone & Shortcuts.")
                            .font(.footnote)
                            .foregroundStyle(SubcoreTheme.secondary)

                        Picker("Preset", selection: $selectedPresetId) {
                            ForEach(Self.presets) { preset in
                                Text(preset.shortTitle).tag(preset.id)
                            }
                        }
                        .pickerStyle(.segmented)

                        ZStack(alignment: .topTrailing) {
                            Text(activePreset.sampleJSON)
                                .font(.system(.caption, design: .monospaced))
                                .foregroundStyle(SubcoreTheme.fg)
                                .textSelection(.enabled)
                                .padding(12)
                                .padding(.trailing, 54)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(SubcoreTheme.canvas, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))

                            Button {
                                copyToPasteboard(activePreset.sampleJSON, id: "json")
                            } label: {
                                Text(copiedTarget == "json" ? "Copied" : "Copy")
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(copiedTarget == "json" ? Color(hex: 0x10B981) : SubcoreTheme.accent)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 5)
                            }
                            .padding(6)
                        }
                    }
                    .padding(.top, 12)
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Apple Shortcuts")
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(SubcoreTheme.fg)
                        Text("Optional background triggers")
                            .font(.caption)
                            .foregroundStyle(SubcoreTheme.secondary)
                    }
                }
                .tint(SubcoreTheme.secondary)
                .padding(14)
                .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
            }
            .padding(16)
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .navigationTitle("iPhone & Shortcuts")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func refCopyRow(label: String, value: String, copyId: String, copyValue: String) -> some View {
        HStack(spacing: 10) {
            Text(label)
                .font(.caption2.weight(.semibold))
                .foregroundStyle(SubcoreTheme.secondary)
                .frame(width: 44, alignment: .leading)
            Text(value)
                .font(.system(.caption, design: .monospaced))
                .foregroundStyle(SubcoreTheme.fg)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 4)
            Button {
                copyToPasteboard(copyValue, id: copyId)
            } label: {
                Text(copiedTarget == copyId ? "Copied" : "Copy")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(copiedTarget == copyId ? Color(hex: 0x10B981) : SubcoreTheme.accent)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
    }

    private func copyToPasteboard(_ text: String, id: String) {
        UIPasteboard.general.string = text
        copiedTarget = id
        Task {
            try? await Task.sleep(for: .seconds(1.5))
            if copiedTarget == id { copiedTarget = nil }
        }
    }
}
