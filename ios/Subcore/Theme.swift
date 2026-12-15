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

    static let canvas = dynamic(dark: 0x0A0A0C, light: 0xFFFFFF)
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
