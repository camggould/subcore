import SwiftUI

struct VibeView: View {
    @EnvironmentObject var hub: HubClient
    @State private var activeSandbox: SandboxTarget?

    private var policy: ModulationPolicy? { hub.snapshot?.policy }
    private var state: StateVector? { hub.snapshot?.state }
    private var tick: TelemetryTick? { hub.snapshot?.latestTick }
    private var thalamus: ThalamusSnapshot? { hub.snapshot?.thalamus }
    private var curiosity: CuriositySnapshot? { hub.snapshot?.curiosity }
    private var socialRhythm: SocialRhythmSnapshot? { hub.snapshot?.socialRhythm }
    private var insula: InsulaSnapshot? { hub.snapshot?.insula }
    private var dmn: DmnSnapshot? { hub.snapshot?.dmn }
    private var memoryVitality: MemoryVitalitySnapshot? { hub.snapshot?.memoryVitality }
    private var workingMemory: WorkingMemorySnapshot? { hub.snapshot?.workingMemory }
    private var associative: AssociativeSnapshot? { hub.snapshot?.associative }
    private var monologue: MonologueSnapshot? { hub.snapshot?.monologue }
    private var agentName: String {
        let n = hub.snapshot?.identity?.name.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return n.isEmpty ? "Mote" : n
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 16) {
                    heroVibeCard
                    vibeMixCard
                    agentInnerStateCard
                    screenTimeCard
                    brainAndMonologueCard
                    curiosityAndSandboxCard
                    thalamusCard
                    biometricsCard
                    plasticityCard
                }
                .padding(16)
            }
            .background(SubcoreTheme.canvas.ignoresSafeArea())
            .navigationTitle("Vibe & Inner Life")
            .navigationBarTitleDisplayMode(.inline)
            .task {
                await hub.refreshWorldSenses()
            }
            .refreshable {
                await hub.refreshSnapshot()
                await hub.refreshWorldSenses()
            }
            .sheet(item: $activeSandbox) { target in
                SandboxSheetView(title: target.title, url: target.url)
            }
        }
    }

    private var heroVibeCard: some View {
        let mode = policy?.mode ?? "Clear"
        let accent = SubcoreTheme.vibeColor(for: mode)

        return VStack(alignment: .leading, spacing: 0) {
            ZStack(alignment: .bottom) {
                Image(SubcoreTheme.vibeAssetName(for: mode))
                    .resizable()
                    .scaledToFill()
                    .frame(height: 190)
                    .clipped()

                LinearGradient(
                    colors: [.clear, SubcoreTheme.card],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 70)
            }

            VStack(alignment: .leading, spacing: 6) {
                HStack(alignment: .firstTextBaseline) {
                    Text(mode)
                        .font(.title2.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.fg)
                    Spacer()
                    Text("\(policy?.effort ?? "low") effort")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(accent)
                }

                Text(policy?.rationale ?? "Connect to your Mac Hub to stream your live subcortical state.")
                    .font(.subheadline)
                    .foregroundStyle(SubcoreTheme.secondary)
            }
            .padding(16)
        }
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 20, style: .continuous)
                .stroke(SubcoreTheme.hairline, lineWidth: 1)
        )
    }

    private var vibeMixCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Vibe mix")
                .font(.caption.weight(.semibold))
                .foregroundStyle(SubcoreTheme.faint)
                .textCase(.uppercase)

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
                                .frame(width: 26, height: 26)
                                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                                .opacity(isTop ? 1.0 : 0.65)

                            VStack(spacing: 4) {
                                HStack {
                                    Text(vibe.name)
                                        .font(.subheadline.weight(isTop ? .semibold : .regular))
                                        .foregroundStyle(isTop ? SubcoreTheme.fg : SubcoreTheme.secondary)
                                    Spacer()
                                    Text("\(vibe.pct)%")
                                        .font(.subheadline.monospacedDigit())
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

    private var screenTimeCard: some View {
        let st = hub.screenTime
        let totalMin = st?.totalActiveMinutes ?? 0
        let totalActions = st?.totalActions ?? 0
        let categories = st?.categories ?? []
        let hourly = st?.hourly ?? []
        let colorMap = Dictionary(uniqueKeysWithValues: categories.map { ($0.id, Color(hexString: $0.color)) })

        return VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .firstTextBaseline) {
                Text("\(agentName)'s Screen Time")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.faint)
                    .textCase(.uppercase)
                Spacer()
                Text("Last 24h")
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(SubcoreTheme.secondary)
            }

            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(formatScreenMinutes(totalMin))
                    .font(.title2.weight(.bold).monospacedDigit())
                    .foregroundStyle(SubcoreTheme.fg)
                Text("\(totalActions) actions")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(SubcoreTheme.secondary)
                Spacer()
                if let top = st?.topCategory, !top.isEmpty, top != "Idle" {
                    Text(top)
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(Color(hex: 0x38BDF8))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(Color(hex: 0x38BDF8).opacity(0.14), in: Capsule())
                }
            }

            // Stacked multi-category progress bar (Apple Screen Time style)
            GeometryReader { geo in
                HStack(spacing: 1.5) {
                    if categories.isEmpty {
                        Capsule().fill(Color.white.opacity(0.08))
                    } else {
                        ForEach(categories.filter { $0.sharePct > 0.5 }) { cat in
                            RoundedRectangle(cornerRadius: 3, style: .continuous)
                                .fill(Color(hexString: cat.color))
                                .frame(width: max(4, geo.size.width * CGFloat(cat.sharePct / 100.0) - 1.5))
                        }
                    }
                }
            }
            .frame(height: 9)
            .clipShape(Capsule())

            // 24-hour vertical activity sparkline
            if !hourly.isEmpty {
                let maxM = max(0.25, hourly.map(\.minutes).max() ?? 0.25)
                VStack(spacing: 4) {
                    HStack(alignment: .bottom, spacing: 3) {
                        ForEach(hourly) { bucket in
                            let hFrac = bucket.minutes > 0 ? max(0.10, bucket.minutes / maxM) : 0.05
                            let tint = bucket.minutes > 0
                                ? (colorMap[bucket.topCategory] ?? Color(hex: 0x38BDF8))
                                : Color.white.opacity(0.08)
                            RoundedRectangle(cornerRadius: 2, style: .continuous)
                                .fill(tint)
                                .frame(maxWidth: .infinity)
                                .frame(height: CGFloat(hFrac) * 52)
                        }
                    }
                    .frame(height: 54, alignment: .bottom)

                    HStack {
                        Text("12a")
                        Spacer()
                        Text("12p")
                        Spacer()
                        Text("11p")
                    }
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(SubcoreTheme.faint)
                }
                .padding(.top, 2)
            }

            // Category breakdown rows
            if !categories.isEmpty {
                VStack(spacing: 8) {
                    ForEach(categories.prefix(5)) { cat in
                        HStack(spacing: 10) {
                            Circle()
                                .fill(Color(hexString: cat.color))
                                .frame(width: 8, height: 8)
                            Text(cat.label)
                                .font(.footnote.weight(.medium))
                                .foregroundStyle(SubcoreTheme.fg)
                                .lineLimit(1)
                            Spacer()
                            Text("\(formatScreenMinutes(cat.minutes)) · \(cat.actions)")
                                .font(.caption.monospacedDigit())
                                .foregroundStyle(SubcoreTheme.secondary)
                        }
                    }
                }
                .padding(.top, 4)
            } else {
                Text("Quiet over the last 24 hours.")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private func formatScreenMinutes(_ minutes: Double) -> String {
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

    private var agentInnerStateCard: some View {
        let ins = insula
        let boredomPct = Int(((ins?.boredom ?? 0.34) * 100).rounded())
        let itchPct = Int(((ins?.creativeItch ?? 0.38) * 100).rounded())
        let debtPct = Int(((ins?.curiosityDebt ?? 0.42) * 100).rounded())
        let satPct = Int(((ins?.socialSaturation ?? 0.30) * 100).rounded())

        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("\(agentName)'s Inner Drives")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.faint)
                    .textCase(.uppercase)
                Spacer()
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    Task { await hub.triggerDmnWander() }
                } label: {
                    Text(hub.isExploring ? "…" : "DMN Drift")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color(hex: 0xC4B5FD))
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(Color(hex: 0x8B5CF6).opacity(0.16), in: Capsule())
                }
                .disabled(hub.isExploring)
            }

            if let texture = ins?.feltTexture, !texture.isEmpty {
                Text(texture)
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            }

            let energyPct = Int(((ins?.energy ?? 0.78) * 100).rounded())
            let comfortPct = Int(((ins?.comfortWarmth ?? 0.55) * 100).rounded())
            let staminaVal = ins?.stamina ?? 1.0
            VStack(spacing: 8) {
                driveMeterRow(
                    label: String(format: "Energy (%@ · %.2f× stamina)", ins?.energyState ?? "charged", staminaVal),
                    pct: energyPct,
                    color: energyPct <= 25 ? Color(hex: 0xFB7185) : Color(hex: 0x10B981)
                )
                driveMeterRow(
                    label: "Comfort Warmth",
                    pct: comfortPct,
                    color: Color(hex: 0xF59E0B)
                )
                driveMeterRow(
                    label: "Boredom",
                    pct: boredomPct,
                    color: boredomPct >= 70 ? Color(hex: 0xF97316) : Color(hex: 0xFBBF24)
                )
                driveMeterRow(label: "Creative Itch", pct: itchPct, color: Color(hex: 0x38BDF8))
                driveMeterRow(label: "Curiosity Debt", pct: debtPct, color: Color(hex: 0xA78BFA))
                driveMeterRow(label: "Social Saturation", pct: satPct, color: Color(hex: 0x34D399))
            }

            if let muscles = ins?.muscleStrengths, !muscles.isEmpty {
                let orderedKeys = ["studio", "curiosity", "social", "reflection", "comfort"]
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(orderedKeys, id: \.self) { key in
                            if let val = muscles[key] {
                                Text(String(format: "%@ %.2f×", key, val))
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(val >= 1.1 ? Color(hex: 0x6EE7B7) : (val < 0.9 ? Color(hex: 0xFCD34D) : SubcoreTheme.secondary))
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4)
                                    .background(SubcoreTheme.elevated, in: Capsule())
                            }
                        }
                    }
                }
                .padding(.top, 2)
            }

            if let mv = memoryVitality, mv.totalTraces > 0 {
                HStack(spacing: 10) {
                    Text("Memory: \(mv.vividCount) vivid · \(mv.blurredCount) fading · \(mv.fadedCount) forgotten")
                        .font(.caption2)
                        .foregroundStyle(SubcoreTheme.faint)
                    Spacer()
                    if mv.reconsolidationsTotal > 0 {
                        Text("\(mv.reconsolidationsTotal) recalled")
                            .font(.caption2)
                            .foregroundStyle(SubcoreTheme.faint)
                    }
                }
                .padding(.top, 2)
            }

            let threads = (dmn?.activeThreads ?? []) + (dmn?.evolvedThreads ?? [])
            if !threads.isEmpty {
                Divider().overlay(SubcoreTheme.hairline)
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(threads.prefix(3)) { thread in
                        VStack(alignment: .leading, spacing: 3) {
                            HStack {
                                Text(thread.slug.replacingOccurrences(of: "-", with: " "))
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(SubcoreTheme.fg)
                                Spacer()
                                Text(thread.status == "evolved" ? "changed mind" : "\(Int((thread.conviction * 100).rounded()))%")
                                    .font(.caption2)
                                    .foregroundStyle(thread.status == "evolved" ? Color(hex: 0xC4B5FD) : SubcoreTheme.faint)
                            }
                            Text(thread.thesis)
                                .font(.caption)
                                .foregroundStyle(SubcoreTheme.secondary)
                        }
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
                    }
                }
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var brainAndMonologueCard: some View {
        let entries = monologue?.recentEntries ?? []
        let activeOrgans = Set(hub.recentActivations.prefix(6).map { $0.organ })
        let organs: [(String, String, Color)] = [
            ("thalamus", "Thalamus", Color(hex: 0x60A5FA)),
            ("voiceprint", "Voiceprint", Color(hex: 0x38BDF8)),
            ("insula", "Insula", Color(hex: 0xF59E0B)),
            ("working_memory", "WorkMem", Color(hex: 0x34D399)),
            ("associative", "Assoc", Color(hex: 0xA78BFA)),
            ("amygdala", "Amygdala", Color(hex: 0xF472B6)),
            ("dmn", "DMN", Color(hex: 0x818CF8)),
            ("monologue", "Inner", Color(hex: 0x2DD4BF)),
            ("cortex", "Cortex", Color(hex: 0x3B76FF)),
        ]

        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("\(agentName)'s Inner Monologue & Brain")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.faint)
                    .textCase(.uppercase)
                Spacer()
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    Task { await hub.triggerMonologueThink() }
                } label: {
                    Text(hub.isExploring ? "…" : "Think")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color(hex: 0x5EEAD4))
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(Color(hex: 0x14B8A6).opacity(0.16), in: Capsule())
                }
                .disabled(hub.isExploring)
            }

            // Live organ pulse pills
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 84), spacing: 6)], spacing: 6) {
                ForEach(organs, id: \.0) { key, title, tint in
                    let hot = activeOrgans.contains(key)
                    HStack(spacing: 5) {
                        Circle()
                            .fill(hot ? tint : tint.opacity(0.28))
                            .frame(width: 7, height: 7)
                            .shadow(color: hot ? tint.opacity(0.85) : .clear, radius: 4)
                        Text(title)
                            .font(.caption2.weight(hot ? .semibold : .regular))
                            .foregroundStyle(hot ? SubcoreTheme.fg : SubcoreTheme.secondary)
                            .lineLimit(1)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 6)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(
                        hot ? tint.opacity(0.14) : SubcoreTheme.elevated,
                        in: RoundedRectangle(cornerRadius: 9, style: .continuous)
                    )
                }
            }

            if let latest = hub.recentActivations.first {
                Text("[\(latest.organ)] \(latest.label) — \(latest.detail)")
                    .font(.caption2)
                    .foregroundStyle(SubcoreTheme.secondary)
                    .lineLimit(2)
            }

            HStack(spacing: 12) {
                Text("Engrams: \(associative?.totalEngrams ?? 0)")
                    .font(.caption2)
                    .foregroundStyle(SubcoreTheme.faint)
                Text("Voices: \(associative?.knownSpeakers.count ?? 0)")
                    .font(.caption2)
                    .foregroundStyle(SubcoreTheme.faint)
                Spacer()
                if let topic = workingMemory?.activeTopic, !topic.isEmpty {
                    Text(topic)
                        .font(.caption2)
                        .foregroundStyle(SubcoreTheme.secondary)
                        .lineLimit(1)
                }
            }

            Divider().overlay(SubcoreTheme.hairline)

            if entries.isEmpty {
                Text("Quiet private pocket — zero social pressure. Tap Think to peek into local 3B inner thoughts.")
                    .font(.caption)
                    .foregroundStyle(SubcoreTheme.secondary)
            } else {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(entries.prefix(4), id: \.stableId) { entry in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Text(entry.actedOn ? "acted · \(entry.impulseAction ?? "yes")" : (entry.impulseAction.map { "held · \($0)" } ?? entry.kind))
                                    .font(.caption2.weight(.semibold))
                                    .foregroundStyle(entry.actedOn ? Color(hex: 0x34D399) : Color(hex: 0x5EEAD4))
                                Spacer()
                                Text(entry.driveContext)
                                    .font(.caption2)
                                    .foregroundStyle(SubcoreTheme.faint)
                                    .lineLimit(1)
                            }
                            Text(entry.content)
                                .font(.caption)
                                .italic()
                                .foregroundStyle(SubcoreTheme.fg.opacity(0.9))
                        }
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
                    }
                }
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

    private var curiosityAndSandboxCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Curiosity & Sandbox")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.faint)
                    .textCase(.uppercase)
                Spacer()
                HStack(spacing: 8) {
                    Button {
                        Task { await hub.triggerCuriosityForage(topic: nil, mode: "sandbox_tinker") }
                    } label: {
                        Text("Tinker")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(Color(hex: 0x6EE7B7))
                            .padding(.horizontal, 10)
                            .padding(.vertical, 5)
                            .background(Color(hex: 0x10B981).opacity(0.16), in: Capsule())
                    }
                    .disabled(hub.isExploring)

                    Button {
                        Task { await hub.triggerCuriosityForage(topic: nil, mode: nil) }
                    } label: {
                        Text(hub.isExploring ? "…" : "Explore")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(Color(hex: 0x8AB4FF))
                            .padding(.horizontal, 10)
                            .padding(.vertical, 5)
                            .background(SubcoreTheme.accent.opacity(0.16), in: Capsule())
                    }
                    .disabled(hub.isExploring)
                }
            }

            if let sr = socialRhythm, !sr.peakHours.isEmpty {
                let peaks = sr.peakHours.map { String(format: "%02d:00", $0) }.joined(separator: ", ")
                Text("Social rhythm peaks: \(peaks) · \(curiosity?.notebookEntries ?? 0) notebook notes")
                    .font(.caption)
                    .foregroundStyle(SubcoreTheme.secondary)
            }

            let artifacts = (curiosity?.sandboxArtifacts ?? []).filter { $0.isPlayable }
            if !artifacts.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(artifacts.prefix(6)) { art in
                            if let url = hub.resolvedAssetURL(art.previewUrl) {
                                Button {
                                    activeSandbox = SandboxTarget(title: art.filename, url: url)
                                } label: {
                                    Label(art.filename, systemImage: "play.fill")
                                        .font(.caption.weight(.medium))
                                        .foregroundStyle(Color(hex: 0x6EE7B7))
                                        .padding(.horizontal, 11)
                                        .padding(.vertical, 7)
                                        .background(SubcoreTheme.elevated, in: Capsule())
                                        .overlay(Capsule().stroke(Color(hex: 0x10B981).opacity(0.30), lineWidth: 1))
                                }
                            }
                        }
                    }
                }
            }

            let exps = curiosity?.recentExperiences ?? []
            if exps.isEmpty {
                Text("No independent finds yet — tap Explore or Tinker.")
                    .font(.footnote)
                    .foregroundStyle(SubcoreTheme.secondary)
            } else {
                ForEach(exps.prefix(3), id: \.stableId) { ex in
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text((ex.mode ?? ex.source).replacingOccurrences(of: "_", with: " ").uppercased())
                                .font(.caption2.monospaced())
                                .foregroundStyle(SubcoreTheme.faint)
                            Spacer()
                            Text(ex.sharedAt == nil ? "pocketed" : "shared")
                                .font(.caption2.monospaced())
                                .foregroundStyle(ex.sharedAt == nil ? Color(hex: 0x6EA2FF) : SubcoreTheme.faint)
                        }

                        if let imgPath = ex.imageUrl, let imgUrl = hub.resolvedAssetURL(imgPath) {
                            AsyncImage(url: imgUrl) { image in
                                image.resizable().scaledToFill()
                            } placeholder: {
                                Color.white.opacity(0.04)
                            }
                            .frame(height: 130)
                            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                        }

                        Text(ex.title)
                            .font(.subheadline.weight(.medium))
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
                    .padding(11)
                    .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 12))
                }
            }
        }
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
    }

    private var thalamusCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Thalamus Fusion")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(SubcoreTheme.faint)
                    .textCase(.uppercase)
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
                        Text(focus.uppercased())
                            .font(.caption2.weight(.semibold))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(SubcoreTheme.accent.opacity(0.18), in: Capsule())
                            .foregroundStyle(Color(hex: 0x8AB4FF))
                    }
                }
            }

            let deltas = thalamus?.topSalience ?? []
            if deltas.isEmpty {
                Text("No active prediction errors — baselines steady.")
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

    private var biometricsCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Live Signals")
                .font(.caption.weight(.semibold))
                .foregroundStyle(SubcoreTheme.faint)
                .textCase(.uppercase)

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

    private var plasticityCard: some View {
        let open = !(state?.plasticityLocked ?? false)
        return HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text("Adaptive learning")
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(SubcoreTheme.fg)
                Text(open ? "\(policy?.learnedHours ?? 0)h circadian rhythm modeled" : "Weights frozen (baseline protected)")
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
