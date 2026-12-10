import SwiftUI

struct VibeView: View {
    @EnvironmentObject var hub: HubClient
    @ObservedObject private var music = MusicController.shared

    private let gridColumns = [
        GridItem(.flexible(), spacing: 12),
        GridItem(.flexible(), spacing: 12),
    ]

    private var agentName: String {
        let n = hub.snapshot?.identity?.name.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return n.isEmpty ? "Mote" : n
    }

    private var agentAvatarURL: URL? {
        guard let avPath = hub.snapshot?.identity?.avatarUrl else { return nil }
        return hub.resolvedAssetURL(avPath)
    }

    private var policy: ModulationPolicy? { hub.snapshot?.policy }
    private var insula: InsulaSnapshot? { hub.snapshot?.insula }
    private var tick: TelemetryTick? { hub.snapshot?.latestTick }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 16) {
                    identityHeroCard

                    LazyVGrid(columns: gridColumns, spacing: 12) {
                        NavigationLink {
                            ScreenTimeDetailView(agentName: agentName)
                        } label: {
                            screenTimeHubTile
                        }
                        .buttonStyle(.plain)

                        NavigationLink {
                            InnerLifeDetailView(agentName: agentName)
                        } label: {
                            innerLifeHubTile
                        }
                        .buttonStyle(.plain)

                        NavigationLink {
                            BlueskyDetailView(agentName: agentName)
                        } label: {
                            blueskyHubTile
                        }
                        .buttonStyle(.plain)

                        NavigationLink {
                            MusicDetailView()
                        } label: {
                            musicHubTile
                        }
                        .buttonStyle(.plain)

                        NavigationLink {
                            ExploreDetailView(agentName: agentName)
                        } label: {
                            exploreHubTile
                        }
                        .buttonStyle(.plain)

                        NavigationLink {
                            HomeAndVibeDetailView()
                        } label: {
                            homeAndVibeHubTile
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(16)
            }
            .background(SubcoreTheme.canvas.ignoresSafeArea())
            .navigationTitle(agentName)
            .navigationBarTitleDisplayMode(.large)
            .task {
                await hub.refreshWorldSenses()
                await hub.refreshTotem()
            }
            .refreshable {
                await hub.refreshSnapshot()
                await hub.refreshWorldSenses()
                await hub.refreshTotem()
            }
        }
    }

    // MARK: - Top Identity & State Banner

    private var identityHeroCard: some View {
        let mode = policy?.mode ?? "Clear"
        let modeColor = SubcoreTheme.vibeColor(for: mode)
        let energyPct = Int(((insula?.energy ?? 0.78) * 100).rounded())
        let energyState = (insula?.energyState ?? "charged").capitalized
        let energyColor: Color = energyPct <= 25 ? Color(hex: 0xFB7185) : Color(hex: 0x10B981)

        return VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                AgentAvatarView(
                    url: agentAvatarURL,
                    fallbackTint: modeColor,
                    size: 46
                )

                VStack(alignment: .leading, spacing: 3) {
                    Text(agentName)
                        .font(.headline.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.fg)

                    if let tagline = hub.snapshot?.identity?.tagline, !tagline.isEmpty {
                        Text(tagline)
                            .font(.caption)
                            .foregroundStyle(SubcoreTheme.secondary)
                            .lineLimit(1)
                    } else {
                        Text(hub.isConnected ? "Connected to Mac Hub" : "Offline")
                            .font(.caption)
                            .foregroundStyle(SubcoreTheme.secondary)
                    }
                }

                Spacer()

                VStack(alignment: .trailing, spacing: 4) {
                    HStack(spacing: 5) {
                        Circle()
                            .fill(energyColor)
                            .frame(width: 7, height: 7)
                        Text("\(energyPct)%")
                            .font(.subheadline.weight(.semibold).monospacedDigit())
                            .foregroundStyle(SubcoreTheme.fg)
                    }
                    Text(energyState)
                        .font(.caption2)
                        .foregroundStyle(SubcoreTheme.secondary)
                }
            }

            if let texture = insula?.feltTexture, !texture.isEmpty {
                Text(texture)
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
                    .lineLimit(2)
            }

            HStack(spacing: 8) {
                statusPill(
                    icon: "waveform.path.ecg",
                    text: mode,
                    tint: modeColor
                )

                if let hr = tick?.hrBpm {
                    statusPill(
                        icon: "heart.fill",
                        text: "\(Int(hr.rounded())) bpm",
                        tint: Color(hex: 0xFB7185)
                    )
                }

                if music.isPlaying, let title = music.currentTitle {
                    statusPill(
                        icon: "music.note",
                        text: title,
                        tint: Color(hex: 0xFA2D48)
                    )
                }
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 20, style: .continuous)
                .stroke(SubcoreTheme.hairline, lineWidth: 1)
        )
    }

    private func statusPill(icon: String, text: String, tint: Color) -> some View {
        HStack(spacing: 5) {
            Image(systemName: icon)
                .font(.system(size: 10.5, weight: .semibold))
                .foregroundStyle(tint)
            Text(text)
                .font(.caption.weight(.medium))
                .foregroundStyle(SubcoreTheme.fg)
                .lineLimit(1)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
        .background(SubcoreTheme.elevated, in: Capsule())
        .overlay(Capsule().stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    // MARK: - 6 Organized Hub Summary Tiles

    private var screenTimeHubTile: some View {
        let st = hub.screenTime
        let total = formatScreenMinutes(st?.totalActiveMinutes ?? 0)
        let topCat = st?.topCategory ?? "Last 24h"
        let cats = st?.categories ?? []

        return hubTileShell(
            title: "Screen Time",
            icon: "clock.fill",
            tint: Color(hex: 0x38BDF8)
        ) {
            Text(st == nil ? "--" : total)
                .font(.title3.weight(.bold).monospacedDigit())
                .foregroundStyle(SubcoreTheme.fg)

            GeometryReader { geo in
                HStack(spacing: 1.5) {
                    if cats.isEmpty {
                        Capsule().fill(Color.white.opacity(0.08))
                    } else {
                        ForEach(cats.filter { $0.sharePct > 1.0 }) { cat in
                            RoundedRectangle(cornerRadius: 2.5, style: .continuous)
                                .fill(Color(hexString: cat.color))
                                .frame(width: max(3, geo.size.width * CGFloat(cat.sharePct / 100.0) - 1.5))
                        }
                    }
                }
            }
            .frame(height: 6)
            .clipShape(Capsule())

            Text(topCat)
                .font(.caption)
                .foregroundStyle(SubcoreTheme.secondary)
                .lineLimit(1)
        }
    }

    private var innerLifeHubTile: some View {
        let thoughts = hub.snapshot?.monologue?.recentEntries.count ?? 0
        let obsessions = (hub.snapshot?.dmn?.activeThreads.count ?? 0)
        let dominant = topDriveSummary

        return hubTileShell(
            title: "Inner Life",
            icon: "brain.head.profile",
            tint: Color(hex: 0xA78BFA)
        ) {
            Text(dominant.value)
                .font(.title3.weight(.bold).monospacedDigit())
                .foregroundStyle(SubcoreTheme.fg)
            Text(dominant.label)
                .font(.caption.weight(.medium))
                .foregroundStyle(Color(hex: 0xC4B5FD))
                .lineLimit(1)
            Text("\(thoughts) thoughts · \(obsessions) active")
                .font(.caption)
                .foregroundStyle(SubcoreTheme.secondary)
                .lineLimit(1)
        }
    }

    private var blueskyHubTile: some View {
        let b = hub.bluesky
        let handle = b?.handle.map { "@\($0)" } ?? "Bluesky"
        let activity = (b?.postsTotal ?? 0) + (b?.repliesTotal ?? 0)
        let likes = b?.likesGivenTotal ?? 0

        return hubTileShell(
            title: "Bluesky",
            icon: "at",
            tint: Color(hex: 0x0085FF)
        ) {
            Text(handle)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(SubcoreTheme.fg)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
            Text("\(activity) posts & replies")
                .font(.caption)
                .foregroundStyle(SubcoreTheme.secondary)
                .lineLimit(1)
            Text("\(likes) likes · \(b?.followsTotal ?? 0) following")
                .font(.caption)
                .foregroundStyle(SubcoreTheme.faint)
                .lineLimit(1)
        }
    }

    private var musicHubTile: some View {
        let pl = hub.snapshot?.playlist
        let count = pl?.tracks.count ?? 0
        let title = pl?.name ?? "Rotation"

        return hubTileShell(
            title: "Music",
            icon: "music.note.list",
            tint: Color(hex: 0xFA2D48)
        ) {
            Text("\(count) tracks")
                .font(.title3.weight(.bold).monospacedDigit())
                .foregroundStyle(SubcoreTheme.fg)
            Text(title)
                .font(.caption.weight(.medium))
                .foregroundStyle(SubcoreTheme.secondary)
                .lineLimit(1)
            Text(music.isPlaying ? (music.currentTitle ?? "Playing") : music.auxMode.label)
                .font(.caption)
                .foregroundStyle(music.isPlaying ? Color(hex: 0xFB7185) : SubcoreTheme.faint)
                .lineLimit(1)
        }
    }

    private var exploreHubTile: some View {
        let finds = hub.snapshot?.curiosity?.recentExperiences.count ?? 0
        let toys = (hub.snapshot?.curiosity?.sandboxArtifacts ?? []).filter(\.isPlayable).count

        return hubTileShell(
            title: "Explore",
            icon: "sparkles",
            tint: Color(hex: 0x10B981)
        ) {
            Text("\(finds) finds")
                .font(.title3.weight(.bold).monospacedDigit())
                .foregroundStyle(SubcoreTheme.fg)
            Text("\(toys) playable toys")
                .font(.caption.weight(.medium))
                .foregroundStyle(Color(hex: 0x6EE7B7))
                .lineLimit(1)
            Text("Art, essays & sandbox")
                .font(.caption)
                .foregroundStyle(SubcoreTheme.secondary)
                .lineLimit(1)
        }
    }

    private var homeAndVibeHubTile: some View {
        let lightsOn = (hub.totem?.devices ?? []).filter(\.isOn).count
        let totalLights = hub.totem?.deviceCount ?? 0
        let mode = policy?.mode ?? "Clear"

        return hubTileShell(
            title: "Home & Vibe",
            icon: "house.fill",
            tint: Color(hex: 0xF59E0B)
        ) {
            Text(totalLights > 0 ? "\(lightsOn)/\(totalLights) lights" : mode)
                .font(.title3.weight(.bold).monospacedDigit())
                .foregroundStyle(SubcoreTheme.fg)
            Text(mode)
                .font(.caption.weight(.medium))
                .foregroundStyle(SubcoreTheme.vibeColor(for: mode))
                .lineLimit(1)
            Text(tick?.hrvMs.map { "HRV \(Int($0.rounded())) ms" } ?? "Room & biometrics")
                .font(.caption)
                .foregroundStyle(SubcoreTheme.secondary)
                .lineLimit(1)
        }
    }

    private var topDriveSummary: (label: String, value: String) {
        guard let ins = insula else { return ("Energy", "--") }
        let drives: [(String, Double)] = [
            ("Creative itch", ins.creativeItch),
            ("Curiosity", ins.curiosityDebt),
            ("Boredom", ins.boredom),
            ("Comfort", ins.comfortWarmth ?? 0.55),
        ]
        let top = drives.max(by: { $0.1 < $1.1 }) ?? ("Energy", ins.energy ?? 0.78)
        return (top.0, "\(Int((top.1 * 100).rounded()))%")
    }

    private func hubTileShell<Content: View>(
        title: String,
        icon: String,
        tint: Color,
        @ViewBuilder content: () -> Content
    ) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                ZStack {
                    RoundedRectangle(cornerRadius: 9, style: .continuous)
                        .fill(tint.opacity(0.16))
                        .frame(width: 30, height: 30)
                    Image(systemName: icon)
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(tint)
                }
                Spacer()
                Image(systemName: "chevron.right")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(SubcoreTheme.faint)
            }

            Text(title)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(SubcoreTheme.fg)

            VStack(alignment: .leading, spacing: 3) {
                content()
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(14)
        .frame(maxWidth: .infinity, minHeight: 138, alignment: .topLeading)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .stroke(SubcoreTheme.hairline, lineWidth: 1)
        )
    }
}

// MARK: - Shared Helpers

func formatScreenMinutes(_ minutes: Double) -> String {
    if minutes >= 60 {
        let h = Int(minutes) / 60
        let m = Int(minutes.rounded()) % 60
        return "\(h)h \(m)m"
    } else if minutes >= 1 {
        return String(format: "%.1fm", minutes)
    } else {
        return "\(Int((minutes * 60).rounded()))s"
    }
}

// MARK: - Detail View 1: Screen Time

struct ScreenTimeDetailView: View {
    @EnvironmentObject var hub: HubClient
    let agentName: String

    var body: some View {
        let st = hub.screenTime
        let totalMin = st?.totalActiveMinutes ?? 0
        let totalActions = st?.totalActions ?? 0
        let categories = st?.categories ?? []
        let hourly = st?.hourly ?? []
        let recent = st?.recentActivity ?? []
        let colorMap = Dictionary(uniqueKeysWithValues: categories.map { ($0.id, Color(hexString: $0.color)) })

        ScrollView {
            VStack(spacing: 16) {
                // Summary + 24h Chart Card
                VStack(alignment: .leading, spacing: 14) {
                    HStack(alignment: .firstTextBaseline) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Last 24 hours")
                                .font(.caption)
                                .foregroundStyle(SubcoreTheme.secondary)
                            Text(formatScreenMinutes(totalMin))
                                .font(.largeTitle.weight(.bold).monospacedDigit())
                                .foregroundStyle(SubcoreTheme.fg)
                        }
                        Spacer()
                        VStack(alignment: .trailing, spacing: 4) {
                            Text("\(totalActions) actions")
                                .font(.subheadline.weight(.medium).monospacedDigit())
                                .foregroundStyle(SubcoreTheme.secondary)
                            if let top = st?.topCategory, !top.isEmpty, top != "Quiet" {
                                Text(top)
                                    .font(.caption.weight(.medium))
                                    .foregroundStyle(Color(hex: 0x38BDF8))
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 3)
                                    .background(Color(hex: 0x38BDF8).opacity(0.14), in: Capsule())
                            }
                        }
                    }

                    // Stacked multi-color category bar
                    GeometryReader { geo in
                        HStack(spacing: 2) {
                            if categories.isEmpty {
                                Capsule().fill(Color.white.opacity(0.08))
                            } else {
                                ForEach(categories.filter { $0.sharePct > 0.5 }) { cat in
                                    RoundedRectangle(cornerRadius: 3, style: .continuous)
                                        .fill(Color(hexString: cat.color))
                                        .frame(width: max(4, geo.size.width * CGFloat(cat.sharePct / 100.0) - 2))
                                }
                            }
                        }
                    }
                    .frame(height: 10)
                    .clipShape(Capsule())

                    // 24-hour vertical activity chart
                    if !hourly.isEmpty {
                        let maxM = max(0.25, hourly.map(\.minutes).max() ?? 0.25)
                        VStack(spacing: 6) {
                            HStack(alignment: .bottom, spacing: 3) {
                                ForEach(hourly) { bucket in
                                    let hFrac = bucket.minutes > 0 ? max(0.10, bucket.minutes / maxM) : 0.05
                                    let tint = bucket.minutes > 0
                                        ? (colorMap[bucket.topCategory] ?? Color(hex: 0x38BDF8))
                                        : Color.white.opacity(0.08)
                                    RoundedRectangle(cornerRadius: 2.5, style: .continuous)
                                        .fill(tint)
                                        .frame(maxWidth: .infinity)
                                        .frame(height: CGFloat(hFrac) * 86)
                                }
                            }
                            .frame(height: 90, alignment: .bottom)

                            HStack {
                                Text("12a")
                                Spacer()
                                Text("6a")
                                Spacer()
                                Text("12p")
                                Spacer()
                                Text("6p")
                                Spacer()
                                Text("11p")
                            }
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle(SubcoreTheme.faint)
                        }
                        .padding(.top, 4)
                    }
                }
                .padding(16)
                .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))

                // Categories Breakdown
                VStack(alignment: .leading, spacing: 12) {
                    Text("Categories")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.fg)

                    if categories.isEmpty {
                        Text("Quiet over the last 24 hours.")
                            .font(.footnote)
                            .foregroundStyle(SubcoreTheme.secondary)
                    } else {
                        ForEach(categories) { cat in
                            VStack(spacing: 6) {
                                HStack(spacing: 10) {
                                    Circle()
                                        .fill(Color(hexString: cat.color))
                                        .frame(width: 9, height: 9)
                                    Text(cat.label)
                                        .font(.subheadline.weight(.medium))
                                        .foregroundStyle(SubcoreTheme.fg)
                                    Spacer()
                                    Text("\(formatScreenMinutes(cat.minutes)) · \(cat.actions)")
                                        .font(.caption.monospacedDigit())
                                        .foregroundStyle(SubcoreTheme.secondary)
                                }
                                GeometryReader { geo in
                                    ZStack(alignment: .leading) {
                                        Capsule().fill(Color.white.opacity(0.06))
                                        Capsule()
                                            .fill(Color(hexString: cat.color))
                                            .frame(width: max(6, geo.size.width * CGFloat(cat.sharePct / 100.0)))
                                    }
                                }
                                .frame(height: 5)
                            }
                        }
                    }
                }
                .padding(16)
                .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))

                // Recent Activity Feed
                if !recent.isEmpty {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("Recent activity")
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(SubcoreTheme.fg)

                        ForEach(recent) { item in
                            HStack(alignment: .top, spacing: 10) {
                                Circle()
                                    .fill(colorMap[item.category] ?? Color(hex: 0x38BDF8))
                                    .frame(width: 7, height: 7)
                                    .padding(.top, 5)
                                Text(item.label)
                                    .font(.footnote)
                                    .foregroundStyle(SubcoreTheme.fg)
                                    .lineLimit(2)
                                Spacer(minLength: 4)
                            }
                            .padding(.vertical, 3)
                        }
                    }
                    .padding(16)
                    .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
                }
            }
            .padding(16)
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .navigationTitle("Screen Time")
        .navigationBarTitleDisplayMode(.inline)
        .task { await hub.refreshWorldSenses() }
        .refreshable { await hub.refreshWorldSenses() }
    }
}

// MARK: - Detail View 2: Inner Life (Drives, DMN, Monologue & Brain)

struct InnerLifeDetailView: View {
    @EnvironmentObject var hub: HubClient
    let agentName: String

    private var insula: InsulaSnapshot? { hub.snapshot?.insula }
    private var dmn: DmnSnapshot? { hub.snapshot?.dmn }
    private var memoryVitality: MemoryVitalitySnapshot? { hub.snapshot?.memoryVitality }
    private var workingMemory: WorkingMemorySnapshot? { hub.snapshot?.workingMemory }
    private var associative: AssociativeSnapshot? { hub.snapshot?.associative }
    private var monologue: MonologueSnapshot? { hub.snapshot?.monologue }

    var body: some View {
        ScrollView {
            VStack(spacing: 16) {
                drivesCard
                monologueCard
                dmnAndMemoryCard
                neuralPulseCard
            }
            .padding(16)
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .navigationTitle("Inner Life")
        .navigationBarTitleDisplayMode(.inline)
        .refreshable { await hub.refreshSnapshot() }
    }

    private var drivesCard: some View {
        let ins = insula
        let energyPct = Int(((ins?.energy ?? 0.78) * 100).rounded())
        let comfortPct = Int(((ins?.comfortWarmth ?? 0.55) * 100).rounded())
        let boredomPct = Int(((ins?.boredom ?? 0.34) * 100).rounded())
        let itchPct = Int(((ins?.creativeItch ?? 0.38) * 100).rounded())
        let debtPct = Int(((ins?.curiosityDebt ?? 0.42) * 100).rounded())
        let satPct = Int(((ins?.socialSaturation ?? 0.30) * 100).rounded())
        let staminaVal = ins?.stamina ?? 1.0

        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Energy & drives")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                Text(String(format: "%.2f× stamina", staminaVal))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(SubcoreTheme.secondary)
            }

            if let texture = ins?.feltTexture, !texture.isEmpty {
                Text(texture)
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            }

            VStack(spacing: 9) {
                driveMeterRow(
                    label: "Energy · \((ins?.energyState ?? "charged").capitalized)",
                    pct: energyPct,
                    color: energyPct <= 25 ? Color(hex: 0xFB7185) : Color(hex: 0x10B981)
                )
                driveMeterRow(label: "Comfort warmth", pct: comfortPct, color: Color(hex: 0xF59E0B))
                driveMeterRow(label: "Boredom", pct: boredomPct, color: boredomPct >= 70 ? Color(hex: 0xF97316) : Color(hex: 0xFBBF24))
                driveMeterRow(label: "Creative itch", pct: itchPct, color: Color(hex: 0x38BDF8))
                driveMeterRow(label: "Curiosity debt", pct: debtPct, color: Color(hex: 0xA78BFA))
                driveMeterRow(label: "Social saturation", pct: satPct, color: Color(hex: 0x34D399))
            }

            if let muscles = ins?.muscleStrengths, !muscles.isEmpty {
                let orderedKeys = ["studio", "curiosity", "social", "reflection", "comfort"]
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(orderedKeys, id: \.self) { key in
                            if let val = muscles[key] {
                                Text(String(format: "%@ %.2f×", key.capitalized, val))
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(val >= 1.1 ? Color(hex: 0x6EE7B7) : (val < 0.9 ? Color(hex: 0xFCD34D) : SubcoreTheme.secondary))
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 5)
                                    .background(SubcoreTheme.elevated, in: Capsule())
                            }
                        }
                    }
                }
                .padding(.top, 2)
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var monologueCard: some View {
        let entries = monologue?.recentEntries ?? []

        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Private thoughts")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    Task { await hub.triggerMonologueThink() }
                } label: {
                    Text(hub.isExploring ? "Thinking…" : "Think")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color(hex: 0x5EEAD4))
                        .padding(.horizontal, 11)
                        .padding(.vertical, 5)
                        .background(Color(hex: 0x14B8A6).opacity(0.16), in: Capsule())
                }
                .disabled(hub.isExploring)
            }

            if entries.isEmpty {
                Text("Quiet private pocket — tap Think to peek into local inner thoughts.")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            } else {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(entries.prefix(6), id: \.stableId) { entry in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Text(entry.actedOn ? "Acted · \(entry.impulseAction ?? "yes")" : (entry.impulseAction.map { "Held · \($0)" } ?? entry.kind.capitalized))
                                    .font(.caption2.weight(.semibold))
                                    .foregroundStyle(entry.actedOn ? Color(hex: 0x34D399) : Color(hex: 0x5EEAD4))
                                Spacer()
                                Text(entry.driveContext)
                                    .font(.caption2)
                                    .foregroundStyle(SubcoreTheme.faint)
                                    .lineLimit(1)
                            }
                            Text(entry.content)
                                .font(.footnote)
                                .italic()
                                .foregroundStyle(SubcoreTheme.fg.opacity(0.92))
                        }
                        .padding(11)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    }
                }
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var dmnAndMemoryCard: some View {
        let threads = (dmn?.activeThreads ?? []) + (dmn?.evolvedThreads ?? [])

        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Obsessions & memory")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    Task { await hub.triggerDmnWander() }
                } label: {
                    Text(hub.isExploring ? "…" : "Drift")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color(hex: 0xC4B5FD))
                        .padding(.horizontal, 11)
                        .padding(.vertical, 5)
                        .background(Color(hex: 0x8B5CF6).opacity(0.16), in: Capsule())
                }
                .disabled(hub.isExploring)
            }

            if let mv = memoryVitality, mv.totalTraces > 0 {
                HStack(spacing: 10) {
                    Text("\(mv.vividCount) vivid · \(mv.blurredCount) fading · \(mv.fadedCount) forgotten")
                        .font(.caption)
                        .foregroundStyle(SubcoreTheme.secondary)
                    Spacer()
                    if mv.reconsolidationsTotal > 0 {
                        Text("\(mv.reconsolidationsTotal) recalled")
                            .font(.caption)
                            .foregroundStyle(SubcoreTheme.faint)
                    }
                }
            }

            if threads.isEmpty {
                Text("No active long-arc threads yet.")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            } else {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(threads.prefix(4)) { thread in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Text(thread.slug.replacingOccurrences(of: "-", with: " ").capitalized)
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(SubcoreTheme.fg)
                                Spacer()
                                Text(thread.status == "evolved" ? "Changed mind" : "\(Int((thread.conviction * 100).rounded()))%")
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(thread.status == "evolved" ? Color(hex: 0xC4B5FD) : SubcoreTheme.faint)
                            }
                            Text(thread.thesis)
                                .font(.caption)
                                .foregroundStyle(SubcoreTheme.secondary)
                        }
                        .padding(11)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    }
                }
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var neuralPulseCard: some View {
        let activeOrgans = Set(hub.recentActivations.prefix(6).map(\.organ))
        let organs: [(String, String, Color)] = [
            ("thalamus", "Thalamus", Color(hex: 0x60A5FA)),
            ("voiceprint", "Voiceprint", Color(hex: 0x38BDF8)),
            ("insula", "Insula", Color(hex: 0xF59E0B)),
            ("working_memory", "Working mem", Color(hex: 0x34D399)),
            ("associative", "Associative", Color(hex: 0xA78BFA)),
            ("amygdala", "Amygdala", Color(hex: 0xF472B6)),
            ("dmn", "DMN", Color(hex: 0x818CF8)),
            ("monologue", "Inner", Color(hex: 0x2DD4BF)),
            ("cortex", "Cortex", Color(hex: 0x3B76FF)),
        ]

        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Brain activity")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                Text("\(associative?.totalEngrams ?? 0) engrams · \(associative?.knownSpeakers.count ?? 0) voices")
                    .font(.caption2)
                    .foregroundStyle(SubcoreTheme.faint)
            }

            LazyVGrid(columns: [GridItem(.adaptive(minimum: 92), spacing: 6)], spacing: 6) {
                ForEach(organs, id: \.0) { key, title, tint in
                    let hot = activeOrgans.contains(key)
                    HStack(spacing: 6) {
                        Circle()
                            .fill(hot ? tint : tint.opacity(0.28))
                            .frame(width: 7, height: 7)
                            .shadow(color: hot ? tint.opacity(0.85) : .clear, radius: 4)
                        Text(title)
                            .font(.caption.weight(hot ? .semibold : .regular))
                            .foregroundStyle(hot ? SubcoreTheme.fg : SubcoreTheme.secondary)
                            .lineLimit(1)
                    }
                    .padding(.horizontal, 9)
                    .padding(.vertical, 6)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(
                        hot ? tint.opacity(0.14) : SubcoreTheme.elevated,
                        in: RoundedRectangle(cornerRadius: 10, style: .continuous)
                    )
                }
            }

            if let latest = hub.recentActivations.first {
                Text("\(latest.label) — \(latest.detail)")
                    .font(.caption)
                    .foregroundStyle(SubcoreTheme.secondary)
                    .lineLimit(2)
            } else if let topic = workingMemory?.activeTopic, !topic.isEmpty {
                Text("Active thread: \(topic)")
                    .font(.caption)
                    .foregroundStyle(SubcoreTheme.secondary)
                    .lineLimit(1)
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private func driveMeterRow(label: String, pct: Int, color: Color) -> some View {
        VStack(spacing: 4) {
            HStack {
                Text(label)
                    .font(.caption.weight(.medium))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                Text("\(pct)%")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(SubcoreTheme.secondary)
            }
            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    Capsule().fill(Color.white.opacity(0.06))
                    Capsule()
                        .fill(color)
                        .frame(width: max(4, geo.size.width * CGFloat(pct) / 100.0))
                }
            }
            .frame(height: 5)
        }
    }
}
