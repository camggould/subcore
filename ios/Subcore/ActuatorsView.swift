import SwiftUI

// MARK: - Detail View 3: Bluesky

struct BlueskyDetailView: View {
    @EnvironmentObject var hub: HubClient
    let agentName: String
    @State private var visibleCount = 6

    var body: some View {
        let bsky = hub.bluesky
        let handle = bsky?.handle ?? "Not connected"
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
                        ForEach(recent.prefix(visibleCount)) { post in
                            let ago = RelativeTimeFormatter.string(from: post.createdAt)
                            VStack(alignment: .leading, spacing: 8) {
                                HStack {
                                    Text("@\(handle)")
                                        .font(.caption.weight(.semibold))
                                        .foregroundStyle(SubcoreTheme.fg)
                                    Spacer()
                                    if !ago.isEmpty {
                                        Text(ago)
                                            .font(.caption2)
                                            .foregroundStyle(SubcoreTheme.faint)
                                    }
                                }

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
                                                Text("Open on Bluesky")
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

                        if visibleCount < recent.count {
                            Button {
                                visibleCount += 6
                            } label: {
                                Text("Show older posts")
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(SubcoreTheme.secondary)
                                    .frame(maxWidth: .infinity)
                                    .padding(.vertical, 10)
                                    .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                                    .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
                            }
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
        let playlistName = playlist?.name ?? "\(hub.snapshot?.identity?.name ?? "Subcore")'s Rotation"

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
                                        let addedAgo = RelativeTimeFormatter.string(from: track.addedAt)
                                        if !addedAgo.isEmpty {
                                            Text(addedAgo)
                                                .font(.caption2)
                                                .foregroundStyle(Color(hex: 0xFB7185).opacity(0.65))
                                                .padding(.top, 3)
                                        }
                                    }
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 10)
                                    .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)

                                if idx < tracks.count - 1 {
                                    Divider()
                                        .overlay(Color(hex: 0xFA2D48).opacity(0.14))
                                        .padding(.leading, 46)
                                }
                            }
                        }
                        .background(
                            LinearGradient(
                                colors: [Color(hex: 0xFA2D48).opacity(0.14), Color(hex: 0xA855F7).opacity(0.08), SubcoreTheme.card],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            ),
                            in: RoundedRectangle(cornerRadius: 16, style: .continuous)
                        )
                        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(Color(hex: 0xFB7185).opacity(0.24), lineWidth: 1))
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
    @State private var selectedCategory: String = "all"
    @State private var pagedExperiences: [AgentExperience] = []
    @State private var hasMoreExperiences = false
    @State private var isLoadingMore = false

    private var curiosity: CuriositySnapshot? { hub.snapshot?.curiosity }

    private let categoryOptions: [(id: String, label: String)] = [
        ("all", "All"),
        ("news", "Discoveries"),
        ("building", "Building"),
        ("music", "Music"),
    ]

    var body: some View {
        let artifacts = (curiosity?.sandboxArtifacts ?? []).filter(\.isPlayable)
        let exps = pagedExperiences.isEmpty ? (curiosity?.recentExperiences ?? []) : pagedExperiences

        ScrollView {
            VStack(spacing: 16) {
                // Segmented Catalogue Filter
                Picker("Category", selection: $selectedCategory) {
                    ForEach(categoryOptions, id: \.id) { opt in
                        Text(opt.label).tag(opt.id)
                    }
                }
                .pickerStyle(.segmented)
                .onChange(of: selectedCategory) { _, _ in
                    Task { await loadPage(reset: true) }
                }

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
                            let ago = RelativeTimeFormatter.string(from: ex.createdAt)

                            VStack(alignment: .leading, spacing: 8) {
                                HStack {
                                    Text(modeLabel)
                                        .font(.caption.weight(.medium))
                                        .foregroundStyle(SubcoreTheme.secondary)
                                    Spacer()
                                    if !ago.isEmpty {
                                        Text(ago)
                                            .font(.caption2)
                                            .foregroundStyle(SubcoreTheme.faint)
                                    }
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

                        if hasMoreExperiences {
                            Button {
                                Task { await loadPage(reset: false) }
                            } label: {
                                Text(isLoadingMore ? "Loading…" : "Load more")
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(SubcoreTheme.secondary)
                                    .frame(maxWidth: .infinity)
                                    .padding(.vertical, 10)
                                    .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                                    .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
                            }
                            .disabled(isLoadingMore)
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
        .task { await loadPage(reset: true) }
        .refreshable {
            await hub.refreshSnapshot()
            await loadPage(reset: true)
        }
    }

    private func loadPage(reset: Bool) async {
        isLoadingMore = true
        defer { isLoadingMore = false }
        let offset = reset ? 0 : pagedExperiences.count
        if let page = await hub.fetchExperiencesPage(category: selectedCategory, offset: offset, limit: 10) {
            hasMoreExperiences = page.hasMore
            if reset {
                pagedExperiences = page.experiences
            } else {
                pagedExperiences.append(contentsOf: page.experiences)
            }
        }
    }
}

// MARK: - Detail View 6: Home & Vibe (Totem Lights, Autonomic Habits, Vibe & Biometrics)

struct HomeAndVibeDetailView: View {
    @EnvironmentObject var hub: HubClient
    @State private var showSmartHomeSettings = false
    @State private var selectedLightForControls: TotemDevice?
    @State private var corosJustSynced = false

    private let columns = [
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
    ]

    private var policy: ModulationPolicy? { hub.snapshot?.policy }
    private var tick: TelemetryTick? { hub.snapshot?.latestTick }
    private var thalamus: ThalamusSnapshot? { hub.snapshot?.thalamus }

    var body: some View {
        ScrollView {
            VStack(spacing: 16) {
                heroVibeCard
                vibeMixCard
                biometricsCard
                totemLightsCard
                ambientVisionCard
                thalamusCard
            }
            .padding(16)
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .navigationTitle("Vibe & Space")
        .navigationBarTitleDisplayMode(.inline)
        .sheet(isPresented: $showSmartHomeSettings) {
            SmartHomeSettingsSheet()
                .environmentObject(hub)
        }
        .sheet(item: $selectedLightForControls) { device in
            TotemLightControlSheet(device: device)
                .environmentObject(hub)
                .presentationDetents([.medium])
        }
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
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Room lights")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                if let t = hub.totem {
                    Text(t.running ? "\(t.deviceCount) online" : "Offline")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(t.running ? Color(hex: 0x6EE7B7) : .orange)
                }
                Spacer()
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    showSmartHomeSettings = true
                } label: {
                    Image(systemName: "gearshape.fill")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(SubcoreTheme.secondary)
                        .frame(width: 28, height: 28)
                        .background(SubcoreTheme.elevated, in: Circle())
                        .overlay(Circle().stroke(SubcoreTheme.hairline, lineWidth: 1))
                }
                .accessibilityLabel("Smart home settings")
            }

            if let t = hub.totem, !t.devices.isEmpty {
                LazyVGrid(columns: columns, spacing: 10) {
                    ForEach(t.devices.prefix(8)) { dev in
                        let glowColor = lightGlowColor(for: dev)
                        VStack(alignment: .leading, spacing: 8) {
                            HStack {
                                Image(systemName: dev.isOn ? "lightbulb.fill" : "lightbulb")
                                    .font(.system(size: 16, weight: .semibold))
                                    .foregroundStyle(glowColor)
                                Spacer()
                                Button {
                                    UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                                    Task {
                                        await hub.triggerTotemAction(
                                            action: dev.isOn ? "off" : "on",
                                            target: dev.targetName
                                        )
                                    }
                                } label: {
                                    Image(systemName: "power")
                                        .font(.system(size: 11, weight: .bold))
                                        .foregroundStyle(dev.isOn ? glowColor : SubcoreTheme.secondary)
                                        .frame(width: 26, height: 26)
                                        .background(
                                            dev.isOn ? glowColor.opacity(0.18) : Color.white.opacity(0.06),
                                            in: Circle()
                                        )
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel(dev.isOn ? "Turn off \(dev.effectiveName)" : "Turn on \(dev.effectiveName)")
                            }

                            VStack(alignment: .leading, spacing: 2) {
                                Text(dev.effectiveName)
                                    .font(.subheadline.weight(.medium))
                                    .foregroundStyle(SubcoreTheme.fg)
                                    .lineLimit(1)
                                HStack {
                                    Text(dev.room ?? "Room")
                                        .font(.caption2)
                                        .foregroundStyle(SubcoreTheme.secondary)
                                        .lineLimit(1)
                                    Spacer()
                                    Text(dev.isOn ? "\(dev.brightnessPct)%" : "Off")
                                        .font(.caption2.monospacedDigit())
                                        .foregroundStyle(dev.isOn ? glowColor : SubcoreTheme.faint)
                                        .lineLimit(1)
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(12)
                        .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 14, style: .continuous)
                                .stroke(dev.isOn ? glowColor.opacity(0.34) : SubcoreTheme.hairline, lineWidth: 1)
                        )
                        .contentShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                        .onTapGesture {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            selectedLightForControls = dev
                        }
                    }
                }
            } else {
                Text(hub.totem?.detail ?? "Connecting to local Totem hub…")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var ambientVisionCard: some View {
        let vis = hub.vision
        let isEnabled = vis?.enabled ?? false
        let allowFrames = vis?.allowLlmGlances ?? true
        let intervalSec = vis?.intervalSec ?? 300
        let cadenceLabel: String = {
            if intervalSec == 0 { return "On-demand only" }
            return "Every \(max(1, intervalSec / 60)) min"
        }()

        return VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                Image(systemName: isEnabled ? "camera.fill" : "camera")
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(isEnabled ? Color(hex: 0x22D3EE) : SubcoreTheme.secondary)
                    .frame(width: 30, height: 30)
                    .background(
                        (isEnabled ? Color(hex: 0x22D3EE) : Color.white).opacity(isEnabled ? 0.16 : 0.06),
                        in: RoundedRectangle(cornerRadius: 9, style: .continuous)
                    )
                VStack(alignment: .leading, spacing: 1) {
                    Text("Ambient vision")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.fg)
                    Text(isEnabled ? cadenceLabel : "Off — camera LED stays off")
                        .font(.caption2)
                        .foregroundStyle(isEnabled ? Color(hex: 0x67E8F9) : SubcoreTheme.faint)
                }
                Spacer()
                Toggle("", isOn: Binding(
                    get: { isEnabled },
                    set: { next in
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        Task { await hub.toggleVision(next) }
                    }
                ))
                .labelsHidden()
                .tint(Color(hex: 0x22D3EE))
            }

            if isEnabled {
                if let err = vis?.lastError, !err.isEmpty {
                    Text(err)
                        .font(.caption)
                        .foregroundStyle(.orange)
                } else if let cue = vis?.lastSceneCue, !cue.isEmpty {
                    let br = vis?.lastLuma.map { " (\(Int(($0 * 100).rounded()))% brightness)" } ?? ""
                    Text("\(cue.prefix(1).uppercased())\(cue.dropFirst())\(br)")
                        .font(.caption)
                        .foregroundStyle(SubcoreTheme.secondary)
                }

                Divider().overlay(SubcoreTheme.hairline)

                HStack {
                    Text("Cadence")
                        .font(.caption)
                        .foregroundStyle(SubcoreTheme.secondary)
                    Spacer()
                    Menu {
                        ForEach([(0, "On-demand only"), (300, "Every 5 min"), (900, "Every 15 min"), (1800, "Every 30 min")], id: \.0) { sec, title in
                            Button(title) {
                                Task { await hub.toggleVision(true, intervalSec: sec) }
                            }
                        }
                    } label: {
                        HStack(spacing: 4) {
                            Text(cadenceLabel)
                                .font(.caption.weight(.medium))
                            Image(systemName: "chevron.up.chevron.down")
                                .font(.system(size: 9))
                        }
                        .foregroundStyle(SubcoreTheme.fg)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    }
                }

                HStack {
                    Text("Let \(hub.snapshot?.identity?.name ?? "Subcore") see frames")
                        .font(.caption)
                        .foregroundStyle(SubcoreTheme.secondary)
                    Spacer()
                    Toggle("", isOn: Binding(
                        get: { allowFrames },
                        set: { next in
                            Task { await hub.toggleVision(true, allowLlmGlances: next) }
                        }
                    ))
                    .labelsHidden()
                    .tint(Color(hex: 0x22D3EE))
                }

                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    Task { await hub.triggerVisionGlance() }
                } label: {
                    Label("Glance now", systemImage: "eye")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.white)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                        .background(Color(hex: 0x0EA5E9).opacity(0.32), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(Color(hex: 0x38BDF8).opacity(0.38), lineWidth: 1))
                }
                .buttonStyle(.plain)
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
                Color(hex: 0x080910)
                VibeWaveformView(mode: mode)
                LinearGradient(
                    colors: [.clear, SubcoreTheme.card],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 44)
            }
            .frame(height: 186)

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
        .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var vibeMixCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Vibe spectrum")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                Text("Tap to calibrate")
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
                    let color = SubcoreTheme.vibeColor(for: vibe.name)
                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        Task { await hub.correctVibe(vibe.name) }
                    } label: {
                        HStack(spacing: 10) {
                            Image(systemName: vibeSymbolName(for: vibe.name))
                                .font(.system(size: 14, weight: .semibold))
                                .foregroundStyle(color.opacity(isTop ? 1.0 : 0.6))
                                .frame(width: 24, height: 24)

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
                                            .fill(isTop ? color : Color.white.opacity(0.22))
                                            .frame(width: max(4, geo.size.width * CGFloat(vibe.pct) / 100.0))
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

    private func vibeSymbolName(for mode: String) -> String {
        switch mode {
        case "Locked In": return "waveform.path.ecg"
        case "Worn Thin": return "wind"
        case "Scattered": return "sparkles"
        case "Off-Beat": return "dot.radiowaves.left.and.right"
        default: return "waveform"
        }
    }

    private var biometricsCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Live physiology")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    Task {
                        await hub.syncCorosNow()
                        corosJustSynced = true
                        try? await Task.sleep(for: .seconds(2.2))
                        corosJustSynced = false
                    }
                } label: {
                    HStack(spacing: 5) {
                        if hub.isSyncing {
                            ProgressView().controlSize(.mini)
                        } else if corosJustSynced {
                            Image(systemName: "checkmark")
                                .font(.caption2.weight(.bold))
                                .foregroundStyle(Color(hex: 0x34D399))
                        }
                        Text(hub.isSyncing ? "Syncing…" : (corosJustSynced ? "Synced" : "Sync COROS"))
                            .font(.caption.weight(.medium))
                            .foregroundStyle(corosJustSynced ? Color(hex: 0x34D399) : SubcoreTheme.fg)
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
                }
                .disabled(hub.isSyncing)
            }

            signalRow("Heart rate", tick?.hrBpm.map { "\(Int($0.rounded())) bpm" } ?? "--")
            signalRow("HRV", hrvDisplay)
            signalRow("Recovery", tick?.recoveryPct.map { "\(Int($0.rounded()))%" } ?? "--")
            signalRow("Stress", tick?.stressScore.map { "\(Int($0.rounded()))" } ?? "--")
            signalRow("Sleep", sleepDisplay)
            signalRow("Mac focus", focusDisplay)

            if let workout = tick?.lastWorkoutSummary, !workout.isEmpty {
                Divider().overlay(SubcoreTheme.hairline).padding(.vertical, 4)
                workoutShowcaseView(workout)
            } else if tick == nil {
                Divider().overlay(SubcoreTheme.hairline).padding(.vertical, 4)
                HStack(spacing: 10) {
                    RoundedRectangle(cornerRadius: 9, style: .continuous)
                        .fill(Color.white.opacity(0.06))
                        .frame(width: 30, height: 30)
                    VStack(alignment: .leading, spacing: 5) {
                        RoundedRectangle(cornerRadius: 4).fill(Color.white.opacity(0.08)).frame(width: 110, height: 10)
                        RoundedRectangle(cornerRadius: 4).fill(Color.white.opacity(0.05)).frame(width: 72, height: 8)
                    }
                    Spacer()
                }
                .redacted(reason: .placeholder)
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
                    let deg = thalamus?.solarElevationDeg.map { " (\(Int($0.rounded()))°)" } ?? ""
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
        return mins > 0 ? "\(cat.capitalized) (\(mins)m)" : cat.capitalized
    }

    private func lightGlowColor(for dev: TotemDevice) -> Color {
        guard dev.isOn else { return SubcoreTheme.secondary }
        if let h = dev.hue, (dev.saturation ?? 1.0) > 0.15 {
            return Color(hue: (h.truncatingRemainder(dividingBy: 360.0)) / 360.0, saturation: 0.78, brightness: 0.96)
        }
        let k = dev.colorTempKelvin ?? 3000
        if k <= 2600 { return Color(hex: 0xFF9F43) }
        if k >= 4600 { return Color(hex: 0x93C5FD) }
        return Color(hex: 0xFBBF24)
    }

    @ViewBuilder
    private func workoutShowcaseView(_ raw: String) -> some View {
        let parsed = parseWorkout(raw)
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                Image(systemName: parsed.title.lowercased().contains("run") ? "figure.run" : (parsed.isDailySummary ? "figure.walk" : "flame.fill"))
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Color(hex: 0x34D399))
                    .frame(width: 30, height: 30)
                    .background(Color(hex: 0x10B981).opacity(0.16), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                VStack(alignment: .leading, spacing: 1) {
                    Text(parsed.title)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.fg)
                    Text(parsed.isDailySummary ? "Daily movement" : "Latest activity")
                        .font(.caption2)
                        .foregroundStyle(Color(hex: 0x6EE7B7))
                }
                Spacer()
                if !parsed.dateLabel.isEmpty {
                    Text(parsed.dateLabel)
                        .font(.caption)
                        .foregroundStyle(SubcoreTheme.faint)
                }
            }
            HStack(spacing: 12) {
                ForEach(Array(parsed.stats.enumerated()), id: \.offset) { _, st in
                    workoutStat(st.label, st.value, st.tint)
                }
            }
        }
    }

    private func workoutStat(_ label: String, _ value: String, _ tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label)
                .font(.caption2)
                .foregroundStyle(SubcoreTheme.faint)
            Text(value)
                .font(.caption.weight(.semibold).monospacedDigit())
                .foregroundStyle(tint)
                .lineLimit(1)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private struct ParsedWorkoutData {
        let title: String
        let dateLabel: String
        let isDailySummary: Bool
        let stats: [(label: String, value: String, tint: Color)]
    }

    private func parseWorkout(_ raw: String) -> ParsedWorkoutData {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let colonIdx = trimmed.firstIndex(of: ":") else {
            return ParsedWorkoutData(title: trimmed, dateLabel: "", isDailySummary: false, stats: [])
        }
        let head = String(trimmed[..<colonIdx]).trimmingCharacters(in: .whitespaces)
        let body = String(trimmed[trimmed.index(after: colonIdx)...]).trimmingCharacters(in: .whitespaces)
        let headParts = head.split(separator: " ", maxSplits: 1)

        // Daily summary format: "2026-12-04: Exercise, 2 min (4,241 steps, 678 kcal)"
        if headParts.count == 1 && head.count == 10 && head.contains("-") {
            let dateLabel = RelativeTimeFormatter.string(from: "\(head)T12:00:00Z")
            let label = body.split(whereSeparator: { $0 == "," || $0 == "(" }).first.map { String($0).trimmingCharacters(in: .whitespaces) } ?? "Daily Activity"
            let steps = extractRegexMatch(#"([\d,]+)\s*steps"#, in: body) ?? "--"
            let kcal = extractRegexMatch(#"([\d,]+)\s*kcal"#, in: body).map { "\($0) kcal" } ?? "--"
            let active = extractRegexMatch(#"(\d+\s*(?:min|hr))"#, in: body) ?? "--"
            return ParsedWorkoutData(
                title: label.isEmpty ? "Daily Activity" : label,
                dateLabel: dateLabel.isEmpty ? head : dateLabel,
                isDailySummary: true,
                stats: [
                    ("Active Time", active, SubcoreTheme.fg),
                    ("Steps", steps, Color(hex: 0x38BDF8)),
                    ("Burn", kcal, Color(hex: 0xFBBF24)),
                ]
            )
        }

        let dateRaw = headParts.count == 2 ? String(headParts[0]) : ""
        let title = headParts.count == 2 ? String(headParts[1]) : head
        let dateLabel = dateRaw.isEmpty ? "" : RelativeTimeFormatter.string(from: "\(dateRaw)T12:00:00Z")

        var duration = "--", distance = "--", avgHr = "--", pace = "--"
        for seg in body.split(separator: ",").map({ $0.trimmingCharacters(in: .whitespaces) }) {
            let low = seg.lowercased()
            if (low.contains("km") || low.contains("mi")) && !low.contains("/km") && !low.contains("/mi") {
                distance = seg
            } else if low.contains("pace") {
                pace = seg.replacingOccurrences(of: "pace ", with: "", options: .caseInsensitive)
            } else if low.contains("hr") || low.contains("bpm") {
                avgHr = seg.replacingOccurrences(of: "avg HR ", with: "", options: .caseInsensitive)
            } else if seg.contains(":") || low.contains("min") {
                duration = seg
            }
        }
        return ParsedWorkoutData(
            title: title,
            dateLabel: dateLabel.isEmpty ? dateRaw : dateLabel,
            isDailySummary: false,
            stats: [
                ("Distance", distance, SubcoreTheme.fg),
                ("Duration", duration, SubcoreTheme.fg),
                ("Avg HR", avgHr, Color(hex: 0xFB7185)),
                ("Pace", pace, Color(hex: 0x38BDF8)),
            ]
        )
    }

    private func extractRegexMatch(_ pattern: String, in text: String) -> String? {
        guard let re = try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive]) else { return nil }
        let ns = text as NSString
        guard let m = re.firstMatch(in: text, range: NSRange(location: 0, length: ns.length)),
              m.numberOfRanges >= 2 else { return nil }
        return ns.substring(with: m.range(at: 1))
    }
}

// MARK: - Full Totem Light Control Sheet (Dimming, Warmth, RGB Colors)

private struct TotemLightControlSheet: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss
    let device: TotemDevice

    @State private var isOn: Bool
    @State private var brightness: Double
    @State private var customColor: Color = Color(hex: 0xFFA64D)

    private let colorPresets: [(name: String, hex: String)] = [
        ("Amber", "#FFA64D"),
        ("Sunset", "#FF7640"),
        ("Coral", "#FF605C"),
        ("Rose", "#F472B6"),
        ("Violet", "#8B5CF6"),
        ("Cobalt", "#3B82F6"),
        ("Cyan", "#22D3EE"),
        ("Mint", "#34D399"),
    ]
    private let tempPresets: [(label: String, kelvin: String)] = [
        ("Candle", "2200"),
        ("Warm", "2700"),
        ("Neutral", "3800"),
        ("Daylight", "5000"),
    ]

    init(device: TotemDevice) {
        self.device = device
        _isOn = State(initialValue: device.isOn)
        _brightness = State(initialValue: Double(device.brightnessPct))
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 20) {
                // Power + Brightness
                VStack(alignment: .leading, spacing: 14) {
                    HStack {
                        HStack(spacing: 10) {
                            Image(systemName: isOn ? "lightbulb.fill" : "lightbulb")
                                .font(.title3)
                                .foregroundStyle(isOn ? Color(hex: 0xFBBF24) : SubcoreTheme.secondary)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(device.effectiveName)
                                    .font(.headline)
                                    .foregroundStyle(SubcoreTheme.fg)
                                Text(device.room ?? "Smart Home")
                                    .font(.caption)
                                    .foregroundStyle(SubcoreTheme.secondary)
                            }
                        }
                        Spacer()
                        Toggle("", isOn: $isOn)
                            .labelsHidden()
                            .tint(Color(hex: 0xFBBF24))
                            .onChange(of: isOn) { _, next in
                                UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                                Task {
                                    await hub.triggerTotemAction(action: next ? "on" : "off", target: device.targetName)
                                }
                            }
                    }

                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text("Brightness")
                                .font(.caption.weight(.medium))
                                .foregroundStyle(SubcoreTheme.secondary)
                            Spacer()
                            Text("\(Int(brightness.rounded()))%")
                                .font(.caption.weight(.semibold).monospacedDigit())
                                .foregroundStyle(Color(hex: 0xFBBF24))
                        }
                        Slider(value: $brightness, in: 5...100, step: 1) { editing in
                            if !editing {
                                isOn = true
                                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                Task {
                                    await hub.triggerTotemAction(
                                        action: "set",
                                        target: device.targetName,
                                        setting: "brightness",
                                        value: "\(Int(brightness.rounded()))"
                                    )
                                }
                            }
                        }
                        .tint(Color(hex: 0xFBBF24))
                    }
                }
                .padding(16)
                .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))

                // Color Temperature
                VStack(alignment: .leading, spacing: 10) {
                    Text("Warmth")
                        .font(.caption.weight(.medium))
                        .foregroundStyle(SubcoreTheme.secondary)
                    HStack(spacing: 8) {
                        ForEach(tempPresets, id: \.kelvin) { preset in
                            Button {
                                isOn = true
                                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                Task {
                                    await hub.triggerTotemAction(
                                        action: "set",
                                        target: device.targetName,
                                        setting: "color-temp",
                                        value: preset.kelvin
                                    )
                                }
                            } label: {
                                VStack(spacing: 2) {
                                    Text(preset.label)
                                        .font(.caption.weight(.semibold))
                                        .foregroundStyle(SubcoreTheme.fg)
                                    Text("\(preset.kelvin)K")
                                        .font(.caption2.monospacedDigit())
                                        .foregroundStyle(SubcoreTheme.secondary)
                                }
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 8)
                                .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
                .padding(16)
                .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))

                // Color Swatches + Custom ColorPicker
                VStack(alignment: .leading, spacing: 12) {
                    HStack {
                        Text("Color")
                            .font(.caption.weight(.medium))
                            .foregroundStyle(SubcoreTheme.secondary)
                        Spacer()
                        ColorPicker("Custom", selection: $customColor, supportsOpacity: false)
                            .labelsHidden()
                            .onChange(of: customColor) { _, next in
                                isOn = true
                                let hex = next.toHexString()
                                Task {
                                    await hub.triggerTotemAction(
                                        action: "set",
                                        target: device.targetName,
                                        setting: "color",
                                        value: hex
                                    )
                                }
                            }
                    }

                    HStack(spacing: 10) {
                        ForEach(colorPresets, id: \.hex) { sw in
                            Button {
                                isOn = true
                                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                Task {
                                    await hub.triggerTotemAction(
                                        action: "set",
                                        target: device.targetName,
                                        setting: "color",
                                        value: sw.hex
                                    )
                                }
                            } label: {
                                Circle()
                                    .fill(Color(hexString: sw.hex))
                                    .frame(width: 28, height: 28)
                                    .overlay(Circle().stroke(Color.white.opacity(0.25), lineWidth: 1))
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(sw.name)
                        }
                    }
                }
                .padding(16)
                .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))

                Spacer()
            }
            .padding(16)
            .background(SubcoreTheme.canvas.ignoresSafeArea())
            .navigationTitle(device.effectiveName)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}

// MARK: - Borderless Animated Techno-Sci-Fi Vibe Waveform

private struct VibeWaveformView: View {
    let mode: String

    private var params: (hue: Double, freq: Double, amp: Double) {
        switch mode {
        case "Locked In": return (202, 4.8, 0.78)
        case "Worn Thin": return (36, 2.2, 0.44)
        case "Scattered": return (348, 6.8, 0.84)
        case "Off-Beat": return (266, 3.8, 0.68)
        default: return (188, 3.1, 0.56)
        }
    }

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { timeline in
            let t = timeline.date.timeIntervalSinceReferenceDate
            let p = params
            let hue = ((p.hue + sin(t * 0.35) * 14).truncatingRemainder(dividingBy: 360) + 360).truncatingRemainder(dividingBy: 360) / 360.0

            Canvas { ctx, size in
                let w = size.width
                let h = size.height
                let cy = h * 0.50
                ctx.blendMode = .plusLighter

                let bloomRect = CGRect(x: w * 0.08, y: cy - h * 0.42, width: w * 0.84, height: h * 0.84)
                ctx.fill(
                    Path(ellipseIn: bloomRect),
                    with: .radialGradient(
                        Gradient(colors: [
                            Color(hue: hue, saturation: 0.92, brightness: 0.9, opacity: 0.28),
                            Color(hue: hue, saturation: 0.85, brightness: 0.5, opacity: 0.0),
                        ]),
                        center: CGPoint(x: w * 0.5, y: cy),
                        startRadius: 4,
                        endRadius: w * 0.45
                    )
                )

                for (idx, phase) in [0.0, 1.15, 2.3].enumerated() {
                    var path = Path()
                    let steps = 72
                    for i in 0...steps {
                        let u = Double(i) / Double(steps)
                        let env = pow(sin(u * .pi), 1.4)
                        let y = cy + sin(u * p.freq * 2.1 - t * 1.4 + phase) * (h * 0.28 * p.amp) * env
                        let pt = CGPoint(x: u * w, y: y)
                        if i == 0 { path.move(to: pt) } else { path.addLine(to: pt) }
                    }
                    ctx.stroke(
                        path,
                        with: .color(Color(hue: hue, saturation: 0.92, brightness: idx == 0 ? 0.98 : 0.78, opacity: idx == 0 ? 0.88 : 0.42)),
                        lineWidth: idx == 0 ? 2.2 : 1.3
                    )
                }
            }
        }
    }
}

// MARK: - Dedicated Smart Home Settings Sheet (Rename Lights + Autonomic Habits)

private struct SmartHomeSettingsSheet: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss
    @State private var draftAliases: [String: String] = [:]

    var body: some View {
        let auto = hub.autonomic
        NavigationStack {
            Form {
                Section("Autonomic Room Habits") {
                    Toggle("Enable 0-token reflexes", isOn: Binding(
                        get: { auto?.enabled ?? false },
                        set: { next in Task { await hub.toggleAutonomic(next) } }
                    ))
                    .tint(Color(hex: 0x10B981))
                    if let summary = auto?.lastReflexSummary, !summary.isEmpty {
                        Text(summary)
                            .font(.caption)
                            .foregroundStyle(SubcoreTheme.secondary)
                    }
                }

                Section("Custom Light Names") {
                    if let devices = hub.totem?.devices, !devices.isEmpty {
                        ForEach(devices) { dev in
                            HStack(spacing: 10) {
                                TextField(
                                    dev.name,
                                    text: Binding(
                                        get: { draftAliases[dev.name] ?? dev.effectiveName },
                                        set: { draftAliases[dev.name] = $0 }
                                    )
                                )
                                Button("Save") {
                                    let alias = (draftAliases[dev.name] ?? dev.effectiveName)
                                        .trimmingCharacters(in: .whitespacesAndNewlines)
                                    Task { await hub.renameTotemDevice(deviceName: dev.name, alias: alias) }
                                }
                                .font(.caption.weight(.semibold))
                                .buttonStyle(.bordered)
                            }
                        }
                    } else {
                        Text("No smart lights discovered.")
                            .font(.footnote)
                            .foregroundStyle(SubcoreTheme.secondary)
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(SubcoreTheme.canvas)
            .navigationTitle("Smart Home")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}
