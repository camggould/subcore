import SwiftUI

struct VibeView: View {
    @EnvironmentObject var hub: HubClient

    private var policy: ModulationPolicy? { hub.snapshot?.policy }
    private var state: StateVector? { hub.snapshot?.state }
    private var tick: TelemetryTick? { hub.snapshot?.latestTick }
    private var thalamus: ThalamusSnapshot? { hub.snapshot?.thalamus }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 16) {
                    heroVibeCard
                    vibeMixCard
                    thalamusCard
                    biometricsCard
                    plasticityCard
                }
                .padding(16)
            }
            .background(SubcoreTheme.canvas.ignoresSafeArea())
            .navigationTitle("Vibe & Signals")
            .navigationBarTitleDisplayMode(.inline)
            .refreshable {
                await hub.refreshSnapshot()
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
