import SwiftUI

/// Native SwiftUI recreation of the smoked-glass unison-shifting AI Flow State card:
/// - Single unified hue breathing smoothly across cobalt -> cyan -> violet -> magenta -> coral
/// - Dotted harmonic wave mesh + luminous silk crests behind smoked-glass blur & darkening scrim
/// - Glass orb housing additive-blended Lissajous plasma ribbons + crossing silk waves + agent PFP badge
/// - Zero monospace telemetry or status badges; clean expandable step trace with tucked Pause control
struct FlowStudioCard: View {
    let studio: StudioLoopStatus
    let avatarURL: URL?
    let onPause: () -> Void

    @State private var expanded = false

    private static let hueStops: [Double] = [206, 188, 258, 308, 16, 206]

    static func sampleUnisonHue(at t: Double) -> Double {
        let cycle = 28.0
        let phase01 = (t.truncatingRemainder(dividingBy: cycle) + cycle).truncatingRemainder(dividingBy: cycle) / cycle
        let n = Double(Self.hueStops.count - 1)
        let scaled = phase01 * n
        let i = min(Self.hueStops.count - 2, max(0, Int(scaled)))
        let f = scaled - Double(i)
        let s = f * f * (3.0 - 2.0 * f)
        let h0 = Self.hueStops[i]
        let h1 = Self.hueStops[i + 1]
        var diff = h1 - h0
        if diff > 180 { diff -= 360 }
        if diff < -180 { diff += 360 }
        let out = (h0 + diff * s).truncatingRemainder(dividingBy: 360)
        return out < 0 ? out + 360 : out
    }

    static func hslColor(_ hueDeg: Double, s: Double, b: Double, a: Double = 1.0) -> Color {
        Color(hue: hueDeg / 360.0, saturation: s, brightness: b, opacity: a)
    }

    private static let isoFractional: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()

    private static let isoPlain: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime]
        return f
    }()

    private func compactElapsed(since isoString: String?) -> String? {
        guard let isoString else { return nil }
        let date = Self.isoFractional.date(from: isoString) ?? Self.isoPlain.date(from: isoString)
        guard let start = date else { return nil }
        let secs = max(0, Int(Date().timeIntervalSince(start)))
        let m = secs / 60
        if m >= 60 {
            return "\(m / 60)h \(m % 60)m"
        }
        return m > 0 ? "\(m)m" : "\(secs)s"
    }

    var body: some View {
        let titleText = (studio.title?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false)
            ? studio.title!
            : "Creative Studio"
        let phaseText = (studio.phase?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false)
            ? studio.phase!
            : (studio.lastNote ?? "Working in studio…")
        let steps = studio.recentSteps ?? []

        let elapsedText = compactElapsed(since: studio.startedAt)
        let staticHue = Self.sampleUnisonHue(at: Date().timeIntervalSinceReferenceDate)
        let accent = Self.hslColor(staticHue, s: 0.86, b: 0.96)
        let borderTop = Self.hslColor(staticHue, s: 0.85, b: 0.92, a: 0.44)
        let borderMid = Self.hslColor(staticHue, s: 0.80, b: 0.72, a: 0.14)
        let borderBot = Self.hslColor(staticHue, s: 0.85, b: 0.92, a: 0.34)

        // VStack drives the exact compact height (fits only the text + padding);
        // TimelineView is isolated strictly inside the leaf orb/wave Canvas views so
        // ScrollView safeAreaInset layout NEVER re-evaluates at 30 Hz.
        VStack(alignment: .leading, spacing: expanded ? 10 : 0) {
            HStack(alignment: .center, spacing: 10) {
                // Glass Flow Orb + the agent PFP badge (compact when peeking, full when expanded)
                ZStack(alignment: .bottomTrailing) {
                    ZStack {
                        Circle()
                            .fill(
                                RadialGradient(
                                    colors: [
                                        Color.white.opacity(0.14),
                                        Color(hex: 0x06070E, opacity: 0.96),
                                    ],
                                    center: UnitPoint(x: 0.32, y: 0.26),
                                    startRadius: 1,
                                    endRadius: expanded ? 22 : 14
                                )
                            )
                        TimelineView(.animation(minimumInterval: 1.0 / 15.0)) { timeline in
                            let t = timeline.date.timeIntervalSinceReferenceDate
                            UnisonOrbCanvas(t: t, hue: Self.sampleUnisonHue(at: t))
                        }
                    }
                    .frame(width: expanded ? 40 : 28, height: expanded ? 40 : 28)
                    .clipShape(Circle())
                    .overlay(
                        Circle()
                            .stroke(Self.hslColor(staticHue, s: 0.82, b: 0.94, a: 0.34), lineWidth: 1)
                    )
                    .shadow(color: Self.hslColor(staticHue, s: 0.90, b: 0.86, a: 0.28), radius: 8)

                    if expanded {
                        AgentAvatarView(
                            url: avatarURL,
                            fallbackTint: accent,
                            size: 16
                        )
                        .overlay(Circle().stroke(Color(hex: 0x080910), lineWidth: 1.5))
                        .offset(x: 2, y: 2)
                    }
                }

                VStack(alignment: .leading, spacing: expanded ? 2 : 0) {
                    HStack(spacing: 6) {
                        Text(titleText)
                            .font(.system(size: expanded ? 14 : 12.5, weight: .semibold))
                            .foregroundStyle(Color(hex: 0xF7F8FC))
                            .lineLimit(1)
                        if let elapsed = elapsedText {
                            Text(elapsed)
                                .font(.system(size: 11, weight: .regular))
                                .foregroundStyle(Color.white.opacity(0.50))
                        }
                    }

                    if expanded {
                        Text(phaseText)
                            .font(.system(size: 12, weight: .regular))
                            .foregroundStyle(Color(hex: 0xE8EEFC, opacity: 0.84))
                            .lineLimit(6)
                            .shadow(color: Color(hex: 0x05060C, opacity: 0.85), radius: 4, y: 1)
                    }
                }

                Spacer(minLength: 4)

                Image(systemName: expanded ? "chevron.down" : "chevron.up")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(Color.white.opacity(0.72))
                    .frame(width: 24, height: 24)
                    .background(Color.white.opacity(0.06), in: Circle())
                    .overlay(Circle().stroke(Color.white.opacity(0.10), lineWidth: 1))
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
                        .fill(Color.white.opacity(0.08))
                        .frame(height: 0.5)

                    if !steps.isEmpty {
                        ForEach(Array(steps.suffix(5).enumerated()), id: \.element.id) { idx, entry in
                            let isLatest = idx == min(steps.count, 5) - 1
                            HStack(alignment: .center, spacing: 9) {
                                Circle()
                                    .fill(Self.hslColor(staticHue, s: 0.90, b: 0.96, a: isLatest ? 1.0 : 0.42))
                                    .frame(width: isLatest ? 6.5 : 5, height: isLatest ? 6.5 : 5)
                                    .shadow(
                                        color: isLatest ? Self.hslColor(staticHue, s: 0.95, b: 0.95, a: 0.85) : .clear,
                                        radius: 5
                                    )
                                Text(entry.phase)
                                    .font(.system(size: 12, weight: isLatest ? .medium : .regular))
                                    .foregroundStyle(isLatest ? Color(hex: 0xF8F9FC) : Color.white.opacity(0.66))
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
                                .foregroundStyle(Color(hex: 0xF8AFAF, opacity: 0.88))
                                .padding(.horizontal, 12)
                                .padding(.vertical, 5)
                                .background(Color.white.opacity(0.05), in: Capsule())
                                .overlay(Capsule().stroke(Color.white.opacity(0.11), lineWidth: 1))
                        }
                    }
                    .padding(.top, 2)
                }
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
        .padding(.horizontal, 12)
        .padding(.top, expanded ? 11 : 8)
        .padding(.bottom, 22)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            ZStack {
                TimelineView(.animation(minimumInterval: 1.0 / 15.0)) { timeline in
                    let t = timeline.date.timeIntervalSinceReferenceDate
                    let hue = Self.sampleUnisonHue(at: t)
                    ZStack {
                        RadialGradient(
                            colors: [
                                Self.hslColor(hue, s: 0.72, b: 0.24, a: 0.75),
                                Color(hex: 0x090A11),
                                Color(hex: 0x07070B),
                            ],
                            center: UnitPoint(x: 0.5, y: 0.92),
                            startRadius: 8,
                            endRadius: 200
                        )

                        UnisonWaveCanvas(t: t, hue: hue)
                            .blur(radius: 1.6)
                            .opacity(0.92)
                    }
                }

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
        .clipShape(UnevenRoundedRectangle(topLeadingRadius: 20, bottomLeadingRadius: 0, bottomTrailingRadius: 0, topTrailingRadius: 20, style: .continuous))
        .overlay(
            UnevenRoundedRectangle(topLeadingRadius: 20, bottomLeadingRadius: 0, bottomTrailingRadius: 0, topTrailingRadius: 20, style: .continuous)
                .stroke(
                    LinearGradient(
                        colors: [borderTop, borderMid, borderBot],
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
                    ),
                    lineWidth: 1
                )
        )
        .shadow(color: Self.hslColor(staticHue, s: 0.92, b: 0.78, a: 0.14), radius: 12, y: -2)
    }
}

/// Dotted monochromatic harmonic wave field shifting slowly in unison.
private struct UnisonWaveCanvas: View {
    let t: Double
    let hue: Double

    var body: some View {
        Canvas { ctx, size in
            let w = size.width
            let h = size.height
            let cols = 36
            let rows = 7
            let cy = h * 0.66
            let ampBase = h * 0.30

            ctx.blendMode = .plusLighter

            // Soft unified ambient bloom beneath the crest
            let bloomRect = CGRect(x: w * 0.05, y: cy - h * 0.45, width: w * 0.90, height: h * 0.90)
            ctx.fill(
                Path(ellipseIn: bloomRect),
                with: .radialGradient(
                    Gradient(colors: [
                        Color(hue: hue / 360.0, saturation: 0.92, brightness: 0.85, opacity: 0.26),
                        Color(hue: hue / 360.0, saturation: 0.88, brightness: 0.65, opacity: 0.10),
                        Color.clear,
                    ]),
                    center: CGPoint(x: w * 0.5, y: cy),
                    startRadius: 6,
                    endRadius: w * 0.48
                )
            )

            // Dotted harmonic particle mesh
            for r in 0..<rows {
                let rn = Double(r) / Double(max(1, rows - 1))
                let depthPhase = rn * 2.2
                let centerWeight = max(0.0, 1.0 - abs(rn - 0.5) * 1.75)
                let brightness = 0.62 + 0.34 * centerWeight

                for c in 0..<cols {
                    let xn = Double(c) / Double(cols - 1)
                    let x = xn * w
                    let env = pow(sin(xn * .pi), 1.6)
                    let wave1 = sin(xn * 6.4 - t * 1.35 + depthPhase * 0.6)
                    let wave2 = cos(xn * 10.6 + t * 0.85 - depthPhase * 1.05) * 0.42
                    let spread = (rn - 0.5) * ampBase * 1.18 * sin(xn * 4.2 + t * 0.72)
                    let y = cy + (wave1 * 0.74 + wave2 * 0.36) * ampBase * env + spread * env

                    let alpha = (0.10 + 0.56 * env) * (0.35 + 0.65 * centerWeight)
                    let rad = 0.85 + 1.05 * env
                    let dotRect = CGRect(x: x - rad, y: y - rad, width: rad * 2, height: rad * 2)
                    ctx.fill(
                        Path(ellipseIn: dotRect),
                        with: .color(Color(hue: hue / 360.0, saturation: 0.90, brightness: brightness, opacity: alpha))
                    )
                }
            }

            // Two monochromatic silk crests
            let silks: [(b: Double, a: Double, ph: Double, freq: Double, amp: Double, lw: Double)] = [
                (0.98, 0.78, 0.0, 6.2, 0.90, 1.8),
                (0.84, 0.42, 1.4, 5.0, 0.72, 1.3),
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
                    with: .color(Color(hue: hue / 360.0, saturation: 0.92, brightness: s.b, opacity: s.a)),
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

    var body: some View {
        Canvas { ctx, size in
            let w = size.width
            let h = size.height
            let cx = w / 2
            let cy = h / 2
            let r = min(w, h) * 0.44
            let subHue = (hue + 18).truncatingRemainder(dividingBy: 360)

            ctx.blendMode = .plusLighter

            // Soft internal core glow
            ctx.fill(
                Path(CGRect(origin: .zero, size: size)),
                with: .radialGradient(
                    Gradient(colors: [
                        Color(hue: hue / 360.0, saturation: 0.92, brightness: 0.95, opacity: 0.36),
                        Color(hue: subHue / 360.0, saturation: 0.88, brightness: 0.75, opacity: 0.16),
                        Color.clear,
                    ]),
                    center: CGPoint(x: cx, y: cy),
                    startRadius: 1,
                    endRadius: r * 1.05
                )
            )

            // Lissajous plasma petals
            let petals: [(a: Double, b: Double, d: Double, rot: Double, h: Double, alpha: Double, lw: Double)] = [
                (2, 3, 0.4, t * 0.65, hue, 0.72, 1.3),
                (3, 2, 1.3, -t * 0.50, subHue, 0.54, 1.05),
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
                    with: .color(Color(hue: p.h / 360.0, saturation: 0.90, brightness: 0.96, opacity: p.alpha)),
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
                ctx.stroke(
                    path,
                    with: .color(Color(hue: hUse / 360.0, saturation: 0.90, brightness: k == 0 ? 1.0 : 0.88, opacity: k == 0 ? 0.88 : 0.56)),
                    lineWidth: k == 0 ? 1.45 : 1.05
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
                    with: .color(Color(hue: hue / 360.0, saturation: 0.85, brightness: 0.98, opacity: 0.55)),
                    lineWidth: 1.0
                )
            }
        }
    }
}
