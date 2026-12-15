import SwiftUI

/// Upgrade plain-text Tailscale OTA ready & deploy kickoff lines into rich `device_deploy` cards.
func subcoreExtractLegacyDeployCards(from text: String) -> (cleaned: String, actions: [ActionCardPayload]) {
    let lower = text.lowercased()
    guard lower.contains("ios build") || lower.contains("ios app updated") || lower.contains("merged `main`") else {
        return (text, [])
    }
    let patterns: [(NSRegularExpression?, ([String]) -> ActionCardPayload)] = [
        (try? NSRegularExpression(pattern: #"^iOS build `?([0-9a-f]{6,40})`? ready over (?:Tailscale )?OTA\s*[—–-]\s*install here:\s*(https?://\S+?)[.,;!?]?$"#, options: [.caseInsensitive]), { g in
            ActionCardPayload(
                kind: "device_deploy", title: "iOS Update Ready",
                subtitle: "Build \(g[0]) ready over Tailscale OTA", url: g[1],
                links: [ActionCardLink(label: "Install Update", url: g[1], primary: true)],
                details: ["Build \(g[0])", "Published over Tailscale OTA"]
            )
        }),
        (try? NSRegularExpression(pattern: #"^iOS app updated to `?([0-9a-f]{6,40})`? on your iPhone(?:\s*\(OTA:\s*(https?://[^)\s]+)\))?\.?$"#, options: [.caseInsensitive]), { g in
            let ota = g.count > 1 && !g[1].isEmpty ? g[1] : nil
            return ActionCardPayload(
                kind: "device_deploy", title: "iOS App Updated",
                subtitle: "Installed build \(g[0]) on device", url: ota,
                links: ota.map { [ActionCardLink(label: "OTA Release", url: $0)] } ?? [],
                details: ["Build \(g[0])", "Installed wirelessly on device"]
            )
        }),
        (try? NSRegularExpression(pattern: #"^\*?\(Building & installing merged `main` iOS `([0-9a-f]{6,40})`[^)]*\)\*?$"#, options: [.caseInsensitive]), { g in
            ActionCardPayload(kind: "device_deploy", title: "Deploying iOS App", subtitle: "Building \(g[0]) for paired device", details: ["Target build \(g[0])"])
        }),
        (try? NSRegularExpression(pattern: #"^\*?\(Pulling merged `main` `([0-9a-f]{6,40})`[^)]*\)\*?$"#, options: [.caseInsensitive]), { g in
            ActionCardPayload(kind: "device_deploy", title: "Rebuilding App", subtitle: "Pulling \(g[0]), testing & relaunching", details: ["Target build \(g[0])"])
        }),
    ]
    var kept: [String] = []
    var actions: [ActionCardPayload] = []
    for line in text.components(separatedBy: .newlines) {
        let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
        let ns = trimmed as NSString
        let range = NSRange(location: 0, length: ns.length)
        var matched = false
        for (re, build) in patterns {
            if let m = re?.firstMatch(in: trimmed, range: range) {
                let groups = (1..<m.numberOfRanges).map { r -> String in
                    let nr = m.range(at: r)
                    return nr.location == NSNotFound ? "" : ns.substring(with: nr)
                }
                actions.append(build(groups))
                matched = true
                break
            }
        }
        if !matched { kept.append(line) }
    }
    guard !actions.isEmpty else { return (text, []) }
    let joined = kept.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
    return (joined, actions)
}

/// Rich inline chat card for device deploys and generic Studio completions.
struct SubcoreRichActionCard: View {
    @EnvironmentObject private var hub: HubClient
    let action: ActionCardPayload
    let icon: String
    let tint: Color
    var ownerAgentId: String? = nil
    var onOpenSandboxURL: ((String, URL) -> Void)? = nil
    @State private var expanded = false

    private struct ResolvedLink: Identifiable {
        let id: String; let label: String; let url: URL; let primary: Bool; let isSandboxPreview: Bool
    }

    private func safeURL(for rawUrl: String) -> URL? {
        let s = rawUrl.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !s.isEmpty else { return nil }
        if s.hasPrefix("/") && !s.hasPrefix("//") { return hub.resolvedAssetURL(s, ownerAgentId: ownerAgentId) }
        guard let url = URL(string: s), let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" else { return nil }
        return url
    }

    private func isSandboxPreview(_ rawUrl: String) -> Bool {
        let s = rawUrl.trimmingCharacters(in: .whitespacesAndNewlines)
        guard s.hasPrefix("/sandbox/") else { return false }
        let base = s.split(whereSeparator: { $0 == "?" || $0 == "#" }).first.map(String.init) ?? s
        return ["html", "svg", "png", "jpg", "jpeg", "webp", "gif"].contains((base as NSString).pathExtension.lowercased())
    }

    private var resolvedLinks: [ResolvedLink] {
        var out: [ResolvedLink] = []; var seen = Set<String>()
        for link in action.resolvedLinks {
            guard let url = safeURL(for: link.url), seen.insert(url.absoluteString).inserted else { continue }
            out.append(ResolvedLink(id: "\(link.id)-\(url.absoluteString)", label: link.label, url: url, primary: link.primary, isSandboxPreview: isSandboxPreview(link.url)))
        }
        return out
    }

    var body: some View {
        let links = resolvedLinks
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 9) {
                ZStack {
                    RoundedRectangle(cornerRadius: 8, style: .continuous).fill(tint.opacity(0.18)).frame(width: 26, height: 26)
                    Image(systemName: icon).font(.system(size: 11.5, weight: .semibold)).foregroundStyle(tint)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(action.title).font(.caption.weight(.semibold)).foregroundStyle(SubcoreTheme.fg).fixedSize(horizontal: false, vertical: true)
                    if let sub = action.subtitle, !sub.isEmpty {
                        Text(sub.replacingOccurrences(of: " · ", with: " — ")).font(.caption2).foregroundStyle(SubcoreTheme.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                }.multilineTextAlignment(.leading).frame(maxWidth: .infinity, alignment: .leading)
                if !action.details.isEmpty {
                    Button { withAnimation(.easeInOut(duration: 0.18)) { expanded.toggle() } } label: {
                        Image(systemName: "chevron.down").font(.system(size: 10.5, weight: .semibold)).foregroundStyle(SubcoreTheme.secondary)
                            .rotationEffect(.degrees(expanded ? 180 : 0)).frame(width: 24, height: 24)
                            .background(SubcoreTheme.chipFill, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }.buttonStyle(.plain).accessibilityLabel(expanded ? "Hide details" : "Show details")
                }
            }
            if !links.isEmpty {
                RichCardLinkFlow(spacing: 6) { ForEach(links) { linkPill($0) } }.padding(.leading, 35)
            }
            if expanded && !action.details.isEmpty {
                Divider().overlay(SubcoreTheme.hairline)
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(action.details.enumerated()), id: \.offset) { _, line in
                        Text(line).font(.caption2).foregroundStyle(SubcoreTheme.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                }.padding(.leading, 35).transition(.opacity)
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 10).frame(maxWidth: 360, alignment: .leading)
        .background(tint.opacity(0.10), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).stroke(tint.opacity(0.30), lineWidth: 1))
    }

    @ViewBuilder
    private func linkPill(_ link: ResolvedLink) -> some View {
        let pill = HStack(spacing: 4) {
            Text(link.label).font(.caption2.weight(link.primary ? .semibold : .medium)).lineLimit(1)
            Image(systemName: "arrow.up.right").font(.system(size: 9, weight: .semibold)).foregroundStyle(tint)
        }
        .foregroundStyle(SubcoreTheme.fg).padding(.horizontal, 9).padding(.vertical, 5)
        .background(link.primary ? tint.opacity(0.22) : SubcoreTheme.chipFill, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(link.primary ? tint.opacity(0.50) : SubcoreTheme.chipStroke, lineWidth: 1))
        if link.isSandboxPreview, let onOpenSandboxURL {
            Button { onOpenSandboxURL(link.label, link.url) } label: { pill }.buttonStyle(.plain)
        } else {
            Link(destination: link.url) { pill }
        }
    }
}

private struct RichCardLinkFlow: Layout {
    var spacing: CGFloat = 6
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxW = proposal.width ?? .infinity
        var (x, y, rowH, usedW): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
        for sub in subviews {
            let sz = sub.sizeThatFits(.unspecified)
            if x > 0 && x + sz.width > maxW { x = 0; y += rowH + spacing; rowH = 0 }
            usedW = max(usedW, x + sz.width); rowH = max(rowH, sz.height); x += sz.width + spacing
        }
        return CGSize(width: usedW, height: y + rowH)
    }
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var (x, y, rowH): (CGFloat, CGFloat, CGFloat) = (bounds.minX, bounds.minY, 0)
        for sub in subviews {
            let sz = sub.sizeThatFits(.unspecified)
            if x > bounds.minX && x + sz.width > bounds.maxX { x = bounds.minX; y += rowH + spacing; rowH = 0 }
            sub.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(sz))
            rowH = max(rowH, sz.height); x += sz.width + spacing
        }
    }
}
