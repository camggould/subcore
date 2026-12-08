import SwiftUI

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
}
