import SwiftUI

/// Theme-aware color tokens for the unison-shifting Flow Studio cards.
/// Dark Mode preserves the smoked-glass neon aesthetic; Light Mode shifts to
/// luminous frosted opal glass with rich jewel-toned waves and crystal orb highlights.
struct FlowStudioPalette {
    let hue: Double
    let isLight: Bool

    var title: Color { isLight ? SubcoreTheme.fg : Color(hex: 0xF7F8FC) }
    var secondary: Color { isLight ? SubcoreTheme.secondary : Color.white.opacity(0.50) }
    var phase: Color { isLight ? Color(hex: 0x1E2534, opacity: 0.90) : Color(hex: 0xE8EEFC, opacity: 0.84) }
    var phaseShadow: Color { isLight ? Color.white.opacity(0.85) : Color(hex: 0x05060C, opacity: 0.85) }
    var chevronIcon: Color { isLight ? SubcoreTheme.fg.opacity(0.68) : Color.white.opacity(0.72) }
    var chevronFill: Color { isLight ? Color.white.opacity(0.72) : Color.white.opacity(0.06) }
    var chevronStroke: Color {
        isLight ? FlowStudioCard.hslColor(hue, s: 0.56, b: 0.72, a: 0.30) : Color.white.opacity(0.10)
    }
    var divider: Color { isLight ? SubcoreTheme.hairline : Color.white.opacity(0.08) }
    var accentFallback: Color {
        isLight ? FlowStudioCard.hslColor(hue, s: 0.84, b: 0.68) : FlowStudioCard.hslColor(hue, s: 0.86, b: 0.96)
    }
    var cardShadow: Color {
        isLight ? FlowStudioCard.hslColor(hue, s: 0.76, b: 0.70, a: 0.16) : FlowStudioCard.hslColor(hue, s: 0.92, b: 0.78, a: 0.14)
    }
    var stepDotShadow: Color {
        isLight ? FlowStudioCard.hslColor(hue, s: 0.84, b: 0.72, a: 0.42) : FlowStudioCard.hslColor(hue, s: 0.95, b: 0.95, a: 0.85)
    }
    var haltForeground: Color { isLight ? Color(hex: 0xC8323B) : Color(hex: 0xF8AFAF, opacity: 0.88) }
    var haltFill: Color { isLight ? Color(hex: 0xE11D48, opacity: 0.08) : Color.white.opacity(0.05) }
    var haltStroke: Color { isLight ? Color(hex: 0xE11D48, opacity: 0.24) : Color.white.opacity(0.11) }

    var borderColors: [Color] {
        if isLight {
            return [
                FlowStudioCard.hslColor(hue, s: 0.72, b: 0.70, a: 0.44),
                FlowStudioCard.hslColor(hue, s: 0.56, b: 0.78, a: 0.18),
                FlowStudioCard.hslColor(hue, s: 0.72, b: 0.68, a: 0.34),
            ]
        }
        return [
            FlowStudioCard.hslColor(hue, s: 0.85, b: 0.92, a: 0.44),
            FlowStudioCard.hslColor(hue, s: 0.80, b: 0.72, a: 0.14),
            FlowStudioCard.hslColor(hue, s: 0.85, b: 0.92, a: 0.34),
        ]
    }

    func stepDot(isLatest: Bool) -> Color {
        isLight
            ? FlowStudioCard.hslColor(hue, s: 0.86, b: 0.70, a: isLatest ? 1.0 : 0.42)
            : FlowStudioCard.hslColor(hue, s: 0.90, b: 0.96, a: isLatest ? 1.0 : 0.42)
    }

    func stepText(isLatest: Bool) -> Color {
        isLight
            ? (isLatest ? SubcoreTheme.fg : SubcoreTheme.secondary)
            : (isLatest ? Color(hex: 0xF8F9FC) : Color.white.opacity(0.66))
    }
}

/// Native SwiftUI recreation of the unison-shifting AI Flow State card:
/// - Single unified hue breathing smoothly across cobalt -> cyan -> violet -> magenta -> coral
/// - Dotted harmonic wave mesh + luminous silk crests behind smoked-glass (Dark) or frosted-opal (Light) scrim
/// - Glass orb housing Lissajous plasma ribbons + crossing silk waves + agent PFP badge
/// - Zero monospace telemetry or status badges; clean expandable step trace with tucked Pause control
struct FlowStudioCard: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    let studio: StudioLoopStatus
    let avatarURL: URL?
    var cardId: String? = nil
    var hueStops: [Double] = FlowStudioCard.unisonHueStops
    let onPause: () -> Void

    @State private var expanded = false

    static let unisonHueStops: [Double] = [206, 188, 258, 308, 16, 206]

    /// Curated, well-separated hue-breathing bands (~55–65° apart around the hue wheel)
    /// so simultaneously active agents in group chats stay visually distinct at all times.
    static let agentPaletteBands: [[Double]] = [
        [204, 186, 224, 204], // Cobalt / Cyan
        [268, 248, 292, 268], // Violet / Orchid
        [12, 354, 30, 12],    // Coral / Rose
        [156, 138, 174, 156], // Emerald / Teal
        [318, 298, 338, 318], // Magenta / Berry
        [40, 26, 54, 40],     // Amber / Gold
    ]

    /// Stable FNV-1a 64-bit hash + SplitMix64 avalanche finalizer so even adjacent IDs
    /// (e.g. "agent-a" vs "agent-b") spread widely across phase offsets and palette slots.
    static func stableHash(_ seed: String) -> UInt64 {
        var hash: UInt64 = 14695981039346656037
        for byte in seed.utf8 {
            hash ^= UInt64(byte)
            hash &*= 1099511628211
        }
        hash ^= hash >> 30
        hash &*= 0xbf58476d1ce4e5b9
        hash ^= hash >> 27
        hash &*= 0x94d049bb133111eb
        hash ^= hash >> 31
        return hash
    }

    /// Deterministic wave time offset (seconds) seeded from an agent/card ID so multiple cards never animate in lockstep.
    static func phaseOffset(for seed: String?) -> Double {
        guard let seed, !seed.isEmpty else { return 0 }
        return Double(stableHash(seed) % 2300) / 100.0
    }

    private static func accentHueDegrees(from hexString: String?) -> Double? {
        guard let hexString else { return nil }
        let cleaned = hexString
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "#", with: "")
        guard cleaned.count == 6, let val = UInt32(cleaned, radix: 16) else { return nil }
        let color = UIColor(
            red: CGFloat((val >> 16) & 0xFF) / 255.0,
            green: CGFloat((val >> 8) & 0xFF) / 255.0,
            blue: CGFloat(val & 0xFF) / 255.0,
            alpha: 1
        )
        var h: CGFloat = 0, s: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        guard color.getHue(&h, saturation: &s, brightness: &b, alpha: &a), s >= 0.25 else {
            return nil
        }
        return Double(h) * 360.0
    }

    private static func nearestBandIndex(to hueDeg: Double) -> Int {
        var bestIdx = 0
        var bestDist = 360.0
        for (idx, band) in agentPaletteBands.enumerated() {
            let center = band[0]
            let raw = abs(hueDeg - center).truncatingRemainder(dividingBy: 360.0)
            let dist = min(raw, 360.0 - raw)
            if dist < bestDist {
                bestDist = dist
                bestIdx = idx
            }
        }
        return bestIdx
    }

    /// Assigns collision-free per-agent palette bands for a group chat roster.
    /// Prefers each agent's own accent hue band when unclaimed, and probes deterministically
    /// to an unused band when multiple agents share a similar/default accent.
    static func distinctPaletteMap(for participants: [(id: String, accentHex: String?)]) -> [String: [Double]] {
        let sorted = participants.sorted { $0.id < $1.id }
        var usedBands = Set<Int>()
        var result: [String: [Double]] = [:]
        let count = agentPaletteBands.count

        for entry in sorted {
            let preferred: Int
            if let hue = accentHueDegrees(from: entry.accentHex) {
                preferred = nearestBandIndex(to: hue)
            } else {
                preferred = Int(stableHash(entry.id) % UInt64(count))
            }

            let chosen: Int
            if !usedBands.contains(preferred) {
                chosen = preferred
            } else if usedBands.count < count {
                let hashStart = Int(stableHash(entry.id) % UInt64(count))
                var probe = hashStart
                for step in 0..<count {
                    let candidate = (hashStart + step) % count
                    if !usedBands.contains(candidate) {
                        probe = candidate
                        break
                    }
                }
                chosen = probe
            } else {
                chosen = Int(stableHash(entry.id) % UInt64(count))
            }

            usedBands.insert(chosen)
            result[entry.id] = agentPaletteBands[chosen]
        }
        return result
    }

    /// Fallback single-agent palette band when no room roster map is available.
    static func paletteStops(for agentId: String?, accentHex: String? = nil) -> [Double] {
        if let hue = accentHueDegrees(from: accentHex) {
            return agentPaletteBands[nearestBandIndex(to: hue)]
        }
        guard let agentId, !agentId.isEmpty else { return unisonHueStops }
        return agentPaletteBands[Int(stableHash(agentId) % UInt64(agentPaletteBands.count))]
    }

    static func sampleHue(at t: Double, stops: [Double] = unisonHueStops) -> Double {
        guard stops.count >= 2 else { return stops.first ?? 206 }
        let cycle = 28.0
        let phase01 = (t.truncatingRemainder(dividingBy: cycle) + cycle).truncatingRemainder(dividingBy: cycle) / cycle
        let n = Double(stops.count - 1)
        let scaled = phase01 * n
        let i = min(stops.count - 2, max(0, Int(scaled)))
        let f = scaled - Double(i)
        let s = f * f * (3.0 - 2.0 * f)
        let h0 = stops[i]
        let h1 = stops[i + 1]
        var diff = h1 - h0
        if diff > 180 { diff -= 360 }
        if diff < -180 { diff += 360 }
        let out = (h0 + diff * s).truncatingRemainder(dividingBy: 360)
        return out < 0 ? out + 360 : out
    }

    static func hslColor(_ hueDeg: Double, s: Double, b: Double, a: Double = 1.0) -> Color {
        Color(hue: hueDeg / 360.0, saturation: s, brightness: b, opacity: a)
    }

    /// Resolves a concise, task-first title for compact Studio cards.
    /// Prefers an explicit non-generic title, then falls back to goal, live phase, or last note.
    static func resolvedTaskTitle(
        title: String?,
        goal: String?,
        phase: String?,
        lastNote: String?
    ) -> String {
        let normalize: (String?) -> String = { raw in
            guard let raw, !raw.isEmpty else { return "" }
            return raw.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        }
        let cleanTitle = normalize(title)
        if !cleanTitle.isEmpty && cleanTitle.lowercased() != "creative studio" {
            return cleanTitle
        }
        let cleanGoal = normalize(goal)
        if !cleanGoal.isEmpty { return cleanGoal }
        let cleanPhase = normalize(phase)
        if !cleanPhase.isEmpty { return cleanPhase }
        let cleanNote = normalize(lastNote)
        if !cleanNote.isEmpty { return cleanNote }
        return "Creative Studio"
    }

    private func compactElapsed(since isoString: String?) -> String? {
        guard let start = RelativeTimeFormatter.parseISO(isoString) else { return nil }
        let secs = max(0, Int(Date().timeIntervalSince(start)))
        let m = secs / 60
        if m >= 60 {
            return "\(m / 60)h \(m % 60)m"
        }
        return m > 0 ? "\(m)m" : "\(secs)s"
    }

    var body: some View {
        let isLight = colorScheme == .light
        let isAnimating = !reduceMotion && scenePhase == .active
        let titleText = Self.resolvedTaskTitle(
            title: studio.title,
            goal: studio.goal,
            phase: studio.phase,
            lastNote: studio.lastNote
        )
        let phaseText = (studio.phase?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false)
            ? studio.phase!
            : (studio.lastNote ?? "Working in studio…")
        let steps = studio.recentSteps ?? []

        let elapsedText = compactElapsed(since: studio.startedAt)
        let phaseOffset = Self.phaseOffset(for: cardId ?? studio.title)
        let staticHue = Self.sampleHue(at: Date().timeIntervalSinceReferenceDate + phaseOffset, stops: hueStops)
        let palette = FlowStudioPalette(hue: staticHue, isLight: isLight)

        // VStack drives the exact compact height (fits only the task title + tight padding);
        // TimelineView is isolated strictly inside the leaf orb/wave Canvas views so
        // ScrollView safeAreaInset layout NEVER re-evaluates on animation frames.
        VStack(alignment: .leading, spacing: expanded ? 9 : 0) {
            HStack(alignment: .center, spacing: expanded ? 10 : 8) {
                FlowStudioOrb(
                    size: expanded ? 38 : 22,
                    avatarURL: expanded ? avatarURL : nil,
                    avatarSize: expanded ? 15 : nil,
                    fallbackTint: palette.accentFallback,
                    isLight: isLight,
                    isAnimating: isAnimating,
                    hueStops: hueStops,
                    phaseOffset: phaseOffset
                )

                VStack(alignment: .leading, spacing: expanded ? 2 : 0) {
                    HStack(spacing: 6) {
                        Text(titleText)
                            .font(.system(size: expanded ? 13.5 : 12, weight: .semibold))
                            .foregroundStyle(palette.title)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        if let elapsed = elapsedText {
                            Text(elapsed)
                                .font(.system(size: 10.5, weight: .regular))
                                .foregroundStyle(palette.secondary)
                                .fixedSize()
                        }
                    }

                    if expanded {
                        Text(phaseText)
                            .font(.system(size: 12, weight: .regular))
                            .foregroundStyle(palette.phase)
                            .lineLimit(6)
                            .shadow(color: palette.phaseShadow, radius: isLight ? 2 : 4, y: isLight ? 0 : 1)
                    }
                }

                Spacer(minLength: 4)

                Image(systemName: expanded ? "chevron.down" : "chevron.up")
                    .font(.system(size: expanded ? 10.5 : 9.5, weight: .semibold))
                    .foregroundStyle(palette.chevronIcon)
                    .frame(width: expanded ? 24 : 20, height: expanded ? 24 : 20)
                    .background(palette.chevronFill, in: Circle())
                    .overlay(Circle().stroke(palette.chevronStroke, lineWidth: 1))
            }
            .contentShape(Rectangle())
            .onTapGesture {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                withAnimation(.spring(response: 0.32, dampingFraction: 0.82)) {
                    expanded.toggle()
                }
            }

            if expanded {
                VStack(alignment: .leading, spacing: 8) {
                    Rectangle()
                        .fill(palette.divider)
                        .frame(height: 0.5)

                    if !steps.isEmpty {
                        ForEach(Array(steps.suffix(5).enumerated()), id: \.element.id) { idx, entry in
                            let isLatest = idx == min(steps.count, 5) - 1
                            HStack(alignment: .center, spacing: 9) {
                                Circle()
                                    .fill(palette.stepDot(isLatest: isLatest))
                                    .frame(width: isLatest ? 6.5 : 5, height: isLatest ? 6.5 : 5)
                                    .shadow(
                                        color: isLatest ? palette.stepDotShadow : .clear,
                                        radius: 5
                                    )
                                Text(entry.phase)
                                    .font(.system(size: 12, weight: isLatest ? .medium : .regular))
                                    .foregroundStyle(palette.stepText(isLatest: isLatest))
                                    .lineLimit(2)
                            }
                        }
                    }

                    HStack {
                        Spacer()
                        Button {
                            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                            onPause()
                        } label: {
                            Text("Halt build")
                                .font(.system(size: 11.5, weight: .medium))
                                .foregroundStyle(palette.haltForeground)
                                .padding(.horizontal, 12)
                                .padding(.vertical, 5)
                                .background(palette.haltFill, in: Capsule())
                                .overlay(Capsule().stroke(palette.haltStroke, lineWidth: 1))
                        }
                    }
                    .padding(.top, 2)
                }
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
        .padding(.horizontal, 11)
        .padding(.top, expanded ? 10 : 6)
        .padding(.bottom, 20)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            FlowStudioWaveBackground(
                isLight: isLight,
                compact: !expanded,
                isAnimating: isAnimating,
                hueStops: hueStops,
                phaseOffset: phaseOffset
            )
        }
        .clipShape(UnevenRoundedRectangle(topLeadingRadius: 18, bottomLeadingRadius: 0, bottomTrailingRadius: 0, topTrailingRadius: 18, style: .continuous))
        .overlay {
            FlowStudioBorderOverlay(
                shape: UnevenRoundedRectangle(topLeadingRadius: 18, bottomLeadingRadius: 0, bottomTrailingRadius: 0, topTrailingRadius: 18, style: .continuous),
                isLight: isLight,
                isAnimating: isAnimating,
                hueStops: hueStops,
                phaseOffset: phaseOffset
            )
        }
        .shadow(color: palette.cardShadow, radius: 10, y: -2)
        .accessibilityElement(children: expanded ? .contain : .combine)
        .accessibilityHint(expanded ? "" : "Tap to view live studio steps")
    }
}

/// Slim single-row Studio card for Backchannel group chats.
/// Leads with the task title; tap to open the live step inspector sheet.
struct BackchannelFlowStudioCard: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    var cardId: String = ""
    let taskTitle: String
    let agentName: String
    var detailAccessibilityText: String? = nil
    let avatarURL: URL?
    let fallbackTint: Color
    var hueStops: [Double]? = nil
    let fullWidth: Bool
    var showsChevron: Bool = true
    let onTap: () -> Void

    var body: some View {
        let isLight = colorScheme == .light
        let isAnimating = !reduceMotion && scenePhase == .active
        let seed = cardId.isEmpty ? agentName : cardId
        let phaseOffset = FlowStudioCard.phaseOffset(for: seed)
        let resolvedStops = hueStops ?? FlowStudioCard.paletteStops(for: seed)
        let staticHue = FlowStudioCard.sampleHue(
            at: Date().timeIntervalSinceReferenceDate + phaseOffset,
            stops: resolvedStops
        )
        let palette = FlowStudioPalette(hue: staticHue, isLight: isLight)
        let cardShape = RoundedRectangle(cornerRadius: 13, style: .continuous)

        Button(action: onTap) {
            HStack(alignment: .center, spacing: 8) {
                FlowStudioOrb(
                    size: 24,
                    avatarURL: avatarURL,
                    avatarSize: 12,
                    fallbackTint: fallbackTint,
                    isLight: isLight,
                    isAnimating: isAnimating,
                    hueStops: resolvedStops,
                    phaseOffset: phaseOffset
                )

                Text(taskTitle)
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(palette.title)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .layoutPriority(1)

                Spacer(minLength: 4)

                Text(agentName)
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(palette.secondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .frame(maxWidth: 78, alignment: .trailing)

                if showsChevron {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 9.5, weight: .semibold))
                        .foregroundStyle(palette.chevronIcon)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .frame(width: fullWidth ? nil : 244, alignment: .leading)
            .frame(maxWidth: fullWidth ? .infinity : nil, alignment: .leading)
            .background {
                FlowStudioWaveBackground(
                    isLight: isLight,
                    compact: true,
                    isAnimating: isAnimating,
                    hueStops: resolvedStops,
                    phaseOffset: phaseOffset
                )
            }
            .clipShape(cardShape)
            .overlay {
                FlowStudioBorderOverlay(
                    shape: cardShape,
                    isLight: isLight,
                    isAnimating: isAnimating,
                    hueStops: resolvedStops,
                    phaseOffset: phaseOffset
                )
            }
            .shadow(color: palette.cardShadow, radius: isLight ? 4 : 5, y: 1.5)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(taskTitle), \(agentName)\(detailAccessibilityText.map { ", \($0)" } ?? "")")
        .accessibilityHint("Tap to view live studio steps")
    }
}

/// Animated Studio hero header used inside the Backchannel Studio inspection sheet.
struct BackchannelFlowStudioSheetHeader: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    var cardId: String = ""
    let title: String
    let agentName: String
    let statusBadge: String
    let bodyStatus: String
    let avatarURL: URL?
    let fallbackTint: Color
    var hueStops: [Double]? = nil
    let isActive: Bool

    var body: some View {
        let isLight = colorScheme == .light
        let isAnimating = isActive && !reduceMotion && scenePhase == .active
        let seed = cardId.isEmpty ? agentName : cardId
        let phaseOffset = FlowStudioCard.phaseOffset(for: seed)
        let resolvedStops = hueStops ?? FlowStudioCard.paletteStops(for: seed)
        let staticHue = FlowStudioCard.sampleHue(
            at: Date().timeIntervalSinceReferenceDate + phaseOffset,
            stops: resolvedStops
        )
        let palette = FlowStudioPalette(hue: staticHue, isLight: isLight)

        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: 11) {
                FlowStudioOrb(
                    size: 40,
                    avatarURL: avatarURL,
                    avatarSize: 16,
                    fallbackTint: fallbackTint,
                    isLight: isLight,
                    isAnimating: isAnimating,
                    hueStops: resolvedStops,
                    phaseOffset: phaseOffset
                )

                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(palette.title)
                        .lineLimit(2)
                    HStack(spacing: 6) {
                        Text(agentName)
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(palette.phase)
                        Text("·")
                            .font(.caption)
                            .foregroundStyle(palette.secondary)
                        Text(statusBadge)
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(palette.secondary)
                    }
                }

                Spacer(minLength: 0)
            }

            Text(bodyStatus)
                .font(.footnote)
                .foregroundStyle(palette.phase)
                .shadow(color: palette.phaseShadow, radius: isLight ? 2 : 4, y: isLight ? 0 : 1)
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            FlowStudioWaveBackground(
                isLight: isLight,
                compact: true,
                isAnimating: isAnimating,
                hueStops: resolvedStops,
                phaseOffset: phaseOffset
            )
        }
        .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay {
            FlowStudioBorderOverlay(
                shape: RoundedRectangle(cornerRadius: 18, style: .continuous),
                isLight: isLight,
                isAnimating: isAnimating,
                hueStops: resolvedStops,
                phaseOffset: phaseOffset
            )
        }
        .shadow(color: palette.cardShadow, radius: isLight ? 10 : 12, y: 2)
    }
}

/// Leaf-isolated iridescent border stroke that shifts smoothly in unison with the wave backdrop
/// without triggering layout passes on parent cards or scroll views.
private struct FlowStudioBorderOverlay<S: Shape>: View {
    let shape: S
    let isLight: Bool
    var isAnimating: Bool = true
    var hueStops: [Double] = FlowStudioCard.unisonHueStops
    var phaseOffset: Double = 0

    var body: some View {
        if isAnimating {
            TimelineView(.animation(minimumInterval: 1.0 / 6.0)) { timeline in
                stroke(at: timeline.date.timeIntervalSinceReferenceDate + phaseOffset)
            }
        } else {
            stroke(at: phaseOffset)
        }
    }

    private func stroke(at t: Double) -> some View {
        let palette = FlowStudioPalette(hue: FlowStudioCard.sampleHue(at: t, stops: hueStops), isLight: isLight)
        return shape.stroke(
            LinearGradient(colors: palette.borderColors, startPoint: .topLeading, endPoint: .bottomTrailing),
            lineWidth: 1
        )
    }
}

/// Reusable animated harmonic wave + smoked/frosted veil backdrop isolated in its own leaf TimelineView.
struct FlowStudioWaveBackground: View {
    let isLight: Bool
    var compact: Bool = false
    var isAnimating: Bool = true
    var hueStops: [Double] = FlowStudioCard.unisonHueStops
    var phaseOffset: Double = 0

    var body: some View {
        ZStack {
            if isAnimating {
                TimelineView(.animation(minimumInterval: 1.0 / 15.0)) { timeline in
                    let t = timeline.date.timeIntervalSinceReferenceDate + phaseOffset
                    waveBackdrop(at: t)
                }
            } else {
                waveBackdrop(at: phaseOffset)
            }

            if isLight {
                LinearGradient(
                    stops: [
                        .init(color: Color.white.opacity(0.64), location: 0.0),
                        .init(color: Color.white.opacity(0.42), location: 0.48),
                        .init(color: Color.white.opacity(0.22), location: 0.82),
                        .init(color: Color.white.opacity(0.32), location: 1.0),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )
            } else {
                LinearGradient(
                    stops: [
                        .init(color: Color(hex: 0x06070C, opacity: 0.68), location: 0.0),
                        .init(color: Color(hex: 0x06070C, opacity: 0.50), location: 0.55),
                        .init(color: Color(hex: 0x06070C, opacity: 0.30), location: 0.84),
                        .init(color: Color(hex: 0x06070C, opacity: 0.52), location: 1.0),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )
            }
        }
    }

    @ViewBuilder
    private func waveBackdrop(at t: Double) -> some View {
        let hue = FlowStudioCard.sampleHue(at: t, stops: hueStops)
        ZStack {
            if isLight {
                RadialGradient(
                    colors: [
                        FlowStudioCard.hslColor(hue, s: 0.24, b: 0.98, a: 0.44),
                        FlowStudioCard.hslColor(hue, s: 0.08, b: 0.99, a: 0.92),
                        Color(hex: 0xF8F9FC),
                    ],
                    center: UnitPoint(x: 0.5, y: 0.92),
                    startRadius: 8,
                    endRadius: compact ? 160 : 210
                )
            } else {
                RadialGradient(
                    colors: [
                        FlowStudioCard.hslColor(hue, s: 0.72, b: 0.24, a: 0.75),
                        Color(hex: 0x090A11),
                        Color(hex: 0x07070B),
                    ],
                    center: UnitPoint(x: 0.5, y: 0.92),
                    startRadius: 8,
                    endRadius: compact ? 155 : 200
                )
            }

            UnisonWaveCanvas(t: t, hue: hue, isLight: isLight, compact: compact)
                .blur(radius: isLight ? 1.15 : 1.6)
                .opacity(isLight ? 0.36 : 0.92)
        }
    }
}

/// Reusable glass Flow Orb with optional corner agent avatar badge.
struct FlowStudioOrb: View {
    let size: CGFloat
    let avatarURL: URL?
    let avatarSize: CGFloat?
    let fallbackTint: Color
    let isLight: Bool
    var isAnimating: Bool = true
    var hueStops: [Double] = FlowStudioCard.unisonHueStops
    var phaseOffset: Double = 0

    var body: some View {
        let staticHue = FlowStudioCard.sampleHue(
            at: Date().timeIntervalSinceReferenceDate + phaseOffset,
            stops: hueStops
        )
        ZStack(alignment: .bottomTrailing) {
            Group {
                if isAnimating {
                    TimelineView(.animation(minimumInterval: 1.0 / 15.0)) { timeline in
                        let t = timeline.date.timeIntervalSinceReferenceDate + phaseOffset
                        orbCore(t: t, hue: FlowStudioCard.sampleHue(at: t, stops: hueStops))
                    }
                } else {
                    orbCore(t: phaseOffset, hue: staticHue)
                }
            }
            .frame(width: size, height: size)
            .clipShape(Circle())
            .shadow(
                color: isLight
                    ? FlowStudioCard.hslColor(staticHue, s: 0.74, b: 0.74, a: 0.22)
                    : FlowStudioCard.hslColor(staticHue, s: 0.90, b: 0.86, a: 0.28),
                radius: isLight ? 7 : 8
            )

            if let badgeSize = avatarSize {
                AgentAvatarView(
                    url: avatarURL,
                    fallbackTint: fallbackTint,
                    size: badgeSize
                )
                .overlay(Circle().stroke(isLight ? Color.white : Color(hex: 0x080910), lineWidth: 1.5))
                .offset(x: 2, y: 2)
            }
        }
    }

    @ViewBuilder
    private func orbCore(t: Double, hue: Double) -> some View {
        ZStack {
            if isLight {
                Circle()
                    .fill(
                        RadialGradient(
                            colors: [
                                Color.white,
                                FlowStudioCard.hslColor(hue, s: 0.14, b: 0.97),
                                FlowStudioCard.hslColor(hue, s: 0.34, b: 0.90),
                            ],
                            center: UnitPoint(x: 0.30, y: 0.24),
                            startRadius: 1,
                            endRadius: size * 0.58
                        )
                    )
            } else {
                Circle()
                    .fill(
                        RadialGradient(
                            colors: [
                                Color.white.opacity(0.14),
                                Color(hex: 0x06070E, opacity: 0.96),
                            ],
                            center: UnitPoint(x: 0.32, y: 0.26),
                            startRadius: 1,
                            endRadius: size * 0.55
                        )
                    )
            }
            UnisonOrbCanvas(t: t, hue: hue, isLight: isLight)

            Circle()
                .strokeBorder(
                    isLight
                        ? FlowStudioCard.hslColor(hue, s: 0.72, b: 0.76, a: 0.44)
                        : FlowStudioCard.hslColor(hue, s: 0.82, b: 0.94, a: 0.34),
                    lineWidth: 1
                )
        }
    }
}

/// Dotted monochromatic harmonic wave field shifting slowly in unison.
private struct UnisonWaveCanvas: View {
    let t: Double
    let hue: Double
    let isLight: Bool
    var compact: Bool = false

    var body: some View {
        Canvas { ctx, size in
            let w = size.width
            let h = size.height
            let cols = 36
            let rows = 7
            let cy = h * (compact ? 0.62 : 0.66)
            let ampBase = h * (compact ? 0.32 : 0.30)

            // Additive blending washes out to white on light surfaces; use normal
            // blending with saturated jewel tones in Light Mode for crisp prism contrast.
            ctx.blendMode = isLight ? .normal : .plusLighter

            // Soft unified ambient bloom beneath the crest
            let bloomRect = CGRect(x: w * 0.05, y: cy - h * 0.45, width: w * 0.90, height: h * 0.90)
            let bloomColors: [Color] = isLight
                ? [
                    Color(hue: hue / 360.0, saturation: 0.68, brightness: 0.84, opacity: 0.14),
                    Color(hue: hue / 360.0, saturation: 0.58, brightness: 0.90, opacity: 0.05),
                    Color.clear,
                ]
                : [
                    Color(hue: hue / 360.0, saturation: 0.92, brightness: 0.85, opacity: 0.26),
                    Color(hue: hue / 360.0, saturation: 0.88, brightness: 0.65, opacity: 0.10),
                    Color.clear,
                ]
            ctx.fill(
                Path(ellipseIn: bloomRect),
                with: .radialGradient(
                    Gradient(colors: bloomColors),
                    center: CGPoint(x: w * 0.5, y: cy),
                    startRadius: 6,
                    endRadius: w * 0.48
                )
            )

            // Dotted harmonic particle mesh (batched into 3 opacity tiers per row: 21 fills instead of 252)
            let hueNorm = hue / 360.0
            let saturation = isLight ? 0.72 : 0.90
            for r in 0..<rows {
                let rn = Double(r) / Double(max(1, rows - 1))
                let depthPhase = rn * 2.2
                let centerWeight = max(0.0, 1.0 - abs(rn - 0.5) * 1.75)
                let brightness = isLight
                    ? (0.68 + 0.12 * (1.0 - centerWeight))
                    : (0.62 + 0.34 * centerWeight)
                let rowWeight = isLight ? (0.40 + 0.60 * centerWeight) : (0.35 + 0.65 * centerWeight)
                var tierPaths = (Path(), Path(), Path())

                for c in 0..<cols {
                    let xn = Double(c) / Double(cols - 1)
                    let x = xn * w
                    let env = pow(sin(xn * .pi), 1.6)
                    let wave1 = sin(xn * 6.4 - t * 1.35 + depthPhase * 0.6)
                    let wave2 = cos(xn * 10.6 + t * 0.85 - depthPhase * 1.05) * 0.42
                    let spread = (rn - 0.5) * ampBase * 1.18 * sin(xn * 4.2 + t * 0.72)
                    let y = cy + (wave1 * 0.74 + wave2 * 0.36) * ampBase * env + spread * env

                    let rad = 0.85 + 1.05 * env
                    let dotRect = CGRect(x: x - rad, y: y - rad, width: rad * 2, height: rad * 2)
                    if env < 0.33 {
                        tierPaths.0.addEllipse(in: dotRect)
                    } else if env < 0.70 {
                        tierPaths.1.addEllipse(in: dotRect)
                    } else {
                        tierPaths.2.addEllipse(in: dotRect)
                    }
                }

                let tierEnvs: (Double, Double, Double) = (0.18, 0.52, 0.90)
                let baseAlpha: (Double) -> Double = { e in
                    (isLight ? (0.08 + 0.32 * e) : (0.10 + 0.56 * e)) * rowWeight
                }
                ctx.fill(tierPaths.0, with: .color(Color(hue: hueNorm, saturation: saturation, brightness: brightness, opacity: baseAlpha(tierEnvs.0))))
                ctx.fill(tierPaths.1, with: .color(Color(hue: hueNorm, saturation: saturation, brightness: brightness, opacity: baseAlpha(tierEnvs.1))))
                ctx.fill(tierPaths.2, with: .color(Color(hue: hueNorm, saturation: saturation, brightness: brightness, opacity: baseAlpha(tierEnvs.2))))
            }

            // Two monochromatic silk crests
            let silks: [(s: Double, b: Double, a: Double, ph: Double, freq: Double, amp: Double, lw: Double)] = isLight
                ? [
                    (0.76, 0.68, 0.46, 0.0, 6.2, 0.90, 1.65),
                    (0.68, 0.74, 0.28, 1.4, 5.0, 0.72, 1.15),
                ]
                : [
                    (0.92, 0.98, 0.78, 0.0, 6.2, 0.90, 1.8),
                    (0.92, 0.84, 0.42, 1.4, 5.0, 0.72, 1.3),
                ]
            for s in silks {
                var path = Path()
                for i in 0...72 {
                    let xn = Double(i) / 72.0
                    let x = xn * w
                    let env = pow(sin(xn * .pi), 1.65)
                    let y = cy + sin(xn * s.freq - t * 1.4 + s.ph) * ampBase * s.amp * env
                    if i == 0 {
                        path.move(to: CGPoint(x: x, y: y))
                    } else {
                        path.addLine(to: CGPoint(x: x, y: y))
                    }
                }
                ctx.stroke(
                    path,
                    with: .color(Color(hue: hue / 360.0, saturation: s.s, brightness: s.b, opacity: s.a)),
                    lineWidth: s.lw
                )
            }
        }
    }
}

/// Luminous glass orb with unison Lissajous plasma ribbons + crossing silk waves + specular rim arcs.
private struct UnisonOrbCanvas: View {
    let t: Double
    let hue: Double
    let isLight: Bool

    var body: some View {
        Canvas { ctx, size in
            let w = size.width
            let h = size.height
            let cx = w / 2
            let cy = h / 2
            let r = min(w, h) * 0.44
            let subHue = (hue + 18).truncatingRemainder(dividingBy: 360)

            ctx.blendMode = isLight ? .normal : .plusLighter

            // Soft internal core glow
            let coreColors: [Color] = isLight
                ? [
                    Color(hue: hue / 360.0, saturation: 0.72, brightness: 0.78, opacity: 0.28),
                    Color(hue: subHue / 360.0, saturation: 0.64, brightness: 0.86, opacity: 0.12),
                    Color.clear,
                ]
                : [
                    Color(hue: hue / 360.0, saturation: 0.92, brightness: 0.95, opacity: 0.36),
                    Color(hue: subHue / 360.0, saturation: 0.88, brightness: 0.75, opacity: 0.16),
                    Color.clear,
                ]
            ctx.fill(
                Path(CGRect(origin: .zero, size: size)),
                with: .radialGradient(
                    Gradient(colors: coreColors),
                    center: CGPoint(x: cx, y: cy),
                    startRadius: 1,
                    endRadius: r * 1.05
                )
            )

            // Lissajous plasma petals
            let petals: [(a: Double, b: Double, d: Double, rot: Double, h: Double, s: Double, br: Double, alpha: Double, lw: Double)] = isLight
                ? [
                    (2, 3, 0.4, t * 0.65, hue, 0.88, 0.64, 0.84, 1.4),
                    (3, 2, 1.3, -t * 0.50, subHue, 0.80, 0.72, 0.62, 1.15),
                ]
                : [
                    (2, 3, 0.4, t * 0.65, hue, 0.90, 0.96, 0.72, 1.3),
                    (3, 2, 1.3, -t * 0.50, subHue, 0.90, 0.96, 0.54, 1.05),
                ]
            for p in petals {
                var path = Path()
                let cosR = cos(p.rot)
                let sinR = sin(p.rot)
                let breathe = 0.78 + 0.14 * sin(t * 1.5 + p.d)
                for i in 0...72 {
                    let th = (Double(i) / 72.0) * .pi * 2
                    let lx = sin(p.a * th + t * 0.75) * r * 0.72 * breathe
                    let ly = sin(p.b * th + p.d) * r * 0.72 * breathe
                    let rx = cx + lx * cosR - ly * sinR
                    let ry = cy + lx * sinR + ly * cosR
                    if i == 0 {
                        path.move(to: CGPoint(x: rx, y: ry))
                    } else {
                        path.addLine(to: CGPoint(x: rx, y: ry))
                    }
                }
                path.closeSubpath()
                ctx.stroke(
                    path,
                    with: .color(Color(hue: p.h / 360.0, saturation: p.s, brightness: p.br, opacity: p.alpha)),
                    lineWidth: p.lw
                )
            }

            // Crossing luminous silk waveforms across orb equator
            for k in 0..<2 {
                var path = Path()
                for i in 0...48 {
                    let u = Double(i) / 48.0
                    let x = (u * 2 - 1) * r * 1.02 + cx
                    let env = pow(sin(u * .pi), 1.45)
                    let y = cy + sin(u * 6.8 - t * 1.9 + Double(k) * 2.1) * r * (k == 0 ? 0.25 : 0.18) * env
                    if i == 0 {
                        path.move(to: CGPoint(x: x, y: y))
                    } else {
                        path.addLine(to: CGPoint(x: x, y: y))
                    }
                }
                let hUse = k == 0 ? hue : subHue
                let sat = isLight ? (k == 0 ? 0.90 : 0.80) : 0.90
                let brt = isLight ? (k == 0 ? 0.62 : 0.72) : (k == 0 ? 1.0 : 0.88)
                let alp = isLight ? (k == 0 ? 0.90 : 0.62) : (k == 0 ? 0.88 : 0.56)
                let lw = isLight ? (k == 0 ? 1.55 : 1.15) : (k == 0 ? 1.45 : 1.05)
                ctx.stroke(
                    path,
                    with: .color(Color(hue: hUse / 360.0, saturation: sat, brightness: brt, opacity: alp)),
                    lineWidth: lw
                )
            }

            // Specular rim glints
            for k in 0..<2 {
                let a0 = Angle(radians: t * (0.8 + Double(k) * 0.22) + Double(k) * .pi)
                let a1 = Angle(radians: a0.radians + 0.68)
                var arc = Path()
                arc.addArc(center: CGPoint(x: cx, y: cy), radius: r * 0.98, startAngle: a0, endAngle: a1, clockwise: false)
                ctx.stroke(
                    arc,
                    with: .color(
                        isLight
                            ? Color(hue: hue / 360.0, saturation: 0.82, brightness: 0.74, opacity: 0.54)
                            : Color(hue: hue / 360.0, saturation: 0.85, brightness: 0.98, opacity: 0.55)
                    ),
                    lineWidth: 1.0
                )
            }

            // Subtle upper-left crystal highlight in Light Mode
            if isLight {
                var glint = Path()
                glint.addArc(
                    center: CGPoint(x: cx, y: cy),
                    radius: r * 0.86,
                    startAngle: .degrees(205),
                    endAngle: .degrees(252),
                    clockwise: false
                )
                ctx.stroke(glint, with: .color(Color.white.opacity(0.76)), lineWidth: 1.35)
            }
        }
    }
}
