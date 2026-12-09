import SwiftUI
import UIKit

struct BubbleColorPreset: Identifiable {
    let id: String
    let name: String
    let hex: String
}

enum SubcoreTheme {
    static let canvas = Color(hex: 0x0A0A0C)
    static let surface = Color(hex: 0x111115)
    static let card = Color(hex: 0x141419)
    static let elevated = Color(hex: 0x1A1A22)
    static let hairline = Color.white.opacity(0.08)
    static let fg = Color(hex: 0xF2F2F5)
    static let secondary = Color(hex: 0x9A9AA3)
    static let faint = Color(hex: 0x676771)
    static let accent = Color(hex: 0x3B76FF)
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
