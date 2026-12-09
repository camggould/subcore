import SwiftUI

struct ActuatorsView: View {
    @EnvironmentObject var hub: HubClient
    @ObservedObject private var music = MusicController.shared
    @State private var moodNote = ""

    private let columns = [
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
    ]

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    worldAndSensesSection
                    motePlaylistSection
                    totemSmartHomeSection
                    iosSignalsSection
                    motorCortexSection
                    recentActionsSection
                }
                .padding(16)
            }
            .background(SubcoreTheme.canvas.ignoresSafeArea())
            .navigationTitle("Home & Actuators")
            .navigationBarTitleDisplayMode(.inline)
            .task {
                await hub.refreshTotem()
                await hub.refreshWorldSenses()
            }
            .refreshable {
                await hub.refreshTotem()
                await hub.refreshWorldSenses()
                await hub.refreshActuators()
                await hub.refreshSnapshot()
            }
        }
    }

    private var worldAndSensesSection: some View {
        let bsky = hub.bluesky
        let auto = hub.autonomic
        let vis = hub.vision

        return VStack(alignment: .leading, spacing: 12) {
            Text("World & Embodied Senses")
                .font(.caption.weight(.semibold))
                .foregroundStyle(SubcoreTheme.faint)
                .textCase(.uppercase)

            // Bluesky live presence card
            HStack(alignment: .center, spacing: 10) {
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Text("🦋")
                        if let handle = bsky?.handle, let pUrl = bsky?.profileUrl, let url = URL(string: pUrl) {
                            Link("@\(handle)", destination: url)
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(Color(hex: 0x38BDF8))
                        } else {
                            Text("Bluesky")
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(SubcoreTheme.fg)
                        }
                    }
                    if let b = bsky, b.configured {
                        Text("\(b.postsTotal) posts · \(b.repliesTotal) replies · \(b.followsTotal) following · \(b.likesGivenTotal) likes · \(b.hijackAttemptsBlocked) blocked")
                            .font(.caption2)
                            .foregroundStyle(SubcoreTheme.secondary)
                    } else {
                        Text("Waiting for Bluesky credentials on Mac Hub")
                            .font(.caption2)
                            .foregroundStyle(SubcoreTheme.faint)
                    }
                }
                Spacer()
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    Task { await hub.triggerBlueskyPulse() }
                } label: {
                    Text("Pulse")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color(hex: 0x7DD3FC))
                        .padding(.horizontal, 11)
                        .padding(.vertical, 6)
                        .background(Color(hex: 0x0085FF).opacity(0.20), in: Capsule())
                }
            }

            Divider().overlay(SubcoreTheme.hairline)

            // 0-Token Autonomic Room Habits toggle
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Autonomic Room Habits")
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(SubcoreTheme.fg)
                    Text(auto?.lastReflexSummary ?? "\(auto?.reflexesFiredTotal ?? 0) reflexes · \(auto?.overridesLearned ?? 0) overrides learned")
                        .font(.caption2)
                        .foregroundStyle(SubcoreTheme.secondary)
                        .lineLimit(1)
                }
                Spacer()
                Toggle("", isOn: Binding(
                    get: { auto?.enabled ?? false },
                    set: { next in Task { await hub.toggleAutonomic(next) } }
                ))
                .labelsHidden()
                .tint(Color(hex: 0x10B981))
            }

            Divider().overlay(SubcoreTheme.hairline)

            // 100% Local Ambient Webcam Eyes toggle + Glance
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Local Ambient Eyes")
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(SubcoreTheme.fg)
                    Text(vis?.lastSceneCue ?? vis?.lastError ?? "100% local in-RAM webcam perception")
                        .font(.caption2)
                        .foregroundStyle(SubcoreTheme.secondary)
                        .lineLimit(2)
                }
                Spacer()
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    Task { await hub.triggerVisionGlance() }
                } label: {
                    Text("Glance")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(Color(hex: 0xFCD34D))
                        .padding(.horizontal, 9)
                        .padding(.vertical, 5)
                        .background(Color(hex: 0xF59E0B).opacity(0.16), in: Capsule())
                }
                Toggle("", isOn: Binding(
                    get: { vis?.enabled ?? false },
                    set: { next in Task { await hub.toggleVision(next) } }
                ))
                .labelsHidden()
                .tint(Color(hex: 0xF59E0B))
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var motePlaylistSection: some View {
        let playlist = hub.snapshot?.playlist
        let tracks = playlist?.tracks ?? []
        let playlistName = playlist?.name ?? "Mote's Rotation"

        return VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(playlistName)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.faint)
                        .textCase(.uppercase)
                    if let desc = playlist?.description, !desc.isEmpty {
                        Text(desc)
                            .font(.caption2)
                            .foregroundStyle(SubcoreTheme.secondary)
                            .lineLimit(1)
                    }
                }
                Spacer()
                HStack(spacing: 8) {
                    if let pl = playlist, !pl.unsyncedTrackIds.isEmpty {
                        Button {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            Task {
                                await hub.syncAgentPlaylistIfNeeded(pl)
                                await hub.refreshSnapshot()
                            }
                        } label: {
                            Label(music.isSyncingPlaylist ? "Syncing" : "Sync", systemImage: "arrow.triangle.2.circlepath")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(Color(hex: 0x8AB4FF))
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                                .background(SubcoreTheme.accent.opacity(0.16), in: Capsule())
                        }
                        .disabled(music.isSyncingPlaylist)
                    }

                    if !tracks.isEmpty {
                        Button {
                            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                            MusicController.shared.playAgentPlaylist(
                                trackIds: tracks.map(\.trackId),
                                startAtIndex: 0
                            )
                        } label: {
                            Label("Play", systemImage: "play.fill")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(.white)
                                .padding(.horizontal, 12)
                                .padding(.vertical, 6)
                                .background(Color(hex: 0xFA2D48), in: Capsule())
                        }
                    }
                }
            }

            if let syncErr = music.lastSyncError, !syncErr.isEmpty {
                Text("Apple Music sync: \(syncErr)")
                    .font(.caption2)
                    .foregroundStyle(.orange)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 6)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.orange.opacity(0.10), in: RoundedRectangle(cornerRadius: 10))
            }

            if tracks.isEmpty {
                Text("No tracks yet — Mote quietly adds finds here during music rabbit holes or chats, and syncs them straight into Apple Music.")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
                    .padding(12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 14))
                    .overlay(RoundedRectangle(cornerRadius: 14).stroke(SubcoreTheme.hairline, lineWidth: 1))
            } else {
                VStack(spacing: 0) {
                    ForEach(Array(tracks.prefix(10).enumerated()), id: \.element.stableId) { idx, track in
                        Button {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            MusicController.shared.playAgentPlaylist(
                                trackIds: tracks.map(\.trackId),
                                startAtIndex: idx
                            )
                        } label: {
                            HStack(alignment: .top, spacing: 10) {
                                Image(systemName: "music.note")
                                    .font(.system(size: 13, weight: .semibold))
                                    .foregroundStyle(Color(hex: 0xFA2D48))
                                    .frame(width: 22, height: 22)
                                    .background(Color(hex: 0xFA2D48).opacity(0.14), in: Circle())
                                    .padding(.top, 2)

                                VStack(alignment: .leading, spacing: 2) {
                                    Text(track.title)
                                        .font(.subheadline.weight(.semibold))
                                        .foregroundStyle(SubcoreTheme.fg)
                                        .lineLimit(1)
                                    Text(track.artist)
                                        .font(.caption)
                                        .foregroundStyle(SubcoreTheme.secondary)
                                        .lineLimit(1)
                                    if let note = track.note, !note.isEmpty {
                                        Text(note)
                                            .font(.caption2)
                                            .foregroundStyle(SubcoreTheme.faint)
                                            .lineLimit(2)
                                            .padding(.top, 2)
                                    }
                                }
                                Spacer(minLength: 6)
                                Image(systemName: track.syncedToIos ? "checkmark.circle.fill" : "arrow.triangle.2.circlepath")
                                    .font(.caption)
                                    .foregroundStyle(track.syncedToIos ? Color(hex: 0x6EE7B7) : SubcoreTheme.faint)
                                    .padding(.top, 4)
                            }
                            .padding(.horizontal, 12)
                            .padding(.vertical, 10)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)

                        if idx < min(tracks.count, 10) - 1 {
                            Divider()
                                .overlay(SubcoreTheme.hairline)
                                .padding(.leading, 44)
                        }
                    }
                }
                .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
            }
        }
    }

    private var totemSmartHomeSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Totem Smart Home")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.faint)
                    .textCase(.uppercase)
                Spacer()
                if let t = hub.totem {
                    Text(t.running ? "\(t.deviceCount) devices · online" : "offline")
                        .font(.caption2.monospaced())
                        .foregroundStyle(t.running ? Color(hex: 0x6EE7B7) : .orange)
                }
            }

            if let t = hub.totem, !t.devices.isEmpty {
                LazyVGrid(columns: columns, spacing: 10) {
                    ForEach(t.devices.prefix(8)) { dev in
                        actionTile(
                            dev.name,
                            dev.room.map { "\($0) · \(dev.state)" } ?? dev.state,
                            dev.isOn ? "lightbulb.fill" : "lightbulb",
                            dev.isOn ? Color(hex: 0xFBBF24) : SubcoreTheme.secondary
                        ) {
                            await hub.triggerTotemAction(
                                action: dev.isOn ? "off" : "on",
                                target: dev.targetName
                            )
                        }
                    }
                }
            } else {
                Text(hub.totem?.detail ?? "Connecting to local Totem hub…")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
                    .padding(12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 14))
            }

            if let scenes = hub.totem?.scenes, !scenes.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(scenes, id: \.self) { scene in
                            Button {
                                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                Task { await hub.triggerTotemAction(action: "scene", target: scene) }
                            } label: {
                                Label(scene, systemImage: "sparkles")
                                    .font(.caption.weight(.medium))
                                    .foregroundStyle(Color(hex: 0x8AB4FF))
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 7)
                                    .background(SubcoreTheme.card, in: Capsule())
                                    .overlay(Capsule().stroke(SubcoreTheme.hairline, lineWidth: 1))
                            }
                        }
                    }
                }
            }
        }
    }

    private var iosSignalsSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Send iPhone Signal to Thalamus")
                .font(.caption.weight(.semibold))
                .foregroundStyle(SubcoreTheme.faint)
                .textCase(.uppercase)

            LazyVGrid(columns: columns, spacing: 10) {
                actionTile("Arriving Home", "8m ETA · arrival reflex", "car.fill", Color(hex: 0x3B76FF)) {
                    await hub.sendIosSignal(IosSignalPayload(
                        eventType: "arriving_home",
                        locationContext: "commuting",
                        etaHomeMin: 8,
                        carplayConnected: true
                    ))
                }

                actionTile("Arrived Home", "Transition to home", "house.fill", Color(hex: 0x5EEAD4)) {
                    await hub.sendIosSignal(IosSignalPayload(
                        eventType: "arrived_home",
                        locationContext: "home",
                        etaHomeMin: 0
                    ))
                }

                actionTile("Bedtime Charging", "Wind-down lights", "moon.stars.fill", Color(hex: 0x8B88F8)) {
                    await hub.sendIosSignal(IosSignalPayload(
                        eventType: "charging_night",
                        locationContext: "home",
                        isCharging: true
                    ))
                }

                actionTile("Travel Lock", "Auto-freeze baselines", "airplane", Color(hex: 0xD99B52)) {
                    await hub.sendIosSignal(IosSignalPayload(
                        eventType: "state_ping",
                        locationContext: "travel"
                    ))
                }
            }

            HStack(spacing: 8) {
                TextField("Quick mood or context ping…", text: $moodNote)
                    .font(.subheadline)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 12))
                    .overlay(RoundedRectangle(cornerRadius: 12).stroke(SubcoreTheme.hairline, lineWidth: 1))

                Button("Send") {
                    let note = moodNote.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !note.isEmpty else { return }
                    moodNote = ""
                    Task {
                        await hub.sendIosSignal(IosSignalPayload(eventType: "manual_mood", moodNote: note))
                    }
                }
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.white)
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .background(SubcoreTheme.accent, in: RoundedRectangle(cornerRadius: 12))
            }
        }
    }

    private var motorCortexSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Motor Cortex Controls")
                .font(.caption.weight(.semibold))
                .foregroundStyle(SubcoreTheme.faint)
                .textCase(.uppercase)

            LazyVGrid(columns: columns, spacing: 10) {
                actionTile("Warm Lights", "Tier 0 · WiZ 2700K", "lightbulb.fill", Color(hex: 0xD99B52)) {
                    await hub.triggerWizScene(brightness: 120, colortemp: 2700)
                }

                actionTile("DND On", "Tier 1 · iCloud Focus", "moon.fill", Color(hex: 0x8B88F8)) {
                    await hub.triggerFocusMode(enabled: true)
                }

                actionTile("DND Off", "Tier 1 · Clear Focus", "sun.max.fill", Color(hex: 0xCBD5E1)) {
                    await hub.triggerFocusMode(enabled: false)
                }

                actionTile("Test Push", "Tier 1 · iOS Push", "bell.badge.fill", Color(hex: 0x3B76FF)) {
                    await hub.sendTestPush()
                }
            }
        }
    }

    private var recentActionsSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Motor Cortex Audit Log")
                .font(.caption.weight(.semibold))
                .foregroundStyle(SubcoreTheme.faint)
                .textCase(.uppercase)

            if hub.actuatorActions.isEmpty {
                Text("No actuator actions logged yet.")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
                    .padding(14)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 14))
            } else {
                ForEach(hub.actuatorActions, id: \.stableId) { act in
                    VStack(alignment: .leading, spacing: 4) {
                        HStack {
                            Text(act.actuator.replacingOccurrences(of: "_", with: " "))
                                .font(.subheadline.weight(.medium))
                                .foregroundStyle(SubcoreTheme.fg)
                            Spacer()
                            Text("\(act.tierBadge) · \(act.status)")
                                .font(.caption2.monospaced())
                                .foregroundStyle(SubcoreTheme.secondary)
                        }
                        Text(act.summary)
                            .font(.caption)
                            .foregroundStyle(SubcoreTheme.secondary)
                    }
                    .padding(12)
                    .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 14))
                    .overlay(RoundedRectangle(cornerRadius: 14).stroke(SubcoreTheme.hairline, lineWidth: 1))
                }
            }
        }
    }

    private func actionTile(
        _ title: String,
        _ subtitle: String,
        _ icon: String,
        _ color: Color,
        action: @escaping () async -> Void
    ) -> some View {
        Button {
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            Task { await action() }
        } label: {
            VStack(alignment: .leading, spacing: 8) {
                Image(systemName: icon)
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(color)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.fg)
                    Text(subtitle)
                        .font(.caption2)
                        .foregroundStyle(SubcoreTheme.secondary)
                        .lineLimit(1)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(13)
            .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
        }
    }
}
