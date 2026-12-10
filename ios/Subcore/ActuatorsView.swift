import SwiftUI

// MARK: - Detail View 3: Bluesky

struct BlueskyDetailView: View {
    @EnvironmentObject var hub: HubClient
    let agentName: String

    var body: some View {
        let bsky = hub.bluesky
        let handle = bsky?.handle ?? "subcortical.org"
        let recent = bsky?.recentPosts ?? []

        ScrollView {
            VStack(spacing: 16) {
                // Profile & Stats Card
                VStack(alignment: .leading, spacing: 14) {
                    HStack(alignment: .center) {
                        VStack(alignment: .leading, spacing: 3) {
                            if let pUrl = bsky?.profileUrl, let url = URL(string: pUrl) {
                                Link(destination: url) {
                                    HStack(spacing: 5) {
                                        Text("@\(handle)")
                                            .font(.headline.weight(.semibold))
                                            .foregroundStyle(Color(hex: 0x38BDF8))
                                        Image(systemName: "arrow.up.right")
                                            .font(.caption.weight(.semibold))
                                            .foregroundStyle(Color(hex: 0x38BDF8))
                                    }
                                }
                            } else {
                                Text("@\(handle)")
                                    .font(.headline.weight(.semibold))
                                    .foregroundStyle(SubcoreTheme.fg)
                            }
                            Text(bsky?.configured == true ? "Live on Bluesky" : "Waiting for credentials")
                                .font(.caption)
                                .foregroundStyle(SubcoreTheme.secondary)
                        }
                        Spacer()
                        Button {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            Task { await hub.triggerBlueskyPulse() }
                        } label: {
                            Label("Pulse", systemImage: "arrow.clockwise")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(Color(hex: 0x7DD3FC))
                                .padding(.horizontal, 12)
                                .padding(.vertical, 7)
                                .background(Color(hex: 0x0085FF).opacity(0.20), in: Capsule())
                        }
                    }

                    if let b = bsky, b.configured {
                        LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible()), GridItem(.flexible())], spacing: 10) {
                            statCell("Posts", "\(b.postsTotal)")
                            statCell("Replies", "\(b.repliesTotal)")
                            statCell("Likes", "\(b.likesGivenTotal)")
                            statCell("Following", "\(b.followsTotal)")
                            statCell("Engaged", "\(b.engagementReceivedTotal)")
                            statCell("Blocked", "\(b.hijackAttemptsBlocked)")
                        }
                    }
                }
                .padding(16)
                .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))

                // Recent Posts & Replies
                VStack(alignment: .leading, spacing: 10) {
                    Text("Recent posts & replies")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.fg)

                    if recent.isEmpty {
                        Text("No recent Bluesky posts yet.")
                            .font(.footnote)
                            .foregroundStyle(SubcoreTheme.secondary)
                            .padding(14)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 14))
                    } else {
                        ForEach(recent) { post in
                            VStack(alignment: .leading, spacing: 8) {
                                if let replyTo = post.replyToHandle, !replyTo.isEmpty {
                                    Text("Replying to @\(replyTo)")
                                        .font(.caption)
                                        .foregroundStyle(Color(hex: 0x7DD3FC))
                                }

                                Text(post.text)
                                    .font(.subheadline)
                                    .foregroundStyle(SubcoreTheme.fg)
                                    .fixedSize(horizontal: false, vertical: true)

                                HStack {
                                    Spacer()
                                    if let url = post.webURL(handle: handle) {
                                        Link(destination: url) {
                                            HStack(spacing: 3) {
                                                Text("Open")
                                                Image(systemName: "arrow.up.right")
                                                    .font(.system(size: 10, weight: .semibold))
                                            }
                                            .font(.caption.weight(.medium))
                                            .foregroundStyle(Color(hex: 0x38BDF8))
                                        }
                                    }
                                }
                            }
                            .padding(14)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
                        }
                    }
                }
            }
            .padding(16)
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .navigationTitle("Bluesky")
        .navigationBarTitleDisplayMode(.inline)
        .task { await hub.refreshWorldSenses() }
        .refreshable { await hub.refreshWorldSenses() }
    }

    private func statCell(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(value)
                .font(.headline.weight(.semibold).monospacedDigit())
                .foregroundStyle(SubcoreTheme.fg)
            Text(label)
                .font(.caption2)
                .foregroundStyle(SubcoreTheme.secondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }
}

// MARK: - Detail View 4: Music & Playlist

struct MusicDetailView: View {
    @EnvironmentObject var hub: HubClient
    @ObservedObject private var music = MusicController.shared

    var body: some View {
        let playlist = hub.snapshot?.playlist
        let tracks = playlist?.tracks ?? []
        let playlistName = playlist?.name ?? "Mote's Rotation"

        ScrollView {
            VStack(spacing: 16) {
                // Now Playing & Aux Control
                VStack(alignment: .leading, spacing: 12) {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Apple Music Aux")
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(SubcoreTheme.fg)
                            if music.isPlaying, let title = music.currentTitle {
                                Text(music.currentArtist.map { "\(title) · \($0)" } ?? title)
                                    .font(.caption)
                                    .foregroundStyle(Color(hex: 0xFB7185))
                                    .lineLimit(1)
                            } else {
                                Text(music.authorizationStatus == .authorized ? "Not playing right now" : "Apple Music permission needed")
                                    .font(.caption)
                                    .foregroundStyle(SubcoreTheme.secondary)
                            }
                        }
                        Spacer()
                        Picker("Aux", selection: $music.auxMode) {
                            ForEach(AuxAccessMode.allCases) { mode in
                                Text(mode.label).tag(mode)
                            }
                        }
                        .pickerStyle(.menu)
                    }

                    if music.authorizationStatus != .authorized {
                        Button("Allow Apple Music Access") {
                            music.requestPermission()
                        }
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 7)
                        .background(Color(hex: 0xFA2D48), in: Capsule())
                    }
                }
                .padding(16)
                .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))

                // Curated Playlist
                VStack(alignment: .leading, spacing: 10) {
                    HStack(alignment: .center) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(playlistName)
                                .font(.headline.weight(.semibold))
                                .foregroundStyle(SubcoreTheme.fg)
                            if let desc = playlist?.description, !desc.isEmpty {
                                Text(desc)
                                    .font(.caption)
                                    .foregroundStyle(SubcoreTheme.secondary)
                                    .lineLimit(2)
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
                        Text("No tracks yet — finds added during music rabbit holes and chats show up here.")
                            .font(.footnote)
                            .foregroundStyle(SubcoreTheme.secondary)
                            .padding(14)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16))
                    } else {
                        VStack(spacing: 0) {
                            ForEach(Array(tracks.enumerated()), id: \.element.stableId) { idx, track in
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
                                            .frame(width: 24, height: 24)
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

                                if idx < tracks.count - 1 {
                                    Divider()
                                        .overlay(SubcoreTheme.hairline)
                                        .padding(.leading, 46)
                                }
                            }
                        }
                        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
                    }
                }
            }
            .padding(16)
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .navigationTitle("Music")
        .navigationBarTitleDisplayMode(.inline)
        .refreshable { await hub.refreshSnapshot() }
    }
}

// MARK: - Detail View 5: Explore & Sandbox

struct ExploreDetailView: View {
    @EnvironmentObject var hub: HubClient
    let agentName: String
    @State private var activeSandbox: SandboxTarget?

    private var curiosity: CuriositySnapshot? { hub.snapshot?.curiosity }
    private var socialRhythm: SocialRhythmSnapshot? { hub.snapshot?.socialRhythm }

    var body: some View {
        let artifacts = (curiosity?.sandboxArtifacts ?? []).filter(\.isPlayable)
        let exps = curiosity?.recentExperiences ?? []

        ScrollView {
            VStack(spacing: 16) {
                // Action Bar
                HStack(spacing: 10) {
                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        Task { await hub.triggerCuriosityForage(topic: nil, mode: nil) }
                    } label: {
                        Label(hub.isExploring ? "Exploring…" : "Explore", systemImage: "safari")
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(Color(hex: 0x8AB4FF))
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 11)
                            .background(SubcoreTheme.accent.opacity(0.16), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).stroke(SubcoreTheme.accent.opacity(0.28), lineWidth: 1))
                    }
                    .disabled(hub.isExploring)

                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        Task { await hub.triggerCuriosityForage(topic: nil, mode: "sandbox_tinker") }
                    } label: {
                        Label("Tinker", systemImage: "hammer.fill")
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(Color(hex: 0x6EE7B7))
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 11)
                            .background(Color(hex: 0x10B981).opacity(0.16), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).stroke(Color(hex: 0x10B981).opacity(0.28), lineWidth: 1))
                    }
                    .disabled(hub.isExploring)
                }

                // Playable Sandbox Toys
                if !artifacts.isEmpty {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("Playable sandbox")
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(SubcoreTheme.fg)

                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 8) {
                                ForEach(artifacts.prefix(12)) { art in
                                    if let url = hub.resolvedAssetURL(art.previewUrl) {
                                        Button {
                                            activeSandbox = SandboxTarget(title: art.filename, url: url)
                                        } label: {
                                            Label(art.filename, systemImage: "play.fill")
                                                .font(.caption.weight(.medium))
                                                .foregroundStyle(Color(hex: 0x6EE7B7))
                                                .padding(.horizontal, 12)
                                                .padding(.vertical, 8)
                                                .background(SubcoreTheme.card, in: Capsule())
                                                .overlay(Capsule().stroke(Color(hex: 0x10B981).opacity(0.32), lineWidth: 1))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // Recent Curiosity Finds
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        Text("Recent finds")
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(SubcoreTheme.fg)
                        Spacer()
                        if let notes = curiosity?.notebookEntries, notes > 0 {
                            Text("\(notes) notebook notes")
                                .font(.caption)
                                .foregroundStyle(SubcoreTheme.secondary)
                        }
                    }

                    if exps.isEmpty {
                        Text("No independent finds yet — tap Explore or Tinker.")
                            .font(.footnote)
                            .foregroundStyle(SubcoreTheme.secondary)
                            .padding(14)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 14))
                    } else {
                        ForEach(exps, id: \.stableId) { ex in
                            let modeLabel = (ex.mode ?? ex.source)
                                .replacingOccurrences(of: "_", with: " ")
                                .capitalized

                            VStack(alignment: .leading, spacing: 8) {
                                HStack {
                                    Text(modeLabel)
                                        .font(.caption.weight(.medium))
                                        .foregroundStyle(SubcoreTheme.secondary)
                                    Spacer()
                                    Text(ex.sharedAt == nil ? "Pocketed" : "Shared")
                                        .font(.caption2.weight(.medium))
                                        .foregroundStyle(ex.sharedAt == nil ? Color(hex: 0x6EA2FF) : SubcoreTheme.faint)
                                }

                                if let imgPath = ex.imageUrl, let imgUrl = hub.resolvedAssetURL(imgPath) {
                                    AsyncImage(url: imgUrl) { image in
                                        image.resizable().scaledToFill()
                                    } placeholder: {
                                        Color.white.opacity(0.04)
                                    }
                                    .frame(height: 150)
                                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                                }

                                Text(ex.title)
                                    .font(.subheadline.weight(.semibold))
                                    .foregroundStyle(SubcoreTheme.fg)

                                Text(ex.reflection)
                                    .font(.caption)
                                    .foregroundStyle(SubcoreTheme.secondary)

                                if let u = ex.url, u.hasPrefix("/sandbox/"), let resolved = hub.resolvedAssetURL(u) {
                                    Button {
                                        activeSandbox = SandboxTarget(title: ex.title, url: resolved)
                                    } label: {
                                        Label("Open sandbox", systemImage: "play.circle.fill")
                                            .font(.caption.weight(.semibold))
                                            .foregroundStyle(Color(hex: 0x6EE7B7))
                                    }
                                    .padding(.top, 2)
                                }
                            }
                            .padding(14)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
                        }
                    }
                }
            }
            .padding(16)
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .navigationTitle("Explore & Studio")
        .navigationBarTitleDisplayMode(.inline)
        .sheet(item: $activeSandbox) { target in
            SandboxSheetView(title: target.title, url: target.url)
        }
        .refreshable { await hub.refreshSnapshot() }
    }
}

// MARK: - Detail View 6: Home & Vibe (Totem Lights, Autonomic Habits, Vibe & Biometrics)

struct HomeAndVibeDetailView: View {
    @EnvironmentObject var hub: HubClient

    private let columns = [
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
    ]

    private var policy: ModulationPolicy? { hub.snapshot?.policy }
    private var state: StateVector? { hub.snapshot?.state }
    private var tick: TelemetryTick? { hub.snapshot?.latestTick }
    private var thalamus: ThalamusSnapshot? { hub.snapshot?.thalamus }

    var body: some View {
        ScrollView {
            VStack(spacing: 16) {
                totemLightsCard
                heroVibeCard
                vibeMixCard
                biometricsCard
                thalamusCard
                plasticityCard
            }
            .padding(16)
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .navigationTitle("Home & Vibe")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            await hub.refreshTotem()
            await hub.refreshWorldSenses()
        }
        .refreshable {
            await hub.refreshTotem()
            await hub.refreshWorldSenses()
            await hub.refreshSnapshot()
        }
    }

    private var totemLightsCard: some View {
        let auto = hub.autonomic

        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Room lights")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                if let t = hub.totem {
                    Text(t.running ? "\(t.deviceCount) online" : "Offline")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(t.running ? Color(hex: 0x6EE7B7) : .orange)
                }
            }

            if let t = hub.totem, !t.devices.isEmpty {
                LazyVGrid(columns: columns, spacing: 10) {
                    ForEach(t.devices.prefix(8)) { dev in
                        Button {
                            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                            Task {
                                await hub.triggerTotemAction(
                                    action: dev.isOn ? "off" : "on",
                                    target: dev.targetName
                                )
                            }
                        } label: {
                            VStack(alignment: .leading, spacing: 8) {
                                Image(systemName: dev.isOn ? "lightbulb.fill" : "lightbulb")
                                    .font(.system(size: 16, weight: .semibold))
                                    .foregroundStyle(dev.isOn ? Color(hex: 0xFBBF24) : SubcoreTheme.secondary)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(dev.name)
                                        .font(.subheadline.weight(.medium))
                                        .foregroundStyle(SubcoreTheme.fg)
                                        .lineLimit(1)
                                    Text(dev.room.map { "\($0) · \(dev.state)" } ?? dev.state)
                                        .font(.caption2)
                                        .foregroundStyle(SubcoreTheme.secondary)
                                        .lineLimit(1)
                                }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(12)
                            .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 14, style: .continuous)
                                    .stroke(dev.isOn ? Color(hex: 0xFBBF24).opacity(0.32) : SubcoreTheme.hairline, lineWidth: 1)
                            )
                        }
                        .buttonStyle(.plain)
                    }
                }
            } else {
                Text(hub.totem?.detail ?? "Connecting to local Totem hub…")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            }

            Divider().overlay(SubcoreTheme.hairline)

            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Autonomic room habits")
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(SubcoreTheme.fg)
                    Text(auto?.lastReflexSummary ?? "Quietly adjusts lighting from circadian rhythm")
                        .font(.caption)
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
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var heroVibeCard: some View {
        let mode = policy?.mode ?? "Clear"
        let accent = SubcoreTheme.vibeColor(for: mode)

        return VStack(alignment: .leading, spacing: 0) {
            ZStack(alignment: .bottom) {
                Color(hex: 0x09090C)
                Image(SubcoreTheme.vibeAssetName(for: mode))
                    .resizable()
                    .scaledToFit()
                    .frame(maxWidth: .infinity, maxHeight: 168)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)

                LinearGradient(
                    colors: [.clear, SubcoreTheme.card],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 36)
            }
            .frame(height: 192)

            VStack(alignment: .leading, spacing: 5) {
                HStack(alignment: .firstTextBaseline) {
                    Text(mode)
                        .font(.title3.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.fg)
                    Spacer()
                    Text("\(policy?.effort ?? "low") effort")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(accent)
                }

                Text(policy?.rationale ?? "Connect to your Mac Hub to stream your live subcortical state.")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            }
            .padding(15)
        }
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var vibeMixCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Vibe mix")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                Text("Tap to correct")
                    .font(.caption)
                    .foregroundStyle(SubcoreTheme.faint)
            }

            let vibes = policy?.vibes ?? []
            if vibes.isEmpty {
                Text("Waiting for telemetry…")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            } else {
                ForEach(Array(vibes.enumerated()), id: \.element.id) { idx, vibe in
                    let isTop = idx == 0
                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        Task { await hub.correctVibe(vibe.name) }
                    } label: {
                        HStack(spacing: 10) {
                            Image(SubcoreTheme.vibeAssetName(for: vibe.name))
                                .resizable()
                                .scaledToFill()
                                .frame(width: 24, height: 24)
                                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                                .opacity(isTop ? 1.0 : 0.65)

                            VStack(spacing: 4) {
                                HStack {
                                    Text(vibe.name)
                                        .font(.subheadline.weight(isTop ? .semibold : .regular))
                                        .foregroundStyle(isTop ? SubcoreTheme.fg : SubcoreTheme.secondary)
                                    Spacer()
                                    Text("\(vibe.pct)%")
                                        .font(.caption.monospacedDigit())
                                        .foregroundStyle(isTop ? SubcoreTheme.fg : SubcoreTheme.faint)
                                }
                                GeometryReader { geo in
                                    ZStack(alignment: .leading) {
                                        Capsule().fill(Color.white.opacity(0.06))
                                        Capsule()
                                            .fill(isTop ? SubcoreTheme.vibeColor(for: vibe.name) : Color.white.opacity(0.22))
                                            .frame(width: geo.size.width * CGFloat(vibe.pct) / 100.0)
                                    }
                                }
                                .frame(height: 4)
                            }
                        }
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var biometricsCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Live physiology")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(SubcoreTheme.fg)

            signalRow("Heart rate", tick?.hrBpm.map { "\(Int($0.rounded())) bpm" } ?? "--")
            signalRow("HRV", hrvDisplay)
            signalRow("Recovery", tick?.recoveryPct.map { "\(Int($0.rounded()))%" } ?? "--")
            signalRow("Stress", tick?.stressScore.map { "\(Int($0.rounded()))" } ?? "--")
            signalRow("Sleep", sleepDisplay)
            signalRow("Mac focus", focusDisplay)

            if let workout = tick?.lastWorkoutSummary, !workout.isEmpty {
                Text(workout)
                    .font(.caption)
                    .foregroundStyle(SubcoreTheme.secondary)
                    .padding(.top, 4)
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var thalamusCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Thalamus salience")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                if let phase = thalamus?.solarPhase {
                    let deg = thalamus?.solarElevationDeg.map { " · \(Int($0.rounded()))°" } ?? ""
                    Text("\(phase.replacingOccurrences(of: "_", with: " ").capitalized)\(deg)")
                        .font(.caption)
                        .foregroundStyle(SubcoreTheme.secondary)
                }
            }

            if let ios = thalamus?.iosState {
                HStack {
                    Label(
                        (ios.locationContext ?? ios.lastEventType).replacingOccurrences(of: "_", with: " ").capitalized,
                        systemImage: "iphone"
                    )
                    .font(.subheadline)
                    .foregroundStyle(SubcoreTheme.fg)
                    Spacer()
                    if let focus = ios.focusMode, focus != "none" {
                        Text(focus.replacingOccurrences(of: "_", with: " ").capitalized)
                            .font(.caption.weight(.medium))
                            .padding(.horizontal, 9)
                            .padding(.vertical, 3)
                            .background(SubcoreTheme.accent.opacity(0.18), in: Capsule())
                            .foregroundStyle(Color(hex: 0x8AB4FF))
                    }
                }
            }

            let deltas = thalamus?.topSalience ?? []
            if deltas.isEmpty {
                Text("Baselines steady — no active prediction errors.")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            } else {
                ForEach(deltas) { delta in
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(delta.label)
                                .font(.subheadline.weight(.medium))
                                .foregroundStyle(SubcoreTheme.fg)
                            Text(delta.detail)
                                .font(.caption)
                                .foregroundStyle(SubcoreTheme.secondary)
                        }
                        Spacer()
                        Text(String(format: "%+.1fσ", delta.zScore))
                            .font(.caption.monospaced().weight(.semibold))
                            .foregroundStyle(Color(hex: 0x6EA2FF))
                    }
                    .padding(10)
                    .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 12))
                }
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var plasticityCard: some View {
        let open = !(state?.plasticityLocked ?? false)
        return HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text("Adaptive learning")
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(SubcoreTheme.fg)
                Text(open ? "\(policy?.learnedHours ?? 0)h circadian rhythm modeled" : "Weights frozen")
                    .font(.caption)
                    .foregroundStyle(SubcoreTheme.secondary)
            }
            Spacer()
            Toggle("", isOn: Binding(
                get: { open },
                set: { _ in
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    Task { await hub.togglePlasticity() }
                }
            ))
            .labelsHidden()
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private func signalRow(_ label: String, _ value: String) -> some View {
        HStack {
            Text(label)
                .font(.subheadline)
                .foregroundStyle(SubcoreTheme.secondary)
            Spacer()
            Text(value)
                .font(.subheadline.monospacedDigit())
                .foregroundStyle(SubcoreTheme.fg)
        }
    }

    private var hrvDisplay: String {
        guard let hrv = tick?.hrvMs else { return "--" }
        if let delta = policy?.hrvDeltaPct {
            let sign = delta >= 0 ? "+" : ""
            return "\(Int(hrv.rounded())) ms (\(sign)\(Int(delta.rounded()))%)"
        }
        return "\(Int(hrv.rounded())) ms"
    }

    private var sleepDisplay: String {
        guard let score = tick?.sleepScore else { return "--" }
        if let hrs = tick?.sleepHours {
            return String(format: "%.0f (%.1fh)", score, hrs)
        }
        return String(format: "%.0f", score)
    }

    private var focusDisplay: String {
        guard let cat = tick?.macAppCategory else { return "--" }
        let mins = Int((policy?.focusStreakMin ?? 0).rounded())
        return "\(cat.capitalized) · \(mins)m"
    }
}
