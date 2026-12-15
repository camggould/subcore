import SwiftUI
import UIKit

/// Runtime-derived participant descriptor for dynamic `@mention` styling (never hardcoded).
struct MentionParticipant: Equatable, Hashable {
    let id: String
    let name: String
    let accentHex: String?
    var isUser: Bool = false

    static func signature(for participants: [MentionParticipant]) -> String {
        participants.map { "\($0.id)|\($0.name)|\($0.accentHex ?? "")|\($0.isUser ? 1 : 0)" }.joined(separator: ";")
    }
}

struct MentionMatch: Equatable {
    let range: Range<String.Index>
    let utf16Range: NSRange
    let participant: MentionParticipant
}

/// Word-boundary, longest-first `@mention` matcher shared by iOS chat bubbles and composers.
enum MentionMatcher {
    private static func isWordScalar(_ scalar: UnicodeScalar) -> Bool {
        let v = scalar.value
        return (v >= 48 && v <= 57) || (v >= 65 && v <= 90) || (v >= 97 && v <= 122) || v == 95
    }

    private struct Candidate {
        let lowerToken: String
        let participant: MentionParticipant
    }

    private static func buildCandidates(from participants: [MentionParticipant]) -> [Candidate] {
        var seen = Set<String>()
        var out: [Candidate] = []

        func register(_ raw: String, _ p: MentionParticipant) {
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { return }
            let low = trimmed.lowercased()
            guard seen.insert(low).inserted else { return }
            out.append(Candidate(lowerToken: low, participant: p))
        }

        // Display names take priority over IDs.
        for p in participants { register(p.name, p) }
        for p in participants {
            let lowId = p.id.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            if !lowId.isEmpty && lowId != "user" && lowId != p.name.lowercased() {
                register(p.id, p)
            }
        }
        return out.sorted { $0.lowerToken.count > $1.lowerToken.count }
    }

    static func matches(in text: String, participants: [MentionParticipant]) -> [MentionMatch] {
        guard !text.isEmpty, text.contains("@"), !participants.isEmpty else { return [] }
        let candidates = buildCandidates(from: participants)
        guard !candidates.isEmpty else { return [] }

        var results: [MentionMatch] = []
        var cursor = text.startIndex
        while cursor < text.endIndex {
            guard let atIndex = text[cursor...].firstIndex(of: "@") else { break }
            if atIndex > text.startIndex {
                let prevIdx = text.index(before: atIndex)
                if let prevScalar = text[prevIdx].unicodeScalars.last, isWordScalar(prevScalar) {
                    cursor = text.index(after: atIndex)
                    continue
                }
            }

            let afterAt = text.index(after: atIndex)
            var matched: (Candidate, String.Index)?
            for cand in candidates {
                guard let endIdx = text.index(afterAt, offsetBy: cand.lowerToken.count, limitedBy: text.endIndex) else {
                    continue
                }
                if text[afterAt..<endIdx].lowercased() == cand.lowerToken {
                    if endIdx < text.endIndex, let nextScalar = text[endIdx].unicodeScalars.first, isWordScalar(nextScalar) {
                        continue
                    }
                    matched = (cand, endIdx)
                    break
                }
            }

            if let (cand, endIdx) = matched {
                let range = atIndex..<endIdx
                results.append(MentionMatch(range: range, utf16Range: NSRange(range, in: text), participant: cand.participant))
                cursor = endIdx
            } else {
                cursor = afterAt
            }
        }
        return results
    }
}

/// Adaptive Dark & Light Mode mention palette derived from each participant's accent hex.
enum MentionColors {
    private static func parseRGB(_ hex: String?) -> (r: CGFloat, g: CGFloat, b: CGFloat) {
        let cleaned = (hex ?? "").trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "#", with: "")
        let expanded = cleaned.count == 3 ? cleaned.map { "\($0)\($0)" }.joined() : cleaned
        guard expanded.count == 6, let val = UInt32(expanded, radix: 16) else {
            return (0x38 / 255.0, 0xBD / 255.0, 0xF8 / 255.0)
        }
        return (CGFloat((val >> 16) & 0xFF) / 255.0, CGFloat((val >> 8) & 0xFF) / 255.0, CGFloat(val & 0xFF) / 255.0)
    }

    static func uiAccentColor(hex: String?) -> UIColor {
        let (r, g, b) = parseRGB(hex)
        return UIColor { traits in
            if traits.userInterfaceStyle == .light {
                // Blend 66% accent + 34% slate (#0F172A) for crisp Light Mode contrast.
                return UIColor(
                    red: r * 0.66 + (0x0F / 255.0) * 0.34,
                    green: g * 0.66 + (0x17 / 255.0) * 0.34,
                    blue: b * 0.66 + (0x2A / 255.0) * 0.34,
                    alpha: 1.0
                )
            }
            return UIColor(red: r * 0.92 + 0.08, green: g * 0.92 + 0.08, blue: b * 0.92 + 0.08, alpha: 1.0)
        }
    }

    static func uiPillBackground(hex: String?) -> UIColor {
        let (r, g, b) = parseRGB(hex)
        return UIColor { traits in
            UIColor(red: r, green: g, blue: b, alpha: traits.userInterfaceStyle == .light ? 0.14 : 0.20)
        }
    }

    static func accentColor(hex: String?) -> Color { Color(uiColor: uiAccentColor(hex: hex)) }
    static func pillBackground(hex: String?) -> Color { Color(uiColor: uiPillBackground(hex: hex)) }
}

/// Applies `@mention` styling to SwiftUI `AttributedString` bubbles and UIKit composer `NSTextStorage`.
enum MentionStyler {
    static func styledAttributedString(
        from base: AttributedString,
        isUser: Bool,
        userForeground: Color,
        fontSize: CGFloat,
        participants: [MentionParticipant]
    ) -> AttributedString {
        guard !participants.isEmpty else { return base }
        let plain = String(base.characters)
        guard plain.contains("@") else { return base }

        // Compute integer character offsets from base before mutating to stay 100% CoW-safe.
        var edits: [(start: Int, end: Int, participant: MentionParticipant)] = []
        for run in base.runs {
            if run.link != nil { continue }
            if let intent = run.inlinePresentationIntent, intent.contains(.code) { continue }
            let runText = String(base[run.range].characters)
            let matches = MentionMatcher.matches(in: runText, participants: participants)
            guard !matches.isEmpty else { continue }
            let runBaseOffset = base.characters.distance(from: base.characters.startIndex, to: run.range.lowerBound)
            for m in matches {
                let s = runBaseOffset + runText.distance(from: runText.startIndex, to: m.range.lowerBound)
                let e = runBaseOffset + runText.distance(from: runText.startIndex, to: m.range.upperBound)
                edits.append((s, e, m.participant))
            }
        }
        guard !edits.isEmpty else { return base }

        var result = base
        let mentionFont = Font.system(size: fontSize, weight: .semibold)
        for edit in edits {
            let attrStart = result.characters.index(result.characters.startIndex, offsetBy: edit.start)
            let attrEnd = result.characters.index(result.characters.startIndex, offsetBy: edit.end)
            let targetRange = attrStart..<attrEnd
            result[targetRange].font = mentionFont
            if isUser {
                result[targetRange].foregroundColor = userForeground
                result[targetRange].backgroundColor = userForeground.opacity(0.22)
            } else {
                result[targetRange].foregroundColor = MentionColors.accentColor(hex: edit.participant.accentHex)
                result[targetRange].backgroundColor = MentionColors.pillBackground(hex: edit.participant.accentHex)
            }
        }
        return result
    }

    @discardableResult
    static func applyToComposerTextStorage(
        _ textStorage: NSTextStorage,
        fontSize: CGFloat,
        participants: [MentionParticipant],
        baseForeground: UIColor
    ) -> Bool {
        let fullLength = textStorage.length
        guard fullLength > 0 else { return false }

        let fullRange = NSRange(location: 0, length: fullLength)
        let matches = participants.isEmpty ? [] : MentionMatcher.matches(in: textStorage.string, participants: participants)
        let baseFont = UIFont.systemFont(ofSize: fontSize)
        let mentionFont = UIFont.systemFont(ofSize: fontSize, weight: .semibold)

        textStorage.beginEditing()
        textStorage.removeAttribute(.backgroundColor, range: fullRange)
        textStorage.addAttributes([.font: baseFont, .foregroundColor: baseForeground], range: fullRange)
        for match in matches {
            let r = match.utf16Range
            guard r.location != NSNotFound, r.location + r.length <= fullLength else { continue }
            textStorage.addAttributes(
                [
                    .font: mentionFont,
                    .foregroundColor: MentionColors.uiAccentColor(hex: match.participant.accentHex),
                    .backgroundColor: MentionColors.uiPillBackground(hex: match.participant.accentHex),
                ],
                range: r
            )
        }
        textStorage.endEditing()
        return !matches.isEmpty
    }
}
