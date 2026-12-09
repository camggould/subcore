import SwiftUI

struct SettingsView: View {
    @EnvironmentObject var hub: HubClient
    @ObservedObject private var pushManager = PushNotificationManager.shared
    @ObservedObject private var music = MusicController.shared
    @State private var newLabel = ""
    @State private var newTime = "20:30"
    @State private var newPrompt = ""

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("http://100.66.56.95:8080", text: $hub.hubBaseURL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)

                    SecureField("IOS_INGEST_TOKEN (optional)", text: $hub.iosIngestToken)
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
                } header: {
                    Text("Mac Hub Connection")
                } footer: {
                    Text("Use http://<mac-tailscale-ip>:8080 (or enable Tailscale Serve for HTTPS).")
                }

                Section("Scheduled Check-ins") {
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

                Section("Add Daily Check-in") {
                    TextField("Label (e.g. Evening Wind-Down)", text: $newLabel)
                    TextField("Time (24h HH:MM)", text: $newTime)
                        .keyboardType(.numbersAndPunctuation)
                    TextField("What should Subcore check in about?", text: $newPrompt)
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

                Section("Appearance") {
                    let previewName = hub.snapshot?.identity?.name ?? "Subcore"
                    let previewAvatar = hub.snapshot?.identity?.avatarUrl.flatMap { hub.resolvedAssetURL($0) }
                    let bubbleColor = hub.agentBubbleColor

                    HStack(alignment: .bottom, spacing: 8) {
                        AgentAvatarView(
                            url: previewAvatar,
                            fallbackTint: SubcoreTheme.accent,
                            size: 28
                        )
                        VStack(alignment: .leading, spacing: 3) {
                            Text(previewName)
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(SubcoreTheme.secondary)
                                .padding(.leading, 4)
                            Text("hey — how does this bubble look?")
                                .font(.subheadline)
                                .foregroundStyle(bubbleColor.contrastingForeground)
                                .padding(.horizontal, 13)
                                .padding(.vertical, 8)
                                .background(bubbleColor, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                        }
                        Spacer()
                    }
                    .padding(.vertical, 4)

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
                        "Custom Bubble Color",
                        selection: Binding(
                            get: { hub.agentBubbleColor },
                            set: { newColor in
                                hub.agentBubbleColorHex = newColor.toHexString()
                            }
                        ),
                        supportsOpacity: false
                    )
                }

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
                } header: {
                    Text("Apple Music Aux")
                } footer: {
                    Text(music.auxMode.description + " Takeovers only run while Apple Music is actively playing.")
                }

                Section("Native iOS Notifications") {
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
                    HStack {
                        Button("Register Device") {
                            pushManager.requestPermissionAndRegister()
                            Task { await pushManager.syncTokenToHubIfPossible(force: true) }
                        }
                        Spacer()
                        Button("Test Push") {
                            Task { await hub.sendTestPush() }
                        }
                        .disabled(!hub.isConnected)
                    }
                }

                Section("About") {
                    LabeledContent("Version", value: "0.2.0 (3)")
                    LabeledContent("Bundle ID", value: "com.camggould.subcore")
                }
            }
            .scrollContentBackground(.hidden)
            .background(SubcoreTheme.canvas)
            .navigationTitle("Hub Settings")
            .navigationBarTitleDisplayMode(.inline)
        }
    }

    private var pushStatusLabel: String {
        if let tok = pushManager.deviceToken {
            let short = String(tok.prefix(8))
            let synced = pushManager.lastSyncedHubURL != nil ? "synced" : "pending"
            return "\(pushManager.apnsEnvironment) · \(short)… (\(synced))"
        }
        switch pushManager.authorizationStatus {
        case .denied:
            return "denied in iOS Settings"
        case .authorized, .provisional, .ephemeral:
            return "registering…"
        default:
            return "not enabled"
        }
    }
}
