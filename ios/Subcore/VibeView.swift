import SwiftUI

struct VibeView: View {
    @EnvironmentObject var hub: HubClient
    @ObservedObject private var music = MusicController.shared
    @State private var showStoryViewer = false
    var onOpenChat: () -> Void = {}
    var onOpenSettings: () -> Void = {}

    private let gridColumns = [
        GridItem(.flexible(), spacing: 12),
        GridItem(.flexible(), spacing: 12),
    ]

    private var agentName: String {
        let n = hub.snapshot?.identity?.name.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return n.isEmpty ? "Subcore" : n
    }

    private var agentAvatarURL: URL? {
        guard let avPath = hub.snapshot?.identity?.avatarUrl else { return nil }
        return hub.resolvedAssetURL(avPath)
    }

    private var policy: ModulationPolicy? { hub.snapshot?.policy }
    private var insula: InsulaSnapshot? { hub.snapshot?.insula }
    private var tick: TelemetryTick? { hub.snapshot?.latestTick }

    var body: some View {
        ZStack(alignment: .bottomTrailing) {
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

                        NavigationLink {
                            OrganismLiveView()
                        } label: {
                            organismHubTile
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.top, 16)
                .padding(.bottom, 92)
            }
            .background(SubcoreTheme.canvas.ignoresSafeArea())

            floatingChatButton
                .padding(.trailing, 20)
                .padding(.bottom, 16)
        }
        .navigationTitle(agentName)
        .navigationBarTitleDisplayMode(.large)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    onOpenSettings()
                } label: {
                    Image(systemName: "gearshape")
                        .font(.system(size: 16, weight: .medium))
                        .foregroundStyle(SubcoreTheme.fg)
                }
                .accessibilityLabel("Settings")
            }
        }
        .task {
            await hub.refreshWorldSenses()
            await hub.refreshTotem()
        }
        .refreshable {
            await hub.refreshSnapshot()
            await hub.refreshWorldSenses()
            await hub.refreshTotem()
        }
        .fullScreenCover(isPresented: $showStoryViewer) {
            StoryViewerSheet(
                agentName: agentName,
                agentAvatarURL: agentAvatarURL,
                onOpenChatAfterReply: {
                    showStoryViewer = false
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
                        onOpenChat()
                    }
                }
            )
            .environmentObject(hub)
        }
    }

    private var floatingChatButton: some View {
        let vibeTint = SubcoreTheme.vibeColor(for: policy?.mode ?? "Clear")
        let accent = hub.agentBubbleColor
        let activePulse = (hub.snapshot?.chatInFlight == true) || (hub.snapshot?.studio?.active == true)
        return Button {
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            onOpenChat()
        } label: {
            TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { timeline in
                let t = timeline.date.timeIntervalSinceReferenceDate
                let spinDeg = (t * (activePulse ? 68 : 22)).truncatingRemainder(dividingBy: 360)
                let breathe = 0.5 + 0.5 * sin(t * (activePulse ? 4.2 : 1.8))

                ZStack {
                    // Ambient outer spectral halo
                    Circle()
                        .fill(
                            RadialGradient(
                                colors: [
                                    vibeTint.opacity(0.24 + breathe * 0.14),
                                    accent.opacity(0.10),
                                    .clear
                                ],
                                center: .center,
                                startRadius: 16,
                                endRadius: 38
                            )
                        )
                        .frame(width: 74, height: 74)

                    // Frosted obsidian glass vessel
                    Circle()
                        .fill(
                            LinearGradient(
                                colors: [Color(hex: 0x171824), Color(hex: 0x0B0C12)],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            )
                        )
                        .frame(width: 58, height: 58)
                        .shadow(color: .black.opacity(0.60), radius: 14, y: 7)

                    // Subtle inner plasma wash
                    Circle()
                        .fill(
                            RadialGradient(
                                colors: [
                                    vibeTint.opacity(0.22 + breathe * 0.12),
                                    accent.opacity(0.08),
                                    .clear
                                ],
                                center: UnitPoint(x: 0.35, y: 0.28),
                                startRadius: 2,
                                endRadius: 30
                            )
                        )
                        .frame(width: 56, height: 56)

                    // Orbiting prismatic chromatic rim
                    Circle()
                        .strokeBorder(
                            AngularGradient(
                                colors: [
                                    vibeTint.opacity(0.85),
                                    accent.opacity(0.45),
                                    Color.white.opacity(0.14),
                                    Color(hex: 0x38BDF8).opacity(0.55),
                                    vibeTint.opacity(0.85)
                                ],
                                center: .center,
                                angle: .degrees(spinDeg)
                            ),
                            lineWidth: activePulse ? 1.8 : 1.25
                        )
                        .frame(width: 58, height: 58)

                    // Bespoke Subcore signal-bubble glyph (sleek asymmetric vessel + 3 live harmonic waveform bars)
                    Canvas { ctx, size in
                        let w = size.width
                        let h = size.height
                        var bubble = Path()
                        bubble.move(to: CGPoint(x: w * 0.26, y: h * 0.22))
                        bubble.addLine(to: CGPoint(x: w * 0.74, y: h * 0.22))
                        bubble.addQuadCurve(to: CGPoint(x: w * 0.88, y: h * 0.36), control: CGPoint(x: w * 0.88, y: h * 0.22))
                        bubble.addLine(to: CGPoint(x: w * 0.88, y: h * 0.58))
                        bubble.addQuadCurve(to: CGPoint(x: w * 0.74, y: h * 0.72), control: CGPoint(x: w * 0.88, y: h * 0.72))
                        bubble.addLine(to: CGPoint(x: w * 0.42, y: h * 0.72))
                        bubble.addLine(to: CGPoint(x: w * 0.20, y: h * 0.86))
                        bubble.addLine(to: CGPoint(x: w * 0.24, y: h * 0.70))
                        bubble.addQuadCurve(to: CGPoint(x: w * 0.12, y: h * 0.56), control: CGPoint(x: w * 0.12, y: h * 0.68))
                        bubble.addLine(to: CGPoint(x: w * 0.12, y: h * 0.36))
                        bubble.addQuadCurve(to: CGPoint(x: w * 0.26, y: h * 0.22), control: CGPoint(x: w * 0.12, y: h * 0.22))
                        bubble.closeSubpath()

                        ctx.fill(bubble, with: .color(Color.white.opacity(0.08)))
                        ctx.stroke(
                            bubble,
                            with: .linearGradient(
                                Gradient(colors: [Color.white.opacity(0.95), vibeTint.opacity(0.85)]),
                                startPoint: CGPoint(x: w * 0.15, y: h * 0.2),
                                endPoint: CGPoint(x: w * 0.85, y: h * 0.85)
                            ),
                            style: StrokeStyle(lineWidth: 1.65, lineCap: .round, lineJoin: .round)
                        )

                        // Three animated harmonic voice/signal bars inside the vessel
                        let xs: [CGFloat] = [0.37, 0.50, 0.63]
                        let phases: [Double] = [0.0, 1.4, 2.7]
                        let baseHeights: [CGFloat] = [0.14, 0.24, 0.16]
                        for i in 0..<3 {
                            let wave = activePulse
                                ? 0.65 + 0.55 * sin(t * 5.2 + phases[i])
                                : 0.82 + 0.22 * sin(t * 2.1 + phases[i])
                            let barH = h * baseHeights[i] * CGFloat(wave)
                            let cy = h * 0.47
                            let rect = CGRect(
                                x: w * xs[i] - 1.35,
                                y: cy - barH / 2,
                                width: 2.7,
                                height: barH
                            )
                            let barPath = Path(roundedRect: rect, cornerRadius: 1.35)
                            ctx.fill(
                                barPath,
                                with: .color(i == 1 ? vibeTint : Color.white.opacity(0.92))
                            )
                        }
                    }
                    .frame(width: 28, height: 28)

                    if activePulse {
                        Circle()
                            .fill(Color(hex: 0x34D399))
                            .frame(width: 10, height: 10)
                            .overlay(Circle().stroke(Color(hex: 0x0B0C12), lineWidth: 2))
                            .shadow(color: Color(hex: 0x34D399).opacity(0.8), radius: 4)
                            .offset(x: 20, y: -20)
                    }
                }
                .frame(width: 62, height: 62)
            }
        }
        .buttonStyle(FloatingOrbPressStyle())
        .accessibilityLabel("Chat with \(agentName)")
    }

    // MARK: - Top Identity & State Banner

    private var identityHeroCard: some View {
        let mode = policy?.mode ?? "Clear"
        let modeColor = SubcoreTheme.vibeColor(for: mode)
        let energyPct = Int(((insula?.energy ?? 0.78) * 100).rounded())
        let energyState = (insula?.energyState ?? "charged").capitalized
        let energyColor: Color = energyPct <= 25 ? Color(hex: 0xFB7185) : Color(hex: 0x10B981)
        let activeStories = hub.snapshot?.stories?.activeStories ?? []
        let unseenStories = hub.snapshot?.stories?.unseenCount ?? 0

        return VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                Button {
                    if !activeStories.isEmpty {
                        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                        showStoryViewer = true
                    }
                } label: {
                    ZStack {
                        if !activeStories.isEmpty {
                            Circle()
                                .strokeBorder(
                                    unseenStories > 0
                                        ? AngularGradient(
                                            colors: [
                                                Color(hex: 0x38BDF8),
                                                Color(hex: 0xA78BFA),
                                                Color(hex: 0xF472B6),
                                                Color(hex: 0xF59E0B),
                                                Color(hex: 0x38BDF8)
                                            ],
                                            center: .center
                                        )
                                        : AngularGradient(
                                            colors: [Color.white.opacity(0.28), Color.white.opacity(0.18)],
                                            center: .center
                                        ),
                                    lineWidth: unseenStories > 0 ? 2.5 : 1.6
                                )
                                .frame(width: 55, height: 55)
                                .shadow(color: unseenStories > 0 ? Color(hex: 0xA78BFA).opacity(0.45) : .clear, radius: 8)
                        }
                        AgentAvatarView(
                            url: agentAvatarURL,
                            fallbackTint: modeColor,
                            size: 46
                        )
                    }
                    .frame(width: 56, height: 56)
                }
                .buttonStyle(.plain)
                .disabled(activeStories.isEmpty)
                .accessibilityLabel(activeStories.isEmpty ? agentName : "View \(agentName)'s Story (\(unseenStories) new)")

                VStack(alignment: .leading, spacing: 3) {
                    Text(agentName)
                        .font(.headline.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.fg)

                    if unseenStories > 0 {
                        Button {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            showStoryViewer = true
                        } label: {
                            Text(unseenStories == 1 ? "New story — tap to view" : "\(unseenStories) new stories — tap to view")
                                .font(.caption.weight(.medium))
                                .foregroundStyle(Color(hex: 0xC4B5FD))
                        }
                        .buttonStyle(.plain)
                    } else if !activeStories.isEmpty {
                        Button {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            showStoryViewer = true
                        } label: {
                            Text("\(activeStories.count) in story")
                                .font(.caption)
                                .foregroundStyle(SubcoreTheme.secondary)
                        }
                        .buttonStyle(.plain)
                    } else if let tagline = hub.snapshot?.identity?.tagline, !tagline.isEmpty {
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

                HStack(spacing: 8) {
                    HStack(alignment: .bottom, spacing: 2.5) {
                        ForEach(0..<5, id: \.self) { i in
                            let heights: [CGFloat] = [6, 10, 14, 11, 7]
                            let lit = Double(energyPct) / 100.0 >= (Double(i + 1) / 5.0 - 0.14)
                            Capsule()
                                .fill(lit ? energyColor : Color.white.opacity(0.16))
                                .frame(width: 3, height: lit ? heights[i] : heights[i] * 0.5)
                                .shadow(color: lit ? energyColor.opacity(0.65) : .clear, radius: 4)
                        }
                    }
                    Text(energyState)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.fg)
                }
                .padding(.horizontal, 11)
                .padding(.vertical, 6)
                .background(SubcoreTheme.elevated, in: Capsule())
                .overlay(Capsule().stroke(energyColor.opacity(0.28), lineWidth: 1))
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
        let topCat = st?.topCategory ?? "Today"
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

    private func emotionTint(for label: String?) -> Color {
        switch (label ?? "steady").lowercased() {
        case "furious": return Color(hex: 0xEF4444)
        case "frustrated": return Color(hex: 0xF97316)
        case "anxious": return Color(hex: 0xFB7185)
        case "melancholy": return Color(hex: 0x818CF8)
        case "annoyed": return Color(hex: 0xF59E0B)
        case "electric": return Color(hex: 0x38BDF8)
        case "proud": return Color(hex: 0x22D3EE)
        case "tender": return Color(hex: 0xF472B6)
        case "wistful": return Color(hex: 0xA78BFA)
        case "warm": return Color(hex: 0xFBBF24)
        case "hushed": return Color(hex: 0x6366F1)
        default: return Color(hex: 0x34D399)
        }
    }

    private var innerLifeHubTile: some View {
        let thoughts = hub.snapshot?.monologue?.recentEntries.count ?? 0
        let obsessions = (hub.snapshot?.dmn?.activeThreads.count ?? 0)
        let endo = insula?.endocrine
        let dominant = topDriveSummary
        let tint = endo != nil ? emotionTint(for: endo?.emotionLabel) : Color(hex: 0xA78BFA)

        return hubTileShell(
            title: "Inner Life",
            icon: "brain.head.profile",
            tint: tint
        ) {
            Text((endo?.emotionLabel ?? dominant.value).capitalized)
                .font(.title3.weight(.bold))
                .foregroundStyle(SubcoreTheme.fg)
            Text(endo?.tideLabel ?? dominant.label)
                .font(.caption.weight(.medium))
                .foregroundStyle(tint)
                .lineLimit(1)
            Text("\(thoughts) thoughts, \(obsessions) active")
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
            Text("\(likes) likes, \(b?.followsTotal ?? 0) following")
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

    private var organismHubTile: some View {
        hubTileShell(
            title: "Organism Lab",
            icon: "circle.circle",
            tint: Color(hex: 0x38BDF8)
        ) {
            Text("Live")
                .font(.title3.weight(.bold))
                .foregroundStyle(SubcoreTheme.fg)
            Text("subcore-organism")
                .font(.caption.weight(.medium))
                .foregroundStyle(Color(hex: 0x38BDF8))
                .lineLimit(1)
            Text("Touch & sensor learner")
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
    let totalMin = Int(minutes.rounded())
    if totalMin >= 60 {
        let h = totalMin / 60
        let m = totalMin % 60
        return m > 0 ? "\(h)h \(m)m" : "\(h)h"
    } else if minutes >= 1 {
        return "\(totalMin)m"
    } else if minutes > 0 {
        return "\(max(1, Int((minutes * 60).rounded())))s"
    } else {
        return "0m"
    }
}

// MARK: - Detail View 1: Screen Time

struct ScreenTimeDetailView: View {
    @EnvironmentObject var hub: HubClient
    let agentName: String

    @State private var selectedRange: ScreenTimeRange = .today
    @State private var selectedBucketIndex: Int? = nil
    @State private var loadingRange = false

    private var activeSnapshot: ScreenTimeSnapshot? {
        hub.screenTimeByRange[selectedRange] ?? (selectedRange == .today ? hub.screenTime : nil)
    }

    var body: some View {
        let st = activeSnapshot
        let totalMin = st?.totalActiveMinutes ?? 0
        let dailyAvgMin = st?.dailyAverageMinutes ?? totalMin
        let totalActions = st?.totalActions ?? 0
        let categories = st?.categories ?? []
        let buckets = st?.buckets ?? []
        let recent = st?.recentActivity ?? []
        let colorMap = Dictionary(uniqueKeysWithValues: categories.map { ($0.id, Color(hexString: $0.color)) })
        let labelMap = Dictionary(uniqueKeysWithValues: categories.map { ($0.id, $0.label) })
        let isMultiDay = selectedRange == .last7d || selectedRange == .last30d
        let selectedBucket: ScreenTimeBucket? = selectedBucketIndex.flatMap { idx in
            buckets.first(where: { $0.index == idx })
        }

        ScrollView {
            VStack(spacing: 16) {
                // Range Segmented Picker (Today | 24h | 7d | 30d)
                HStack(spacing: 4) {
                    ForEach(ScreenTimeRange.allCases) { range in
                        let isSelected = selectedRange == range
                        Button {
                            guard selectedRange != range else { return }
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            selectedBucketIndex = nil
                            withAnimation(.easeInOut(duration: 0.18)) {
                                selectedRange = range
                            }
                            Task {
                                loadingRange = hub.screenTimeByRange[range] == nil
                                _ = await hub.fetchScreenTime(range: range)
                                loadingRange = false
                            }
                        } label: {
                            Text(range.pillLabel)
                                .font(.subheadline.weight(isSelected ? .semibold : .medium))
                                .foregroundStyle(isSelected ? Color.white : SubcoreTheme.secondary)
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 8)
                                .background(
                                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                                        .fill(isSelected ? Color.white.opacity(0.14) : Color.clear)
                                )
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(4)
                .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))

                // Summary + Interactive Stacked Bar Chart Card
                VStack(alignment: .leading, spacing: 14) {
                    HStack(alignment: .top) {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(isMultiDay ? "Daily Average" : selectedRange.fullTitle)
                                .font(.caption.weight(.medium))
                                .foregroundStyle(SubcoreTheme.secondary)
                            HStack(alignment: .firstTextBaseline, spacing: 8) {
                                Text(st == nil && loadingRange ? "--" : formatScreenMinutes(isMultiDay ? dailyAvgMin : totalMin))
                                    .font(.largeTitle.weight(.bold).monospacedDigit())
                                    .foregroundStyle(SubcoreTheme.fg)
                                    .contentTransition(.numericText())
                                if isMultiDay && st != nil {
                                    Text("Total \(formatScreenMinutes(totalMin))")
                                        .font(.caption.weight(.medium).monospacedDigit())
                                        .foregroundStyle(SubcoreTheme.secondary)
                                }
                            }
                            if let delta = st?.deltaPct {
                                let absPct = Int(abs(delta).rounded())
                                let isDown = delta < 0
                                let deltaTint: Color = absPct < 3
                                    ? SubcoreTheme.secondary
                                    : (isDown ? Color(hex: 0x34D399) : Color(hex: 0x38BDF8))
                                HStack(spacing: 4) {
                                    if absPct >= 3 {
                                        Image(systemName: isDown ? "arrow.down.right" : "arrow.up.right")
                                            .font(.caption2.weight(.bold))
                                    }
                                    Text(
                                        absPct < 3
                                            ? "About the same as \(selectedRange.comparisonTarget)"
                                            : "\(absPct)% \(isDown ? "less" : "more") than \(selectedRange.comparisonTarget)"
                                    )
                                    .font(.caption)
                                }
                                .foregroundStyle(deltaTint)
                                .padding(.top, 2)
                            }
                        }
                        Spacer(minLength: 8)
                        VStack(alignment: .trailing, spacing: 5) {
                            Text("\(totalActions) actions")
                                .font(.subheadline.weight(.medium).monospacedDigit())
                                .foregroundStyle(SubcoreTheme.secondary)
                            if let top = st?.topCategory, !top.isEmpty, top != "Quiet" {
                                let topColor = categories.first.map { Color(hexString: $0.color) } ?? Color(hex: 0x38BDF8)
                                Text(top)
                                    .font(.caption.weight(.medium))
                                    .foregroundStyle(topColor)
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 3)
                                    .background(topColor.opacity(0.14), in: Capsule())
                            }
                        }
                    }

                    // Stacked multi-color category overview bar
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

                    // Selected bucket callout (when user taps a bar)
                    if let sel = selectedBucket {
                        HStack(spacing: 10) {
                            Text(sel.label)
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(SubcoreTheme.fg)
                            Text(formatScreenMinutes(sel.minutes))
                                .font(.caption.weight(.bold).monospacedDigit())
                                .foregroundStyle(colorMap[sel.topCategory] ?? Color(hex: 0x38BDF8))
                            if let catName = labelMap[sel.topCategory], sel.minutes > 0 {
                                Text(catName)
                                    .font(.caption)
                                    .foregroundStyle(SubcoreTheme.secondary)
                                    .lineLimit(1)
                            }
                            Spacer()
                            Text("\(sel.events) actions")
                                .font(.caption2.monospacedDigit())
                                .foregroundStyle(SubcoreTheme.faint)
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .background(Color.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    }

                    // Stacked multi-color timeline chart
                    if !buckets.isEmpty {
                        let rawMax = buckets.map(\.minutes).max() ?? 0
                        let scaleMax: Double = isMultiDay
                            ? max(30.0, rawMax * 1.12)
                            : max(15.0, min(60.0, max(rawMax * 1.12, 30.0)))
                        let avgRef = isMultiDay ? dailyAvgMin : (totalMin / max(1.0, Double(buckets.filter { !$0.isFuture }.count)))
                        let barSpacing: CGFloat = buckets.count >= 24 ? 3 : 8

                        VStack(spacing: 6) {
                            ZStack(alignment: .bottom) {
                                // Subtle horizontal gridlines (top & mid)
                                VStack {
                                    HStack {
                                        Rectangle().fill(Color.white.opacity(0.06)).frame(height: 0.7)
                                        Text(formatScreenMinutes(scaleMax))
                                            .font(.system(size: 9.5, weight: .medium, design: .monospaced))
                                            .foregroundStyle(SubcoreTheme.faint)
                                    }
                                    Spacer()
                                    if avgRef > 1.0 && avgRef < scaleMax * 0.92 {
                                        HStack {
                                            Rectangle()
                                                .fill(Color(hex: 0x34D399).opacity(0.32))
                                                .frame(height: 0.8)
                                            Text("avg")
                                                .font(.system(size: 9.5, weight: .medium))
                                                .foregroundStyle(Color(hex: 0x34D399).opacity(0.75))
                                        }
                                        .offset(y: CGFloat(1.0 - (avgRef / scaleMax)) * 46 - 23)
                                    }
                                    Spacer()
                                }
                                .frame(height: 112)
                                .allowsHitTesting(false)

                                HStack(alignment: .bottom, spacing: barSpacing) {
                                    ForEach(buckets) { bucket in
                                        bucketBarView(
                                            bucket: bucket,
                                            scaleMax: scaleMax,
                                            bucketCount: buckets.count
                                        )
                                    }
                                }
                                .frame(height: 112, alignment: .bottom)
                                .padding(.trailing, 30)
                            }

                            let axis = st?.axisLabels ?? []
                            if !axis.isEmpty {
                                HStack {
                                    ForEach(Array(axis.enumerated()), id: \.offset) { idx, lbl in
                                        Text(lbl)
                                            .frame(maxWidth: selectedRange == .last7d ? .infinity : nil)
                                        if selectedRange != .last7d && idx < axis.count - 1 {
                                            Spacer()
                                        }
                                    }
                                }
                                .font(.caption2.monospacedDigit())
                                .foregroundStyle(SubcoreTheme.faint)
                                .padding(.trailing, 30)
                            }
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
                        Text("Quiet during \(selectedRange.fullTitle.lowercased()).")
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
                                    HStack(spacing: 8) {
                                        Text(formatScreenMinutes(cat.minutes))
                                            .font(.caption.weight(.medium).monospacedDigit())
                                            .foregroundStyle(SubcoreTheme.fg)
                                        Text("\(cat.actions)")
                                            .font(.caption2.monospacedDigit())
                                            .foregroundStyle(SubcoreTheme.faint)
                                    }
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
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(item.label)
                                        .font(.footnote)
                                        .foregroundStyle(SubcoreTheme.fg)
                                        .lineLimit(2)
                                    let ago = RelativeTimeFormatter.string(from: item.timestamp)
                                    if !ago.isEmpty {
                                        Text(ago)
                                            .font(.caption2)
                                            .foregroundStyle(SubcoreTheme.faint)
                                    }
                                }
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
        .task {
            loadingRange = activeSnapshot == nil
            _ = await hub.fetchScreenTime(range: selectedRange)
            loadingRange = false
        }
        .refreshable {
            _ = await hub.fetchScreenTime(range: selectedRange)
        }
    }

    @ViewBuilder
    private func bucketBarView(bucket: ScreenTimeBucket, scaleMax: Double, bucketCount: Int) -> some View {
        let isSel = selectedBucketIndex == bucket.index
        let isDimmed = (selectedBucketIndex != nil && !isSel) || bucket.isFuture
        let barHeight: CGFloat = bucket.minutes > 0
            ? CGFloat(max(6.0, min(1.0, bucket.minutes / scaleMax) * 108.0))
            : 4.0
        let corner: CGFloat = bucketCount <= 10 ? 6 : 3
        let reversedSlices = Array(bucket.slices.reversed())

        Button {
            guard !bucket.isFuture else { return }
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            withAnimation(.easeOut(duration: 0.16)) {
                selectedBucketIndex = (selectedBucketIndex == bucket.index) ? nil : bucket.index
            }
        } label: {
            VStack(spacing: 0) {
                Spacer(minLength: 0)
                if bucket.minutes > 0 && !reversedSlices.isEmpty {
                    VStack(spacing: 0.5) {
                        ForEach(reversedSlices) { slice in
                            let frac = CGFloat(slice.minutes / max(0.01, bucket.minutes))
                            Rectangle()
                                .fill(Color(hexString: slice.color))
                                .frame(height: max(1.5, frac * barHeight))
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .frame(height: barHeight)
                    .clipShape(RoundedRectangle(cornerRadius: corner, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: corner, style: .continuous)
                            .stroke(isSel ? Color.white.opacity(0.9) : Color.clear, lineWidth: 1.5)
                    )
                } else {
                    RoundedRectangle(cornerRadius: bucketCount <= 10 ? 5 : 2.5, style: .continuous)
                        .fill(bucket.isFuture ? Color.white.opacity(0.03) : Color.white.opacity(0.08))
                        .frame(maxWidth: .infinity)
                        .frame(height: 4)
                }
            }
            .frame(maxWidth: .infinity)
            .frame(height: 112)
            .contentShape(Rectangle())
            .opacity(isDimmed ? (bucket.isFuture ? 0.35 : 0.42) : 1.0)
        }
        .buttonStyle(.plain)
    }
}

// MARK: - Detail View 2: Inner Life (Drives, DMN, Monologue & Brain)

struct InnerLifeDetailView: View {
    @EnvironmentObject var hub: HubClient
    let agentName: String

    @State private var pagedThoughts: [MonologueEntry] = []
    @State private var thoughtsHasMore = false
    @State private var thoughtsLoaded = false

    @State private var pagedActions: [ActuatorActionLog] = []
    @State private var actionsHasMore = false
    @State private var actionsLoaded = false
    @State private var inspectedCell: FabricCellView?

    private var insula: InsulaSnapshot? { hub.snapshot?.insula }
    private var dmn: DmnSnapshot? { hub.snapshot?.dmn }
    private var memoryVitality: MemoryVitalitySnapshot? { hub.snapshot?.memoryVitality }
    private var workingMemory: WorkingMemorySnapshot? { hub.snapshot?.workingMemory }
    private var associative: AssociativeSnapshot? { hub.snapshot?.associative }
    private var monologue: MonologueSnapshot? { hub.snapshot?.monologue }

    var body: some View {
        ScrollView(.vertical, showsIndicators: true) {
            VStack(spacing: 16) {
                mindFieldCard
                brocaArticulatorCard
                drivesCard
                dmnAndMemoryCard
                monologueCard
                actionsAuditCard
                neuralPulseCard
            }
            .padding(16)
            .frame(maxWidth: .infinity)
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .navigationTitle("Inner Life")
        .navigationBarTitleDisplayMode(.inline)
        .sheet(item: $inspectedCell) { cell in
            FabricCellInspectorSheet(cell: cell) { id in
                inspectedCell = nil
                Task { await hub.forgetFabricCell(id) }
            }
            .presentationDetents([.medium, .large])
            .presentationDragIndicator(.visible)
        }
        .task {
            await hub.fetchFabric()
            await hub.fetchBrocaStatus()
            if !thoughtsLoaded { await loadThoughts(reset: true) }
            if !actionsLoaded { await loadActions(reset: true) }
        }
        .refreshable {
            await hub.refreshSnapshot()
            await hub.fetchFabric()
            await hub.fetchBrocaStatus()
            await loadThoughts(reset: true)
            await loadActions(reset: true)
        }
    }

    private func loadThoughts(reset: Bool) async {
        let beforeId = reset ? nil : pagedThoughts.compactMap(\.id).min()
        if let page = await hub.fetchMonologuePage(beforeId: beforeId) {
            thoughtsHasMore = page.hasMore
            thoughtsLoaded = true
            if reset {
                pagedThoughts = page.entries
            } else {
                let seen = Set(pagedThoughts.compactMap(\.id))
                pagedThoughts.append(contentsOf: page.entries.filter { e in
                    guard let id = e.id else { return true }
                    return !seen.contains(id)
                })
            }
        }
    }

    private func loadActions(reset: Bool) async {
        let beforeId = reset ? nil : pagedActions.compactMap(\.id).min()
        if let page = await hub.fetchActionsPage(beforeId: beforeId) {
            actionsHasMore = page.hasMore
            actionsLoaded = true
            if reset {
                pagedActions = page.actions
            } else {
                let seen = Set(pagedActions.compactMap(\.id))
                pagedActions.append(contentsOf: page.actions.filter { a in
                    guard let id = a.id else { return true }
                    return !seen.contains(id)
                })
            }
        }
    }

    private func endocrineEmotionColor(_ label: String) -> Color {
        switch label.lowercased() {
        case "furious": return Color(hex: 0xEF4444)
        case "frustrated": return Color(hex: 0xF97316)
        case "anxious": return Color(hex: 0xFB7185)
        case "melancholy": return Color(hex: 0x818CF8)
        case "annoyed": return Color(hex: 0xF59E0B)
        case "electric": return Color(hex: 0x38BDF8)
        case "proud": return Color(hex: 0x22D3EE)
        case "tender": return Color(hex: 0xF472B6)
        case "wistful": return Color(hex: 0xA78BFA)
        case "warm": return Color(hex: 0xFBBF24)
        case "hushed": return Color(hex: 0x6366F1)
        default: return Color(hex: 0x34D399)
        }
    }

    private static func autoZoomedFabricCoords(_ cells: [FabricCellView]) -> [Int: CGPoint] {
        guard !cells.isEmpty else { return [:] }
        var minX = Double.infinity, maxX = -Double.infinity
        var minY = Double.infinity, maxY = -Double.infinity
        for c in cells {
            if c.x < minX { minX = c.x }
            if c.x > maxX { maxX = c.x }
            if c.y < minY { minY = c.y }
            if c.y > maxY { maxY = c.y }
        }
        let spanX = max(0.02, maxX - minX)
        let spanY = max(0.02, maxY - minY)
        let padMinX = minX - spanX * 0.03
        let padSpanX = spanX * 1.06
        let padMinY = minY - spanY * 0.03
        let padSpanY = spanY * 1.06

        var rankX: [Int: Double] = [:]
        var rankY: [Int: Double] = [:]
        if cells.count > 1 {
            let denom = Double(cells.count - 1)
            for (idx, c) in cells.sorted(by: { $0.x < $1.x }).enumerated() {
                rankX[c.id] = Double(idx) / denom
            }
            for (idx, c) in cells.sorted(by: { $0.y < $1.y }).enumerated() {
                rankY[c.id] = Double(idx) / denom
            }
        }

        var out: [Int: CGPoint] = [:]
        for c in cells {
            let lx = min(1.0, max(0.0, (c.x - padMinX) / padSpanX))
            let ly = min(1.0, max(0.0, (c.y - padMinY) / padSpanY))
            let nx = cells.count > 2 ? lx * 0.72 + (rankX[c.id] ?? lx) * 0.28 : lx
            let ny = cells.count > 2 ? ly * 0.72 + (rankY[c.id] ?? ly) * 0.28 : ly
            out[c.id] = CGPoint(x: nx, y: ny)
        }
        return out
    }

    private var mindFieldCard: some View {
        let fab = hub.fabric
        return VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .firstTextBaseline) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Mind Field")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(SubcoreTheme.fg)
                    Text(fab?.feltLine ?? "Quiet synaptic baseline")
                        .font(.system(size: 12.5))
                        .foregroundStyle(SubcoreTheme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                        .contentTransition(.opacity)
                        .animation(.easeInOut(duration: 0.24), value: fab?.feltLine ?? "")
                }
                Spacer(minLength: 8)
                if let fab {
                    Text("\(fab.cellCount) cells")
                        .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                        .foregroundStyle(SubcoreTheme.faint)
                }
            }

            if let fab, !fab.cells.isEmpty {
                TimelineView(.animation(minimumInterval: 1.0 / 24.0)) { timeline in
                    let t = timeline.date.timeIntervalSinceReferenceDate
                    GeometryReader { geo in
                        let w = max(geo.size.width, 120)
                        let h = max(geo.size.height, 140)
                        ZStack {
                            Canvas { ctx, size in
                                let endo = fab.endocrine
                                let bonding = endo?.bonding ?? 0.45
                                let drive = endo?.drive ?? 0.35
                                let strain = endo?.strain ?? 0.05
                                let quiet = endo?.quiet ?? 0.15

                                let g1 = Gradient(colors: [Color(hex: 0xF59E0B).opacity(0.08 + bonding * 0.16), .clear])
                                ctx.fill(
                                    Path(ellipseIn: CGRect(x: size.width * 0.05, y: size.height * 0.08, width: size.width * 0.65, height: size.height * 0.78)),
                                    with: .radialGradient(g1, center: CGPoint(x: size.width * 0.32, y: size.height * 0.45), startRadius: 4, endRadius: size.width * 0.42)
                                )
                                let g2 = Gradient(colors: [Color(hex: 0x38BDF8).opacity(0.06 + drive * 0.16), .clear])
                                ctx.fill(
                                    Path(ellipseIn: CGRect(x: size.width * 0.30, y: size.height * 0.12, width: size.width * 0.65, height: size.height * 0.78)),
                                    with: .radialGradient(g2, center: CGPoint(x: size.width * 0.68, y: size.height * 0.52), startRadius: 4, endRadius: size.width * 0.42)
                                )
                                if strain > 0.20 {
                                    let g3 = Gradient(colors: [Color(hex: 0xFB7185).opacity(strain * 0.22), .clear])
                                    ctx.fill(
                                        Path(ellipseIn: CGRect(x: size.width * 0.18, y: size.height * 0.18, width: size.width * 0.64, height: size.height * 0.64)),
                                        with: .radialGradient(g3, center: CGPoint(x: size.width * 0.5, y: size.height * 0.52), startRadius: 4, endRadius: size.width * 0.36)
                                    )
                                } else if quiet > 0.25 {
                                    let g4 = Gradient(colors: [Color(hex: 0x6366F1).opacity(quiet * 0.20), .clear])
                                    ctx.fill(
                                        Path(ellipseIn: CGRect(x: size.width * 0.18, y: size.height * 0.18, width: size.width * 0.64, height: size.height * 0.64)),
                                        with: .radialGradient(g4, center: CGPoint(x: size.width * 0.5, y: size.height * 0.52), startRadius: 4, endRadius: size.width * 0.36)
                                    )
                                }

                                var posMap: [Int: CGPoint] = [:]
                                let padX: CGFloat = 16
                                let padY: CGFloat = 14
                                let uw = max(60, size.width - padX * 2)
                                let uh = max(60, size.height - padY * 2)
                                let normPos = Self.autoZoomedFabricCoords(fab.cells)
                                for c in fab.cells {
                                    let base = normPos[c.id] ?? CGPoint(x: c.x, y: c.y)
                                    let dx = sin(t * 0.55 + Double(c.id) * 1.7) * (1.4 + c.activation * 2.0)
                                    let dy = cos(t * 0.45 + Double(c.id) * 2.1) * (1.2 + c.activation * 1.8)
                                    posMap[c.id] = CGPoint(
                                        x: min(max(padX - 4, padX + base.x * uw + dx), size.width - padX + 4),
                                        y: min(max(padY - 4, padY + base.y * uh + dy), size.height - padY + 4)
                                    )
                                }

                                // Thin edges to top 2 strongest links per node (max 90) so the field stays crisp
                                var deg: [Int: Int] = [:]
                                var drawnEdges = 0
                                for e in fab.edges.sorted(by: { $0.weight > $1.weight }) {
                                    let da = deg[e.source, default: 0]
                                    let db = deg[e.target, default: 0]
                                    guard da < 2 || db < 2 else { continue }
                                    guard let pa = posMap[e.source], let pb = posMap[e.target] else { continue }
                                    deg[e.source] = da + 1
                                    deg[e.target] = db + 1
                                    var path = Path()
                                    path.move(to: pa)
                                    path.addLine(to: pb)
                                    ctx.stroke(path, with: .color(Color(hex: 0x94A3D6).opacity(0.06 + e.weight * 0.20)), lineWidth: 0.6 + e.weight * 0.8)
                                    drawnEdges += 1
                                    if drawnEdges >= 90 { break }
                                }

                                for c in fab.cells {
                                    guard let pt = posMap[c.id] else { continue }
                                    let color = Self.fabricCellColor(c)
                                    let dim = max(0.32, 1.0 - c.adaptation * 0.6)
                                    let r = 2.4 + c.vitality * 2.0 + c.myelination * 2.0 + c.activation * 2.2
                                    if c.activation > 0.15 || c.myelination > 0.45 {
                                        let ar = r * 3.0
                                        let ag = Gradient(colors: [color.opacity((0.12 + c.activation * 0.32) * dim), .clear])
                                        ctx.fill(
                                            Path(ellipseIn: CGRect(x: pt.x - ar, y: pt.y - ar, width: ar * 2, height: ar * 2)),
                                            with: .radialGradient(ag, center: pt, startRadius: 1, endRadius: ar)
                                        )
                                    }
                                    if c.motor?.armed == true || (c.tension ?? 0) >= 0.35 {
                                        let ringCol = (c.tension ?? 0) >= 0.35 ? Color(hex: 0xF59E0B) : color
                                        ctx.stroke(
                                            Path(ellipseIn: CGRect(x: pt.x - r - 3, y: pt.y - r - 3, width: (r + 3) * 2, height: (r + 3) * 2)),
                                            with: .color(ringCol.opacity(0.75)),
                                            lineWidth: 1.15
                                        )
                                    }
                                    ctx.fill(
                                        Path(ellipseIn: CGRect(x: pt.x - r, y: pt.y - r, width: r * 2, height: r * 2)),
                                        with: .color(color.opacity(min(1.0, (0.45 + c.vitality * 0.45 + c.activation * 0.4) * dim)))
                                    )
                                }

                                if let ancId = fab.dayHorizon?.anchorCellId, let ancPt = posMap[ancId] {
                                    let center = CGPoint(x: size.width * 0.5, y: size.height * 0.5)
                                    let ctrl = CGPoint(
                                        x: (center.x + ancPt.x) * 0.5 + (ancPt.y - center.y) * 0.20,
                                        y: (center.y + ancPt.y) * 0.5 - (ancPt.x - center.x) * 0.20
                                    )
                                    var arc = Path()
                                    arc.move(to: center)
                                    arc.addQuadCurve(to: ancPt, control: ctrl)
                                    ctx.stroke(
                                        arc,
                                        with: .color(Color(hex: 0xFBBF24).opacity(0.55)),
                                        style: StrokeStyle(lineWidth: 1.3, dash: [4, 4])
                                    )
                                }
                            }
                            .contentShape(Rectangle())
                            .gesture(
                                SpatialTapGesture().onEnded { value in
                                    let padX: CGFloat = 16
                                    let padY: CGFloat = 14
                                    let uw = max(60, w - padX * 2)
                                    let uh = max(60, h - padY * 2)
                                    let normPos = Self.autoZoomedFabricCoords(fab.cells)
                                    var best: FabricCellView?
                                    var bestD2: CGFloat = 28 * 28
                                    for c in fab.cells {
                                        let base = normPos[c.id] ?? CGPoint(x: c.x, y: c.y)
                                        let px = padX + base.x * uw
                                        let py = padY + base.y * uh
                                        let d2 = pow(px - value.location.x, 2) + pow(py - value.location.y, 2)
                                        if d2 < bestD2 {
                                            bestD2 = d2
                                            best = c
                                        }
                                    }
                                    if let best { inspectedCell = best }
                                }
                            )
                        }
                    }
                    .frame(height: 190)
                }

                if let horizon = fab.dayHorizon, !horizon.beats.isEmpty {
                    Divider().overlay(Color.white.opacity(0.08))
                    VStack(alignment: .leading, spacing: 8) {
                        Text(horizon.summary)
                            .font(.system(size: 12.5))
                            .foregroundStyle(SubcoreTheme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                        LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 8) {
                            ForEach(horizon.beats) { beat in
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(beat.window)
                                        .font(.system(size: 11))
                                        .foregroundStyle(SubcoreTheme.faint)
                                    Text(beat.label)
                                        .font(.system(size: 12.5, weight: .medium))
                                        .foregroundStyle(SubcoreTheme.fg)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                            }
                        }
                    }
                }

                if !fab.armedIntentions.isEmpty || !fab.remBridges.isEmpty {
                    Divider().overlay(Color.white.opacity(0.08))
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(fab.armedIntentions.prefix(3)) { intent in
                            Button {
                                inspectedCell = intent
                            } label: {
                                HStack(spacing: 8) {
                                    Image(systemName: "sparkle")
                                        .font(.system(size: 11))
                                        .foregroundStyle(Color(hex: 0xFBBF24))
                                    Text(intent.label)
                                        .font(.system(size: 12.5))
                                        .foregroundStyle(SubcoreTheme.fg)
                                        .multilineTextAlignment(.leading)
                                    Spacer()
                                }
                            }
                            .buttonStyle(.plain)
                        }
                        if let rem = fab.remBridges.first {
                            HStack(alignment: .top, spacing: 8) {
                                Image(systemName: "moon.stars")
                                    .font(.system(size: 11))
                                    .foregroundStyle(Color(hex: 0xC084FC))
                                    .padding(.top, 2)
                                Text(rem.insight)
                                    .font(.system(size: 12.5))
                                    .foregroundStyle(SubcoreTheme.secondary)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    }
                }
            }
        }
        .padding(16)
        .background(SubcoreTheme.surface)
        .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(Color.white.opacity(0.07), lineWidth: 1))
    }

    private static func fabricCellColor(_ c: FabricCellView) -> Color {
        switch c.kind {
        case "person": return Color(hex: 0x38BDF8)
        case "bridge": return Color(hex: 0xC084FC)
        case "skill": return Color(hex: 0x34D399)
        case "intention": return Color(hex: 0xFBBF24)
        default:
            if c.valence >= 0.22 { return Color(hex: 0xF59E0B) }
            if c.valence <= -0.22 { return Color(hex: 0xFB7185) }
            return Color(hex: 0x818CF8)
        }
    }

    private var brocaArticulatorCard: some View {
        let status = hub.brocaStatus
        let activeMode = status?.mode ?? "local_broca"
        let modes: [(String, String)] = [
            ("local_broca", "Local 3B"),
            ("frontier_broca", "Frontier"),
            ("hybrid_auto", "Hybrid"),
            ("legacy", "Legacy"),
        ]

        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Broca Articulator")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.fg)
                    if let status {
                        Text("\(status.localBrocaTurns) local, \(status.frontierBrocaTurns) frontier, \(status.tetherRevisionsTotal) tether revisions")
                            .font(.caption)
                            .foregroundStyle(SubcoreTheme.secondary)
                    } else {
                        Text("Brain decides first, Broca articulates")
                            .font(.caption)
                            .foregroundStyle(SubcoreTheme.secondary)
                    }
                }
                Spacer()
            }

            HStack(spacing: 4) {
                ForEach(modes, id: \.0) { modeKey, label in
                    let selected = activeMode == modeKey
                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        Task { await hub.setBrocaMode(modeKey) }
                    } label: {
                        Text(label)
                            .font(.caption.weight(selected ? .semibold : .medium))
                            .foregroundStyle(selected ? Color(hex: 0x6EE7B7) : SubcoreTheme.secondary)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 7)
                            .background(
                                RoundedRectangle(cornerRadius: 9, style: .continuous)
                                    .fill(selected ? Color(hex: 0x10B981).opacity(0.20) : Color.clear)
                            )
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(3)
            .background(Color.white.opacity(0.05), in: RoundedRectangle(cornerRadius: 12, style: .continuous))

            if let decision = status?.lastDecision {
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 8) {
                        Text("Stance: \(decision.stance.replacingOccurrences(of: "_", with: " "))")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(SubcoreTheme.fg)
                        Spacer()
                        Text("\(decision.brocaBackend) \(decision.latencyMs)ms")
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle(Color(hex: 0x34D399))
                    }
                    if decision.tetherRevisions > 0 {
                        Text("Self-audition revised draft (\(Int((decision.selfAuditionSurprise * 100).rounded()))% surprise)")
                            .font(.caption2.weight(.medium))
                            .foregroundStyle(Color(hex: 0xC084FC))
                    }
                    if !decision.groundedAtoms.isEmpty {
                        Text(decision.groundedAtoms.prefix(3).joined(separator: "; "))
                            .font(.caption)
                            .foregroundStyle(SubcoreTheme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(.top, 2)
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var drivesCard: some View {
        let ins = insula
        let endo = ins?.endocrine
        let energyPct = Int(((ins?.energy ?? 0.78) * 100).rounded())
        let comfortPct = Int(((ins?.comfortWarmth ?? 0.55) * 100).rounded())
        let boredomPct = Int(((ins?.boredom ?? 0.34) * 100).rounded())
        let itchPct = Int(((ins?.creativeItch ?? 0.38) * 100).rounded())
        let debtPct = Int(((ins?.curiosityDebt ?? 0.42) * 100).rounded())
        let satPct = Int(((ins?.socialSaturation ?? 0.30) * 100).rounded())
        let staminaVal = ins?.stamina ?? 1.0
        let emoColor = endocrineEmotionColor(endo?.emotionLabel ?? "steady")

        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Resonance & Chemical Tide")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                Text(String(format: "%.2f× stamina", staminaVal))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(SubcoreTheme.secondary)
            }

            if let endo {
                ZStack(alignment: .bottomLeading) {
                    EndocrineWaveCanvas(
                        drive: endo.drive,
                        strain: endo.strain,
                        bonding: endo.bonding,
                        quiet: endo.quiet,
                        agitation: endo.agitation,
                        arousal: endo.arousal,
                        accent: emoColor
                    )
                    .frame(height: 82)
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))

                    HStack(spacing: 8) {
                        Circle()
                            .fill(emoColor)
                            .frame(width: 7, height: 7)
                            .shadow(color: emoColor.opacity(0.8), radius: 5)
                        Text(endo.tideLabel)
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(.white.opacity(0.92))
                        Spacer()
                        Text(endo.emotionLabel.capitalized)
                            .font(.caption.weight(.medium))
                            .foregroundStyle(emoColor)
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 9)
                }

                LazyVGrid(
                    columns: [
                        GridItem(.flexible(), spacing: 14),
                        GridItem(.flexible(), spacing: 14),
                    ],
                    spacing: 10
                ) {
                    hormoneMicroMeter(label: "Drive", value: endo.drive, color: Color(hex: 0x38BDF8))
                    hormoneMicroMeter(label: "Strain", value: endo.strain, color: endo.agitation >= 0.30 ? Color(hex: 0xEF4444) : Color(hex: 0xFB7185))
                    hormoneMicroMeter(label: "Bonding", value: endo.bonding, color: Color(hex: 0xF472B6))
                    hormoneMicroMeter(label: "Quiet", value: endo.quiet, color: Color(hex: 0x818CF8))
                }
            }

            if let texture = ins?.feltTexture, !texture.isEmpty {
                Text(texture)
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            }

            VStack(spacing: 9) {
                driveMeterRow(
                    label: "Energy (\((ins?.energyState ?? "charged").capitalized))",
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
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 96), spacing: 6)], spacing: 6) {
                    ForEach(orderedKeys, id: \.self) { key in
                        if let val = muscles[key] {
                            Text(String(format: "%@ %.2f×", key.capitalized, val))
                                .font(.caption2.monospacedDigit())
                                .foregroundStyle(val >= 1.1 ? Color(hex: 0x6EE7B7) : (val < 0.9 ? Color(hex: 0xFCD34D) : SubcoreTheme.secondary))
                                .lineLimit(1)
                                .padding(.horizontal, 9)
                                .padding(.vertical, 5)
                                .frame(maxWidth: .infinity)
                                .background(SubcoreTheme.elevated, in: Capsule())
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
        let entries = thoughtsLoaded ? pagedThoughts : (monologue?.recentEntries ?? [])

        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Private thoughts")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    Task {
                        await hub.triggerMonologueThink()
                        await loadThoughts(reset: true)
                    }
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
                    ForEach(entries, id: \.stableId) { entry in
                        let ago = RelativeTimeFormatter.string(from: entry.timestamp)
                        let ic = thoughtIconMeta(entry)
                        HStack(alignment: .top, spacing: 10) {
                            Image(systemName: ic.symbol)
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(ic.tint)
                                .frame(width: 28, height: 28)
                                .background(ic.tint.opacity(0.15), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                .accessibilityLabel(ic.label)
                            Text(entry.content)
                                .font(.footnote)
                                .foregroundStyle(SubcoreTheme.fg.opacity(0.92))
                                .frame(maxWidth: .infinity, alignment: .leading)
                            if !ago.isEmpty {
                                Text(ago)
                                    .font(.caption2)
                                    .foregroundStyle(SubcoreTheme.faint)
                                    .padding(.top, 2)
                            }
                        }
                        .padding(11)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    }

                    if thoughtsHasMore {
                        Button {
                            Task { await loadThoughts(reset: false) }
                        } label: {
                            Text("Load older thoughts")
                                .font(.caption.weight(.medium))
                                .foregroundStyle(SubcoreTheme.secondary)
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 9)
                                .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                        }
                    }
                }
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var actionsAuditCard: some View {
        let items = actionsLoaded ? pagedActions : hub.actuatorActions
        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Actions audit")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                if !items.isEmpty {
                    Text("\(items.count) shown")
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(SubcoreTheme.faint)
                }
            }

            if items.isEmpty {
                Text("No autonomous actions recorded yet.")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            } else {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(items, id: \.stableId) { act in
                        let ago = RelativeTimeFormatter.string(from: act.timestamp)
                        let stLow = act.status.lowercased()
                        let ok = stLow == "executed" || stLow == "ok" || stLow == "sent"
                        let ic = actuatorIconMeta(act.actuator)
                        HStack(alignment: .top, spacing: 10) {
                            ZStack(alignment: .bottomTrailing) {
                                Image(systemName: ic.symbol)
                                    .font(.system(size: 13, weight: .semibold))
                                    .foregroundStyle(ic.tint)
                                    .frame(width: 28, height: 28)
                                    .background(ic.tint.opacity(0.15), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                Circle()
                                    .fill(ok ? Color(hex: 0x34D399) : (stLow == "error" ? Color(hex: 0xFB7185) : Color(hex: 0xFBBF24)))
                                    .frame(width: 7, height: 7)
                                    .overlay(Circle().stroke(SubcoreTheme.elevated, lineWidth: 1.5))
                                    .offset(x: 2, y: 2)
                            }
                            .accessibilityLabel(ic.label)

                            Text(act.summary)
                                .font(.caption)
                                .foregroundStyle(SubcoreTheme.fg.opacity(0.90))
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.top, 2)

                            if !ago.isEmpty {
                                Text(ago)
                                    .font(.caption2)
                                    .foregroundStyle(SubcoreTheme.faint)
                                    .padding(.top, 3)
                            }
                        }
                        .padding(11)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    }

                    if actionsHasMore {
                        Button {
                            Task { await loadActions(reset: false) }
                        } label: {
                            Text("Load older actions")
                                .font(.caption.weight(.medium))
                                .foregroundStyle(SubcoreTheme.secondary)
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 9)
                                .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                        }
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
                Text("Obsessions & mind shifts")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Color(hex: 0xF5F3FF))
                Spacer()
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    Task { await hub.triggerDmnWander() }
                } label: {
                    Text(hub.isExploring ? "…" : "Drift")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color(hex: 0xDDD6FE))
                        .padding(.horizontal, 11)
                        .padding(.vertical, 5)
                        .background(Color(hex: 0x8B5CF6).opacity(0.24), in: Capsule())
                        .overlay(Capsule().stroke(Color(hex: 0xA78BFA).opacity(0.35), lineWidth: 1))
                }
                .disabled(hub.isExploring)
            }

            if let mv = memoryVitality, mv.totalTraces > 0 {
                HStack(spacing: 8) {
                    vitalityPill("Vivid", "\(mv.vividCount)", Color(hex: 0xC4B5FD))
                    vitalityPill("Fading", "\(mv.blurredCount)", Color(hex: 0x7DD3FC))
                    vitalityPill("Forgotten", "\(mv.fadedCount)", SubcoreTheme.secondary)
                }
            }

            if threads.isEmpty {
                Text("No active long-arc threads yet.")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            } else {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(threads.prefix(4)) { thread in
                        let ago = RelativeTimeFormatter.string(from: thread.updatedAt)
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Text(thread.slug.replacingOccurrences(of: "-", with: " ").capitalized)
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(SubcoreTheme.fg)
                                Spacer()
                                if !ago.isEmpty {
                                    Text(ago)
                                        .font(.caption2)
                                        .foregroundStyle(Color(hex: 0xC4B5FD).opacity(0.75))
                                }
                                Text(thread.status == "evolved" ? "Shifted" : "\(Int((thread.conviction * 100).rounded()))%")
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(Color(hex: 0xDDD6FE))
                                    .padding(.horizontal, 7)
                                    .padding(.vertical, 2)
                                    .background(Color(hex: 0x8B5CF6).opacity(0.20), in: Capsule())
                            }
                            Text(thread.thesis)
                                .font(.caption)
                                .foregroundStyle(Color(hex: 0xD4D4E4))
                        }
                        .padding(11)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Color.black.opacity(0.28), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(Color(hex: 0xA78BFA).opacity(0.20), lineWidth: 1))
                    }
                }
            }
        }
        .padding(16)
        .background(
            LinearGradient(
                colors: [
                    Color(hex: 0x8B5CF6).opacity(0.22),
                    Color(hex: 0x0EA5E9).opacity(0.10),
                    SubcoreTheme.card,
                ],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            ),
            in: RoundedRectangle(cornerRadius: 18, style: .continuous)
        )
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(Color(hex: 0xA78BFA).opacity(0.28), lineWidth: 1))
    }

    private func vitalityPill(_ label: String, _ val: String, _ tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label)
                .font(.caption2)
                .foregroundStyle(SubcoreTheme.secondary)
                .lineLimit(1)
            Text(val)
                .font(.subheadline.weight(.semibold).monospacedDigit())
                .foregroundStyle(tint)
                .lineLimit(1)
                .minimumScaleFactor(0.75)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(Color.black.opacity(0.26), in: RoundedRectangle(cornerRadius: 11, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 11, style: .continuous).stroke(Color.white.opacity(0.08), lineWidth: 1))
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
                Text("Neural constellation")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
            }

            HStack(spacing: 8) {
                vitalityPill("Engrams", "\(associative?.totalEngrams ?? 0)", SubcoreTheme.fg)
                vitalityPill("Voices", "\(associative?.knownSpeakers.count ?? 0)", Color(hex: 0x38BDF8))
                vitalityPill("Thread", workingMemory?.activeTopic ?? "Idle", Color(hex: 0xC4B5FD))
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

    private func thoughtIconMeta(_ entry: MonologueEntry) -> (symbol: String, tint: Color, label: String) {
        let act = (entry.impulseAction ?? "").lowercased()
        let k = entry.kind.lowercased()
        if entry.actedOn {
            if act.contains("studio") || act.contains("tinker") {
                return ("chevron.left.forwardslash.chevron.right", Color(hex: 0x34D399), "Acted on studio")
            }
            if act.contains("ping") || act.contains("excitement") || act.contains("message") {
                return ("bolt.fill", Color(hex: 0x38BDF8), "Excitement ping")
            }
            return ("checkmark.circle.fill", Color(hex: 0x34D399), "Acted")
        }
        if entry.impulseAction != nil {
            return ("pause.circle.fill", SubcoreTheme.secondary, "Held impulse")
        }
        if k == "dmn_whisper" {
            return ("sparkles", Color(hex: 0xC084FC), "Obsession drift")
        }
        if k == "autonomic" {
            return ("lightbulb.fill", Color(hex: 0xFBBF24), "Autonomic reflex")
        }
        return ("cloud.fill", Color(hex: 0x2DD4BF), "Inner thought")
    }

    private func actuatorIconMeta(_ raw: String) -> (symbol: String, tint: Color, label: String) {
        let key = raw.lowercased()
        if key == "totem" || key == "totem_home" || key == "wiz_scene" {
            return ("lightbulb.fill", Color(hex: 0xFBBF24), "Smart Home")
        }
        if key == "apple_music" {
            return ("music.note", Color(hex: 0xFB7185), "Apple Music")
        }
        if key == "agent_playlist" {
            return ("music.note.list", Color(hex: 0xF472B6), "Playlist")
        }
        if key == "bluesky" {
            return ("bubble.left.and.text.bubble.right.fill", Color(hex: 0x38BDF8), "Bluesky")
        }
        if key == "ios_push" {
            return ("bell.fill", Color(hex: 0x818CF8), "iOS Push")
        }
        if key.contains("studio") || key.contains("sandbox") {
            return ("chevron.left.forwardslash.chevron.right", Color(hex: 0x34D399), "Studio")
        }
        return ("bolt.fill", Color(hex: 0x93C5FD), raw.capitalized)
    }

    private func hormoneMicroMeter(label: String, value: Double, color: Color) -> some View {
        let pct = Int((min(max(value, 0), 1) * 100).rounded())
        return VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 2) {
                Text(label)
                    .font(.caption2)
                    .foregroundStyle(SubcoreTheme.secondary)
                Spacer(minLength: 2)
                Text("\(pct)%")
                    .font(.caption2.weight(.semibold).monospacedDigit())
                    .foregroundStyle(SubcoreTheme.fg)
            }
            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    Capsule().fill(Color.white.opacity(0.08))
                    Capsule()
                        .fill(color)
                        .frame(width: max(4, geo.size.width * CGFloat(pct) / 100.0))
                        .shadow(color: color.opacity(0.55), radius: 3)
                }
            }
            .frame(height: 3.5)
        }
        .frame(maxWidth: .infinity)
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

private struct EndocrineWaveCanvas: View {
    let drive: Double
    let strain: Double
    let bonding: Double
    let quiet: Double
    let agitation: Double
    let arousal: Double
    let accent: Color

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { timeline in
            let t = timeline.date.timeIntervalSinceReferenceDate
            Canvas { ctx, size in
                let w = size.width
                let h = size.height
                let bgGrad = Gradient(colors: [
                    accent.opacity(0.22 + max(agitation, drive) * 0.14),
                    Color(hex: 0x0D0D14).opacity(0.92),
                ])
                ctx.fill(
                    Path(CGRect(origin: .zero, size: size)),
                    with: .radialGradient(
                        bgGrad,
                        center: CGPoint(x: w * (0.36 + 0.08 * sin(t * 0.45)), y: h * 0.35),
                        startRadius: 4,
                        endRadius: w * 0.72
                    )
                )

                let speed = (0.7 + arousal * 1.1 + agitation * 1.5) * (1.0 - quiet * 0.4)
                let ribbons: [(freq: Double, spd: Double, amp: Double, color: Color, lw: CGFloat, yOff: Double, jitter: Double)] = [
                    (2.4 + agitation * 1.4, 0.85 * speed, 12 * (0.45 + max(bonding, agitation) * 0.65), accent, 2.0, 0.44, agitation * 3.2),
                    (3.8 + drive * 1.4, -1.05 * speed, 10 * (0.35 + drive * 0.75), Color(hex: 0x38BDF8).opacity(0.75), 1.4, 0.38, agitation * 1.8),
                    (3.0, 0.55 * speed, 10 * (0.30 + max(quiet, strain) * 0.70), Color(hex: 0x818CF8).opacity(0.65), 1.2, 0.50, agitation * 2.2),
                ]
                for rb in ribbons {
                    var path = Path()
                    let steps = 56
                    for i in 0...steps {
                        let u = Double(i) / Double(steps)
                        let env = pow(sin(u * .pi), 0.8)
                        let tension = rb.jitter > 0.15 ? sin(u * 26.0 + t * 8.0) * rb.jitter * env : 0.0
                        let y = h * rb.yOff + sin(u * rb.freq * .pi + t * rb.spd) * rb.amp * env + tension
                        let pt = CGPoint(x: u * w, y: y)
                        if i == 0 { path.move(to: pt) } else { path.addLine(to: pt) }
                    }
                    ctx.stroke(path, with: .color(rb.color.opacity(0.88)), lineWidth: rb.lw)
                }
            }
        }
    }
}

private struct FabricCellInspectorSheet: View {
    let cell: FabricCellView
    let onForget: (Int) -> Void

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("\(cell.kind.capitalized) pattern, \(cell.ageLabel)")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(Color(hex: 0x38BDF8))
                    Text(cell.label)
                        .font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(SubcoreTheme.fg)
                        .fixedSize(horizontal: false, vertical: true)
                }

                LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 12) {
                    metricBar("Vitality", cell.vitality, Color(hex: 0x38BDF8))
                    metricBar("Myelination", cell.myelination, Color(hex: 0x34D399))
                    metricBar("Charge", (cell.valence + 1.0) * 0.5, cell.valence >= 0 ? Color(hex: 0xF59E0B) : Color(hex: 0xFB7185))
                    metricBar("Satiation", cell.adaptation, Color(hex: 0xA78BFA))
                }

                if let motor = cell.motor, !motor.payload.isEmpty {
                    Text("\(motor.kind.capitalized): \(motor.payload)")
                        .font(.system(size: 13))
                        .foregroundStyle(Color(hex: 0x34D399))
                        .padding(.leading, 10)
                        .overlay(alignment: .leading) {
                            Rectangle().fill(Color(hex: 0x34D399).opacity(0.6)).frame(width: 2)
                        }
                }

                if !cell.neighbors.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Connected memories")
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(SubcoreTheme.faint)
                        ForEach(cell.neighbors) { nb in
                            HStack(alignment: .top, spacing: 8) {
                                Text(nb.label)
                                    .font(.system(size: 13))
                                    .foregroundStyle(SubcoreTheme.secondary)
                                    .fixedSize(horizontal: false, vertical: true)
                                Spacer()
                                Text("\(Int(nb.weight * 100))%")
                                    .font(.system(size: 11.5, design: .monospaced))
                                    .foregroundStyle(SubcoreTheme.faint)
                            }
                            Divider().overlay(Color.white.opacity(0.06))
                        }
                    }
                }

                HStack {
                    Text("Fired \(cell.fireCount) times across \(cell.distinctDays) days")
                        .font(.system(size: 12))
                        .foregroundStyle(SubcoreTheme.faint)
                    Spacer()
                    Button(role: .destructive) {
                        onForget(cell.id)
                    } label: {
                        Text("Let go")
                            .font(.system(size: 13, weight: .medium))
                    }
                }
                .padding(.top, 4)
            }
            .padding(20)
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
    }

    private func metricBar(_ title: String, _ value: Double, _ color: Color) -> some View {
        let clamped = max(0, min(1, value))
        return VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(title)
                    .font(.system(size: 11.5))
                    .foregroundStyle(SubcoreTheme.faint)
                Spacer()
                Text("\(Int(clamped * 100))%")
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(SubcoreTheme.fg)
            }
            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    Capsule().fill(Color.white.opacity(0.08))
                    Capsule().fill(color).frame(width: max(6, geo.size.width * clamped))
                }
            }
            .frame(height: 5)
        }
    }
}

private struct FloatingOrbPressStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.92 : 1.0)
            .brightness(configuration.isPressed ? 0.06 : 0.0)
            .animation(.spring(response: 0.24, dampingFraction: 0.68), value: configuration.isPressed)
    }
}

// MARK: - Full-Screen Tap-Through Story Viewer (Instagram / Snapchat style)

struct StoryViewerSheet: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss
    let agentName: String
    let agentAvatarURL: URL?
    let onOpenChatAfterReply: () -> Void

    @State private var currentIndex: Int = 0
    @State private var progress: Double = 0.0
    @State private var isPaused: Bool = false
    @State private var replyDraft: String = ""
    @State private var sendingReply: Bool = false
    @State private var sentReactionPop: String?
    @State private var localReactions: [Int: String] = [:]
    @State private var reactionToast: String?
    @State private var burstEmoji: String?
    @State private var burstActive: Bool = false
    @FocusState private var replyFocused: Bool

    private let frameDurationSec: Double = 6.8
    private let quickReactions = ["🔥", "❤️", "👀", "✨", "💀"]

    private var stories: [AgentStory] {
        hub.snapshot?.stories?.activeStories ?? []
    }

    private var currentStory: AgentStory? {
        guard !stories.isEmpty else { return nil }
        return stories[min(max(0, currentIndex), stories.count - 1)]
    }

    private func moodAccent(for story: AgentStory) -> Color {
        switch story.moodColor?.uppercased() {
        case "#38BDF8": return Color(hex: 0x38BDF8)
        case "#F59E0B": return Color(hex: 0xF59E0B)
        case "#FB7185": return Color(hex: 0xFB7185)
        case "#A78BFA": return Color(hex: 0xA78BFA)
        default: return Color(hex: 0x818CF8)
        }
    }

    private func kindLabel(for story: AgentStory) -> String {
        let k = story.kind.lowercased()
        if k == "media"
            || story.mediaPath?.contains("eyes-") == true
            || story.source?.lowercased().contains("eyes") == true
            || story.source?.lowercased() == "ambient_vision"
        {
            return "Through his eyes"
        }
        switch k {
        case "exploration": return "Explored"
        case "studio": return "Studio"
        case "music": return "Listening & Music"
        default:
            if story.mediaPath != nil { return "Snapshot" }
            return "Thought"
        }
    }

    private func prettySource(_ raw: String) -> String {
        switch raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "bandcamp_daily": return "Bandcamp Daily"
        case "hacker_news", "hackernews": return "Hacker News"
        case "apple_music": return "Apple Music"
        case "ambient_vision", "camera", "eyes": return "Through his eyes"
        case "bluesky": return "Bluesky"
        case "wikipedia": return "Wikipedia"
        case "arxiv": return "arXiv"
        case "studio": return "Studio"
        default:
            return raw
                .replacingOccurrences(of: "_", with: " ")
                .replacingOccurrences(of: "-", with: " ")
                .split(separator: " ")
                .map { $0.prefix(1).uppercased() + $0.dropFirst() }
                .joined(separator: " ")
        }
    }

    var body: some View {
        ZStack {
            Color(hex: 0x07080D).ignoresSafeArea()

            if let story = currentStory {
                let accent = moodAccent(for: story)

                // Atmospheric background wash
                ZStack {
                    RadialGradient(
                        colors: [accent.opacity(0.32), Color(hex: 0x07080D)],
                        center: UnitPoint(x: 0.5, y: 0.28),
                        startRadius: 20,
                        endRadius: 420
                    )
                    RadialGradient(
                        colors: [Color(hex: 0x6366F1).opacity(0.18), .clear],
                        center: UnitPoint(x: 0.85, y: 0.82),
                        startRadius: 10,
                        endRadius: 300
                    )
                }
                .ignoresSafeArea()

                // Main Story Content + Tap Zones
                GeometryReader { geo in
                    ZStack {
                        // Left/Right tap-to-step zones (behind interactive Link pills, disabled while typing)
                        if !replyFocused {
                            HStack(spacing: 0) {
                                Color.clear
                                    .contentShape(Rectangle())
                                    .frame(width: geo.size.width * 0.30)
                                    .onTapGesture { stepBack() }
                                Color.clear
                                    .contentShape(Rectangle())
                                    .frame(width: geo.size.width * 0.70)
                                    .onTapGesture { stepForward() }
                            }
                            .frame(width: geo.size.width, height: geo.size.height)
                            .onLongPressGesture(minimumDuration: 0.18, pressing: { pressing in
                                isPaused = pressing
                            }, perform: {})
                        }

                        storyBody(story, accent: accent, canvasSize: geo.size)
                            .frame(width: geo.size.width, height: geo.size.height, alignment: .center)
                    }
                    .frame(width: geo.size.width, height: geo.size.height)
                    .clipped()
                }

                // Top Chrome: Segmented progress bars + agent header
                VStack(spacing: 0) {
                    VStack(spacing: 12) {
                        HStack(spacing: 4) {
                            ForEach(Array(stories.enumerated()), id: \.element.id) { idx, _ in
                                GeometryReader { barGeo in
                                    ZStack(alignment: .leading) {
                                        Capsule().fill(Color.white.opacity(0.24))
                                        let fillFrac: CGFloat = idx < currentIndex ? 1.0 : (idx == currentIndex ? CGFloat(progress) : 0.0)
                                        Capsule()
                                            .fill(Color.white.opacity(0.95))
                                            .frame(width: barGeo.size.width * min(1, max(0, fillFrac)))
                                    }
                                }
                                .frame(height: 2.8)
                            }
                        }
                        .padding(.horizontal, 14)

                        HStack(spacing: 10) {
                            AgentAvatarView(
                                url: agentAvatarURL,
                                fallbackTint: accent,
                                size: 32
                            )
                            VStack(alignment: .leading, spacing: 1) {
                                HStack(spacing: 6) {
                                    Text(agentName)
                                        .font(.subheadline.weight(.semibold))
                                        .foregroundStyle(.white)
                                    Text(RelativeTimeFormatter.string(from: story.createdAt))
                                        .font(.caption)
                                        .foregroundStyle(Color.white.opacity(0.62))
                                }
                                Text(kindLabel(for: story))
                                    .font(.caption2.weight(.medium))
                                    .foregroundStyle(accent.opacity(0.9))
                            }
                            Spacer()
                            Button {
                                dismiss()
                            } label: {
                                Image(systemName: "xmark")
                                    .font(.system(size: 14, weight: .bold))
                                    .foregroundStyle(.white.opacity(0.9))
                                    .frame(width: 34, height: 34)
                                    .background(Color.white.opacity(0.12), in: Circle())
                            }
                            .buttonStyle(.plain)
                        }
                        .padding(.horizontal, 16)
                    }
                    .padding(.top, 10)

                    Spacer()

                    // Bottom Interaction Bar: Quick reactions + Reply to story
                    VStack(spacing: 10) {
                        if let toast = reactionToast {
                            Text(toast)
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(.white.opacity(0.95))
                                .padding(.horizontal, 13)
                                .padding(.vertical, 6)
                                .background(accent.opacity(0.32), in: Capsule())
                                .overlay(Capsule().stroke(accent.opacity(0.55), lineWidth: 1))
                                .transition(.move(edge: .bottom).combined(with: .opacity))
                        }

                        ZStack {
                            if let em = burstEmoji {
                                ForEach(0..<4, id: \.self) { idx in
                                    let xSpread: CGFloat = CGFloat(idx - 1) * 34 - 16
                                    Text(em)
                                        .font(.system(size: idx == 1 ? 34 : 24))
                                        .offset(
                                            x: burstActive ? xSpread : 0,
                                            y: burstActive ? -135 - CGFloat(idx) * 24 : -8
                                        )
                                        .opacity(burstActive ? 0.0 : 0.95)
                                        .scaleEffect(burstActive ? 1.35 : 0.75)
                                        .animation(.easeOut(duration: 0.85).delay(Double(idx) * 0.04), value: burstActive)
                                        .allowsHitTesting(false)
                                }
                            }

                            HStack(spacing: 10) {
                                ForEach(quickReactions, id: \.self) { emoji in
                                    let activeEmoji = localReactions[story.id] ?? story.reaction
                                    let selected = activeEmoji == emoji
                                    Button {
                                        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                                        localReactions[story.id] = emoji
                                        sentReactionPop = emoji
                                        burstEmoji = emoji
                                        burstActive = false
                                        withAnimation(.spring(response: 0.28, dampingFraction: 0.7)) {
                                            reactionToast = "\(agentName) felt \(emoji)"
                                        }
                                        DispatchQueue.main.async {
                                            burstActive = true
                                        }
                                        Task {
                                            await hub.reactToStory(id: story.id, reaction: emoji)
                                        }
                                        DispatchQueue.main.asyncAfter(deadline: .now() + 1.4) {
                                            if sentReactionPop == emoji { sentReactionPop = nil }
                                            if burstEmoji == emoji { burstEmoji = nil }
                                            withAnimation(.easeOut(duration: 0.25)) {
                                                if reactionToast == "\(agentName) felt \(emoji)" {
                                                    reactionToast = nil
                                                }
                                            }
                                        }
                                    } label: {
                                        Text(emoji)
                                            .font(.system(size: 20))
                                            .frame(width: 42, height: 40)
                                            .background(
                                                selected ? accent.opacity(0.36) : Color.white.opacity(0.08),
                                                in: Capsule()
                                            )
                                            .overlay(
                                                Capsule().stroke(
                                                    selected ? accent.opacity(0.92) : Color.white.opacity(0.14),
                                                    lineWidth: selected ? 1.5 : 1
                                                )
                                            )
                                            .shadow(color: selected ? accent.opacity(0.45) : .clear, radius: 8)
                                            .scaleEffect(sentReactionPop == emoji ? 1.24 : 1.0)
                                            .animation(.spring(response: 0.24, dampingFraction: 0.52), value: sentReactionPop)
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }

                        HStack(spacing: 8) {
                            TextField("Reply to \(agentName)…", text: $replyDraft)
                                .font(.system(size: 15))
                                .foregroundStyle(.white)
                                .focused($replyFocused)
                                .submitLabel(.send)
                                .onSubmit { sendReply(for: story) }
                                .padding(.horizontal, 14)
                                .padding(.vertical, 10)
                                .background(Color.white.opacity(0.10), in: Capsule())
                                .overlay(Capsule().stroke(Color.white.opacity(0.16), lineWidth: 1))

                            if !replyDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                Button {
                                    sendReply(for: story)
                                } label: {
                                    if sendingReply {
                                        ProgressView().tint(.white)
                                            .frame(width: 38, height: 38)
                                    } else {
                                        Image(systemName: "arrow.up")
                                            .font(.system(size: 15, weight: .bold))
                                            .foregroundStyle(.white)
                                            .frame(width: 38, height: 38)
                                            .background(accent, in: Circle())
                                    }
                                }
                                .buttonStyle(.plain)
                                .disabled(sendingReply)
                            }
                        }
                        .padding(.horizontal, 16)
                    }
                    .padding(.bottom, 12)
                    .background(
                        LinearGradient(
                            colors: [.clear, Color(hex: 0x07080D).opacity(0.92), Color(hex: 0x07080D)],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                        .ignoresSafeArea(.container, edges: .bottom)
                    )
                }
            } else {
                VStack(spacing: 12) {
                    Text("No active stories right now")
                        .font(.headline)
                        .foregroundStyle(.white)
                    Button("Close") { dismiss() }
                        .foregroundStyle(SubcoreTheme.accent)
                }
            }
        }
        .gesture(
            DragGesture(minimumDistance: 36)
                .onEnded { val in
                    if val.translation.height > 90 && abs(val.translation.height) > abs(val.translation.width) {
                        dismiss()
                    }
                }
        )
        .onAppear {
            if let firstUnseen = stories.firstIndex(where: { $0.viewedAt == nil }) {
                currentIndex = firstUnseen
            } else {
                currentIndex = 0
            }
            markCurrentViewed()
        }
        .onChange(of: currentIndex) { _, _ in
            progress = 0
            markCurrentViewed()
        }
        .task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(50))
                if !isPaused && !replyFocused && !sendingReply && !stories.isEmpty {
                    progress += 0.05 / frameDurationSec
                    if progress >= 1.0 {
                        stepForward()
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func storyBody(_ story: AgentStory, accent: Color, canvasSize: CGSize) -> some View {
        let contentWidth = max(240, canvasSize.width - 36)
        let maxPhotoHeight = max(220, min(canvasSize.height * 0.46, 390))
        let headerKind = kindLabel(for: story)

        VStack(alignment: .leading, spacing: 16) {
            if let mediaPath = story.mediaPath, let url = hub.resolvedAssetURL(mediaPath) {
                AsyncImage(url: url) { phase in
                    switch phase {
                    case .success(let image):
                        image
                            .resizable()
                            .scaledToFit()
                            .frame(maxWidth: contentWidth, maxHeight: maxPhotoHeight)
                            .overlay(alignment: .bottomLeading) {
                                LinearGradient(
                                    colors: [.clear, Color.black.opacity(0.38)],
                                    startPoint: .center,
                                    endPoint: .bottom
                                )
                                .allowsHitTesting(false)
                            }
                            .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 22, style: .continuous)
                                    .stroke(Color.white.opacity(0.14), lineWidth: 1)
                            )
                            .shadow(color: .black.opacity(0.50), radius: 22, y: 10)
                    default:
                        RoundedRectangle(cornerRadius: 22, style: .continuous)
                            .fill(Color.white.opacity(0.06))
                            .frame(width: contentWidth, height: min(contentWidth * 0.75, maxPhotoHeight))
                            .overlay(ProgressView().tint(.white))
                    }
                }
                .frame(maxWidth: contentWidth, alignment: .center)
                .allowsHitTesting(false)
            }

            VStack(alignment: .leading, spacing: 10) {
                if let title = story.title, !title.isEmpty {
                    VStack(alignment: .leading, spacing: 5) {
                        if let src = story.source, !src.isEmpty {
                            let label = prettySource(src)
                            if label.caseInsensitiveCompare(headerKind) != .orderedSame {
                                Text(label)
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(accent)
                            }
                        }
                        Text(title)
                            .font(.system(size: story.mediaPath != nil ? 20 : 22, weight: .semibold))
                            .foregroundStyle(.white)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }

                Text(story.caption)
                    .font(.system(size: story.mediaPath != nil ? 16.5 : 21, weight: .medium))
                    .lineSpacing(4)
                    .foregroundStyle(.white.opacity(0.94))
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(width: contentWidth, alignment: .leading)
            .allowsHitTesting(false)

            if let urlStr = story.url, let linkURL = URL(string: urlStr) {
                Link(destination: linkURL) {
                    HStack(spacing: 6) {
                        Image(systemName: "arrow.up.right")
                            .font(.caption.weight(.bold))
                        Text(linkURL.host ?? "Open link")
                            .font(.caption.weight(.semibold))
                            .lineLimit(1)
                    }
                    .foregroundStyle(.white)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .background(accent.opacity(0.26), in: Capsule())
                    .overlay(Capsule().stroke(accent.opacity(0.55), lineWidth: 1))
                }
            }
        }
        .frame(width: contentWidth, alignment: .leading)
        .padding(.top, 82)
        .padding(.bottom, 146)
    }

    private func markCurrentViewed() {
        guard let story = currentStory, story.viewedAt == nil else { return }
        Task { await hub.markStoryViewed(id: story.id) }
    }

    private func stepForward() {
        if currentIndex + 1 < stories.count {
            currentIndex += 1
            progress = 0
        } else {
            dismiss()
        }
    }

    private func stepBack() {
        if progress > 0.18 {
            progress = 0
        } else if currentIndex > 0 {
            currentIndex -= 1
            progress = 0
        } else {
            progress = 0
        }
    }

    private func sendReply(for story: AgentStory) {
        let text = replyDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !sendingReply else { return }
        sendingReply = true
        replyFocused = false
        Task {
            let ok = await hub.replyToStory(id: story.id, text: text)
            await MainActor.run {
                sendingReply = false
                if ok {
                    replyDraft = ""
                    onOpenChatAfterReply()
                }
            }
        }
    }
}
