import SwiftUI
import UIKit

struct BubbleColorPreset: Identifiable {
    let id: String
    let name: String
    let hex: String
}

enum SubcoreThemeMode: String, CaseIterable, Identifiable {
    case dark
    case light
    case system

    var id: String { rawValue }
    var label: String {
        switch self {
        case .dark: return "Dark"
        case .light: return "Light"
        case .system: return "System"
        }
    }

    var colorScheme: ColorScheme? {
        switch self {
        case .dark: return .dark
        case .light: return .light
        case .system: return nil
        }
    }
}

enum SubcoreTheme {
    private static func dynamic(dark: UInt32, darkAlpha: CGFloat = 1, light: UInt32, lightAlpha: CGFloat = 1) -> Color {
        Color(uiColor: UIColor { traits in
            let hex = traits.userInterfaceStyle == .light ? light : dark
            let alpha = traits.userInterfaceStyle == .light ? lightAlpha : darkAlpha
            return UIColor(
                red: CGFloat((hex >> 16) & 0xFF) / 255.0,
                green: CGFloat((hex >> 8) & 0xFF) / 255.0,
                blue: CGFloat(hex & 0xFF) / 255.0,
                alpha: alpha
            )
        })
    }

    static let darkCanvasHex: UInt32 = 0x0A0A0C
    static let lightCanvasHex: UInt32 = 0xFFFFFF
    static let canvas = dynamic(dark: darkCanvasHex, light: lightCanvasHex)
    static func canvasColor(for colorScheme: ColorScheme) -> Color {
        Color(hex: colorScheme == .light ? lightCanvasHex : darkCanvasHex)
    }
    static let surface = dynamic(dark: 0x111115, light: 0xF4F5F8)
    static let card = dynamic(dark: 0x141419, light: 0xF5F6F9)
    static let elevated = dynamic(dark: 0x1A1A22, light: 0xEEF0F4)
    static let composerSurface = dynamic(dark: 0x161720, darkAlpha: 0.96, light: 0xF5F6F9, lightAlpha: 0.98)
    static let floatingShadow = dynamic(dark: 0x000000, darkAlpha: 0.48, light: 0x0F172A, lightAlpha: 0.08)
    static let incomingBubble = dynamic(dark: 0x1D1D24, light: 0xECEEF3)
    static let chipFill = dynamic(dark: 0xFFFFFF, darkAlpha: 0.06, light: 0x0F172A, lightAlpha: 0.05)
    static let chipStroke = dynamic(dark: 0xFFFFFF, darkAlpha: 0.10, light: 0x0F172A, lightAlpha: 0.09)
    static let hairline = dynamic(dark: 0xFFFFFF, darkAlpha: 0.08, light: 0x0F172A, lightAlpha: 0.09)
    static let fg = dynamic(dark: 0xF2F2F5, light: 0x111318)
    static let secondary = dynamic(dark: 0x9A9AA3, light: 0x626978)
    static let faint = dynamic(dark: 0x676771, light: 0x8B92A1)
    static let accent = dynamic(dark: 0x3B76FF, light: 0x007AFF)
    static let unreadDot = dynamic(dark: 0x0A84FF, light: 0x007AFF)
    static let defaultAgentBubbleHex = "#0A84FF"

    static let bubblePresets: [BubbleColorPreset] = [
        BubbleColorPreset(id: "blue", name: "iMessage Blue", hex: "#0A84FF"),
        BubbleColorPreset(id: "indigo", name: "Indigo", hex: "#5E5CE6"),
        BubbleColorPreset(id: "emerald", name: "Emerald", hex: "#10B981"),
        BubbleColorPreset(id: "terracotta", name: "Terracotta", hex: "#D97757"),
        BubbleColorPreset(id: "coral", name: "Coral", hex: "#FF5E57"),
        BubbleColorPreset(id: "orchid", name: "Orchid", hex: "#BF5AF2"),
        BubbleColorPreset(id: "slate", name: "Slate", hex: "#2E2E38"),
    ]

    static func vibeColor(for mode: String) -> Color {
        switch mode {
        case "Worn Thin": return Color(hex: 0xD99B52)
        case "Locked In": return Color(hex: 0x3B76FF)
        case "Scattered": return Color(hex: 0xE5867A)
        case "Off-Beat": return Color(hex: 0x8B88F8)
        default: return Color(hex: 0xCBD5E1)
        }
    }

    static func vibeAssetName(for mode: String) -> String {
        switch mode {
        case "Worn Thin": return "vibe-worn-thin"
        case "Locked In": return "vibe-locked-in"
        case "Scattered": return "vibe-scattered"
        case "Off-Beat": return "vibe-off-beat"
        default: return "vibe-clear"
        }
    }

    static func emotionColor(for label: String?) -> Color {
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

    static func storyMoodColor(for hex: String?, default fallback: Color = Color(hex: 0x818CF8)) -> Color {
        switch hex?.uppercased() {
        case "#38BDF8": return Color(hex: 0x38BDF8)
        case "#F59E0B": return Color(hex: 0xF59E0B)
        case "#FB7185": return Color(hex: 0xFB7185)
        case "#A78BFA": return Color(hex: 0xA78BFA)
        default: return fallback
        }
    }
}

/// Shared card surface container (replaces repeated padding/background/stroke boilerplate across views).
private struct SubcoreCardModifier: ViewModifier {
    let cornerRadius: CGFloat
    let padding: CGFloat

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        content
            .padding(padding)
            .background(SubcoreTheme.card, in: shape)
            .overlay(shape.stroke(SubcoreTheme.hairline, lineWidth: 1))
    }
}

extension View {
    func subcoreCard(cornerRadius: CGFloat = 18, padding: CGFloat = 16) -> some View {
        modifier(SubcoreCardModifier(cornerRadius: cornerRadius, padding: padding))
    }
}

/// Theme-aware progressive blur and eased canvas gradient fade above chat composers.
/// Matches the web composer fade contract (PR #75):
/// - Masked `.ultraThinMaterial` backdrop blur softens scrolling bubbles behind the edge
///   without creating a hard seam at the top.
/// - Eased 6-stop canvas gradient dissolves cleanly into `#0A0A0C` (Dark) or `#FFFFFF` (Light)
///   without grey banding in Light Mode.
/// - Disables the blur layer automatically when Reduce Transparency is enabled.
struct SubcoreComposerEdgeFade: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    static let defaultHeight: CGFloat = 48

    var height: CGFloat = Self.defaultHeight

    var body: some View {
        let canvas = SubcoreTheme.canvasColor(for: colorScheme)
        ZStack {
            if !reduceTransparency {
                Rectangle()
                    .fill(.ultraThinMaterial)
                    .mask(
                        LinearGradient(
                            stops: [
                                .init(color: .black.opacity(0.0), location: 0.0),
                                .init(color: .black.opacity(0.28), location: 0.32),
                                .init(color: .black.opacity(0.80), location: 0.70),
                                .init(color: .black.opacity(1.0), location: 1.0),
                            ],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                    )
            }

            LinearGradient(
                stops: [
                    .init(color: canvas.opacity(0.0), location: 0.0),
                    .init(color: canvas.opacity(0.16), location: 0.24),
                    .init(color: canvas.opacity(0.52), location: 0.52),
                    .init(color: canvas.opacity(0.88), location: 0.76),
                    .init(color: canvas.opacity(0.98), location: 0.90),
                    .init(color: canvas, location: 1.0),
                ],
                startPoint: .top,
                endPoint: .bottom
            )
        }
        .frame(height: height)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// Backdrop for `.safeAreaInset(edge: .bottom)` composer docks.
/// Extends a fixed-height `SubcoreComposerEdgeFade` above the dock's top edge (`overhang`)
/// and backs the dock + home-indicator area with solid canvas so banners, cards, avatars,
/// and the composer pill stay crisp while scrolling messages dissolve underneath.
struct SubcoreComposerDockBackdrop: View {
    @Environment(\.colorScheme) private var colorScheme

    static let defaultOverhang: CGFloat = 28

    var fadeHeight: CGFloat = SubcoreComposerEdgeFade.defaultHeight
    var overhang: CGFloat = Self.defaultOverhang

    var body: some View {
        let tuck = max(0, fadeHeight - overhang)
        SubcoreTheme.canvasColor(for: colorScheme)
            .padding(.top, max(0, tuck - 1))
            .ignoresSafeArea(.container, edges: .bottom)
            .overlay(alignment: .top) {
                SubcoreComposerEdgeFade(height: fadeHeight)
                    .offset(y: -overhang)
            }
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}

/// Zero-GeometryReader horizontal progress meter rendered directly in a single Canvas leaf.
struct SubcoreMeterBar: View {
    let fraction: Double
    let color: Color
    var trackOpacity: Double = 0.06
    var height: CGFloat = 5
    var minFillWidth: CGFloat = 4
    var glowRadius: CGFloat = 0

    var body: some View {
        let clamped = min(max(fraction, 0), 1)
        Canvas { ctx, size in
            let trackRect = CGRect(origin: .zero, size: size)
            let radius = size.height * 0.5
            ctx.fill(
                Path(roundedRect: trackRect, cornerRadius: radius),
                with: .color(Color.white.opacity(trackOpacity))
            )
            let fillW = min(size.width, max(minFillWidth, size.width * clamped))
            if fillW > 0 {
                let fillRect = CGRect(x: 0, y: 0, width: fillW, height: size.height)
                ctx.fill(
                    Path(roundedRect: fillRect, cornerRadius: radius),
                    with: .color(color)
                )
            }
        }
        .frame(height: height)
        .shadow(color: glowRadius > 0 ? color.opacity(0.55) : .clear, radius: glowRadius)
    }
}

/// Zero-GeometryReader segmented category share bar for Screen Time cards.
struct SubcoreStackedCategoryBar: View {
    struct Segment: Identifiable {
        let id: String
        let sharePct: Double
        let color: Color
    }

    let segments: [Segment]
    var height: CGFloat = 6
    var spacing: CGFloat = 1.5
    var cornerRadius: CGFloat = 2.5
    var minSegmentWidth: CGFloat = 3

    var body: some View {
        Canvas { ctx, size in
            if segments.isEmpty {
                ctx.fill(
                    Path(roundedRect: CGRect(origin: .zero, size: size), cornerRadius: size.height * 0.5),
                    with: .color(Color.white.opacity(0.08))
                )
                return
            }
            var x: CGFloat = 0
            for seg in segments {
                let remaining = size.width - x
                guard remaining > 0.5 else { break }
                let rawW = max(minSegmentWidth, size.width * CGFloat(seg.sharePct / 100.0) - spacing)
                let w = min(remaining, rawW)
                let rect = CGRect(x: x, y: 0, width: w, height: size.height)
                ctx.fill(
                    Path(roundedRect: rect, cornerRadius: cornerRadius),
                    with: .color(seg.color)
                )
                x += w + spacing
            }
        }
        .frame(height: height)
        .clipShape(Capsule())
    }
}

extension Color {
    init(hex: UInt32, opacity: Double = 1.0) {
        let r = Double((hex >> 16) & 0xFF) / 255.0
        let g = Double((hex >> 8) & 0xFF) / 255.0
        let b = Double(hex & 0xFF) / 255.0
        self.init(.sRGB, red: r, green: g, blue: b, opacity: opacity)
    }

    init(hexString: String) {
        let cleaned = hexString
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "#", with: "")
        if cleaned.count == 6, let val = UInt32(cleaned, radix: 16) {
            self.init(hex: val)
        } else {
            self.init(hex: 0x0A84FF)
        }
    }

    func toHexString() -> String {
        let ui = UIColor(self)
        var r: CGFloat = 0
        var g: CGFloat = 0
        var b: CGFloat = 0
        var a: CGFloat = 0
        ui.getRed(&r, green: &g, blue: &b, alpha: &a)
        let ri = Int((max(0, min(1, r)) * 255).rounded())
        let gi = Int((max(0, min(1, g)) * 255).rounded())
        let bi = Int((max(0, min(1, b)) * 255).rounded())
        return String(format: "#%02X%02X%02X", ri, gi, bi)
    }

    /// Returns crisp dark text on bright pastel bubbles and white text on rich/dark bubbles.
    var contrastingForeground: Color {
        let ui = UIColor(self)
        var r: CGFloat = 0
        var g: CGFloat = 0
        var b: CGFloat = 0
        var a: CGFloat = 0
        ui.getRed(&r, green: &g, blue: &b, alpha: &a)
        let luminance = 0.299 * r + 0.587 * g + 0.114 * b
        return luminance > 0.68 ? Color(hex: 0x0D0D12) : .white
    }
}
