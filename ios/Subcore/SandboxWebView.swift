import SwiftUI
import WebKit

/// Live interactive WebKit sandbox viewer for Subcore's HTML/Canvas/SVG/WebAudio experiments
/// (e.g. `/sandbox/crater.html`) directly inside the iOS companion app.
struct SandboxSheetView: View {
    let title: String
    let url: URL
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL

    var body: some View {
        NavigationStack {
            SandboxWKWebView(url: url)
                .ignoresSafeArea(edges: .bottom)
                .background(SubcoreTheme.canvas)
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        Button("Done") { dismiss() }
                    }
                    ToolbarItem(placement: .topBarTrailing) {
                        Button {
                            openURL(url)
                        } label: {
                            Image(systemName: "safari")
                        }
                    }
                }
        }
        .preferredColorScheme(.dark)
    }
}

struct SandboxWKWebView: UIViewRepresentable {
    let url: URL
    var reloadNonce: Int = 0

    func makeUIView(context: Context) -> WKWebView {
        let cfg = WKWebViewConfiguration()
        cfg.allowsInlineMediaPlayback = true
        cfg.mediaTypesRequiringUserActionForPlayback = []
        let webView = WKWebView(frame: .zero, configuration: cfg)
        webView.isOpaque = false
        webView.backgroundColor = UIColor(red: 0.04, green: 0.04, blue: 0.05, alpha: 1.0)
        webView.scrollView.bounces = false
        webView.load(URLRequest(url: url))
        context.coordinator.lastNonce = reloadNonce
        context.coordinator.lastURL = url
        return webView
    }

    func updateUIView(_ uiView: WKWebView, context: Context) {
        if context.coordinator.lastNonce != reloadNonce || context.coordinator.lastURL != url {
            context.coordinator.lastNonce = reloadNonce
            context.coordinator.lastURL = url
            uiView.load(URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData))
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }
    final class Coordinator {
        var lastNonce: Int = 0
        var lastURL: URL?
    }
}

/// Clean Sandboxes gallery: minimal card list -> detail -> full-screen interactive app.
struct SandboxesView: View {
    @EnvironmentObject var hub: HubClient
    @State private var showAddSheet: Bool = false
    @State private var quickLaunchTarget: SandboxTarget?

    var body: some View {
        Group {
            if !hub.isConfigured {
                ContentUnavailableView(
                    "Hub Not Connected",
                    systemImage: "macwindow",
                    description: Text("Configure your hub URL in Settings.")
                )
            } else if hub.sandboxes.isEmpty {
                ContentUnavailableView {
                    Label("No Sandboxes", systemImage: "square.grid.2x2")
                } description: {
                    Text("Add one here, or ask in chat to set one up.")
                } actions: {
                    Button("Add Sandbox") { showAddSheet = true }
                        .buttonStyle(.borderedProminent)
                }
            } else {
                ScrollView {
                    VStack(spacing: 12) {
                        ForEach(hub.sandboxes) { sb in
                            NavigationLink {
                                SandboxDetailView(sandboxId: sb.id)
                            } label: {
                                sandboxCard(sb)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(16)
                }
                .refreshable {
                    await hub.refreshSandboxes()
                }
            }
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .navigationTitle("Sandboxes")
        .navigationBarTitleDisplayMode(.large)
        .task {
            await hub.refreshSandboxes()
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { showAddSheet = true } label: {
                    Image(systemName: "plus")
                }
                .accessibilityLabel("Add Sandbox")
            }
        }
        .sheet(isPresented: $showAddSheet) {
            AddSandboxSheetView { _ in }
                .environmentObject(hub)
        }
        .sheet(item: $quickLaunchTarget) { target in
            SandboxSheetView(title: target.title, url: target.url)
        }
    }

    private func sandboxCard(_ sb: RegisteredSandbox) -> some View {
        let apps = sb.resolvedApps

        return VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: 8) {
                Text(sb.name)
                    .font(.headline)
                    .foregroundStyle(SubcoreTheme.fg)
                Spacer()
                if let shared = sb.sharedAgents, shared.count > 1 {
                    HStack(spacing: -6) {
                        ForEach(shared.prefix(4)) { peer in
                            AgentAvatarView(
                                url: peer.avatarUrl.flatMap { hub.resolvedAssetURL($0, ownerAgentId: peer.id) },
                                fallbackTint: Color(hexString: peer.accent ?? "#38bdf8"),
                                size: 22
                            )
                            .overlay(Circle().stroke(SubcoreTheme.card, lineWidth: 1.5))
                        }
                    }
                }
            }

            if let desc = sb.description, !desc.isEmpty {
                Text(desc)
                    .font(.subheadline)
                    .foregroundStyle(SubcoreTheme.secondary)
                    .lineLimit(2)
            }

            SubcoreTheme.hairline.frame(height: 1)

            HStack {
                if apps.count > 1 {
                    Text("\(apps.count) apps")
                        .font(.caption)
                        .foregroundStyle(SubcoreTheme.faint)
                }
                Spacer()
                if let firstApp = apps.first, let url = hub.resolvedAssetURL(firstApp.url) {
                    Button {
                        quickLaunchTarget = SandboxTarget(title: sb.name, url: url)
                    } label: {
                        Text("Open")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(Color(hex: 0x8AB4FF))
                            .padding(.horizontal, 12)
                            .padding(.vertical, 6)
                            .background(SubcoreTheme.accent.opacity(0.16), in: Capsule())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .subcoreCard(cornerRadius: 18, padding: 16)
    }
}

/// Clean detail view for any registered sandbox: Apps + Workspace + Notes.
struct SandboxDetailView: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    let sandboxId: String

    @State private var activeApp: SandboxTarget?
    @State private var showDeleteConfirm = false
    @State private var showShareSheet = false
    @State private var selectedShareIds: Set<String> = []

    private var sandbox: RegisteredSandbox? {
        hub.sandboxes.first(where: { $0.id == sandboxId })
    }

    var body: some View {
        Group {
            if let sb = sandbox {
                ScrollView {
                    VStack(alignment: .leading, spacing: 16) {
                        appsSection(sb)
                        workspaceSection(sb)
                        if let instr = sb.instructions, !instr.isEmpty {
                            notesSection(instr)
                        }
                        Button(role: .destructive) {
                            showDeleteConfirm = true
                        } label: {
                            Text("Remove Sandbox")
                                .font(.subheadline.weight(.medium))
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 12)
                                .background(Color(hex: 0xF43F5E).opacity(0.12), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                        }
                        .padding(.top, 4)
                    }
                    .padding(16)
                }
                .navigationTitle(sb.name)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    if hub.agents.count > 1 {
                        ToolbarItem(placement: .topBarTrailing) {
                            Button("Share") {
                                selectedShareIds = Set((sb.sharedAgents ?? []).map(\.id))
                                showShareSheet = true
                            }
                            .font(.subheadline.weight(.medium))
                        }
                    }
                }
                .sheet(isPresented: $showShareSheet) {
                    NavigationStack {
                        List {
                            ForEach(hub.agents.filter { $0.id != hub.activeAgentId }) { peer in
                                Button {
                                    if selectedShareIds.contains(peer.id) {
                                        selectedShareIds.remove(peer.id)
                                    } else {
                                        selectedShareIds.insert(peer.id)
                                    }
                                } label: {
                                    HStack(spacing: 12) {
                                        AgentAvatarView(
                                            url: peer.avatarUrl.flatMap { hub.resolvedAssetURL($0, ownerAgentId: peer.id) },
                                            fallbackTint: Color(hexString: peer.accent ?? "#38bdf8"),
                                            size: 30
                                        )
                                        VStack(alignment: .leading, spacing: 2) {
                                            Text(peer.name)
                                                .foregroundStyle(SubcoreTheme.fg)
                                            Text("Read & write co-working")
                                                .font(.caption)
                                                .foregroundStyle(SubcoreTheme.secondary)
                                        }
                                        Spacer()
                                        Image(systemName: selectedShareIds.contains(peer.id) ? "checkmark.circle.fill" : "circle")
                                            .foregroundStyle(selectedShareIds.contains(peer.id) ? SubcoreTheme.accent : SubcoreTheme.faint)
                                    }
                                }
                            }
                        }
                        .navigationTitle("Share \(sb.name)")
                        .navigationBarTitleDisplayMode(.inline)
                        .toolbar {
                            ToolbarItem(placement: .cancellationAction) {
                                Button("Cancel") { showShareSheet = false }
                            }
                            ToolbarItem(placement: .confirmationAction) {
                                Button("Save") {
                                    let ids = Array(selectedShareIds)
                                    showShareSheet = false
                                    Task { _ = await hub.shareSandbox(id: sb.id, agentIds: ids) }
                                }
                            }
                        }
                    }
                    .preferredColorScheme(hub.themeMode.colorScheme)
                }
            } else {
                ContentUnavailableView("Sandbox Not Found", systemImage: "square.grid.2x2")
            }
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .sheet(item: $activeApp) { target in
            SandboxSheetView(title: target.title, url: target.url)
        }
        .confirmationDialog("Remove this sandbox from the list? Files on disk stay untouched.", isPresented: $showDeleteConfirm, titleVisibility: .visible) {
            Button("Remove", role: .destructive) {
                Task {
                    if await hub.deleteSandbox(id: sandboxId) {
                        dismiss()
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func appsSection(_ sb: RegisteredSandbox) -> some View {
        let apps = sb.resolvedApps
        VStack(alignment: .leading, spacing: 8) {
            Text("Apps")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(SubcoreTheme.fg)

            VStack(spacing: 0) {
                ForEach(Array(apps.enumerated()), id: \.element.id) { idx, app in
                    if idx > 0 { SubcoreTheme.hairline.frame(height: 1) }
                    HStack(spacing: 12) {
                        Text(app.label)
                            .font(.subheadline.weight(.medium))
                            .foregroundStyle(SubcoreTheme.fg)
                            .lineLimit(1)
                        Spacer()
                        if let url = hub.resolvedAssetURL(app.url) {
                            Button {
                                openURL(url)
                            } label: {
                                Image(systemName: "safari")
                                    .font(.subheadline)
                                    .foregroundStyle(SubcoreTheme.secondary)
                                    .padding(8)
                                    .background(SubcoreTheme.canvas.opacity(0.6), in: Circle())
                            }
                            Button {
                                let title = app.label == "Main App" ? sb.name : "\(sb.name) — \(app.label)"
                                activeApp = SandboxTarget(title: title, url: url)
                            } label: {
                                Text("Open")
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(Color(hex: 0x8AB4FF))
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 7)
                                    .background(SubcoreTheme.accent.opacity(0.18), in: Capsule())
                            }
                        }
                    }
                    .padding(14)
                }
            }
            .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
        }
    }

    @ViewBuilder
    private func workspaceSection(_ sb: RegisteredSandbox) -> some View {
        let age = RelativeTimeFormatter.string(from: sb.lastModified)
        VStack(alignment: .leading, spacing: 8) {
            Text("Workspace")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(SubcoreTheme.fg)

            VStack(spacing: 0) {
                detailRow("Folder", sb.dir)
                if let repo = sb.repo {
                    SubcoreTheme.hairline.frame(height: 1)
                    detailRow("Repo", repo)
                }
                if !age.isEmpty {
                    SubcoreTheme.hairline.frame(height: 1)
                    detailRow("Updated", age)
                }
            }
            .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
        }
    }

    @ViewBuilder
    private func notesSection(_ instr: String) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Notes")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(SubcoreTheme.fg)
            Text(instr)
                .font(.caption)
                .foregroundStyle(SubcoreTheme.secondary)
                .padding(14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
        }
    }

    private func detailRow(_ key: String, _ value: String) -> some View {
        HStack {
            Text(key)
                .font(.caption)
                .foregroundStyle(SubcoreTheme.secondary)
            Spacer()
            Text(value)
                .font(.caption)
                .foregroundStyle(SubcoreTheme.fg)
                .lineLimit(1)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
    }
}

private struct AddSandboxSheetView: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss
    var onSaved: (String) -> Void

    @State private var name = ""
    @State private var slug = ""
    @State private var entryUrl = ""
    @State private var desc = ""
    @State private var repo = ""
    @State private var isSaving = false

    var body: some View {
        NavigationStack {
            Form {
                Section("Sandbox") {
                    TextField("Name (e.g. Synth Lab)", text: $name)
                    TextField("Folder (optional)", text: $slug)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    TextField("App URL (e.g. /sandbox/lab/index.html)", text: $entryUrl)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    TextField("Description (optional)", text: $desc)
                    TextField("Repository (optional)", text: $repo)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                }
            }
            .navigationTitle("Add Sandbox")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        isSaving = true
                        Task {
                            let ok = await hub.saveSandbox(
                                id: slug.trimmingCharacters(in: .whitespacesAndNewlines),
                                name: name.trimmingCharacters(in: .whitespacesAndNewlines),
                                entryUrl: entryUrl.trimmingCharacters(in: .whitespacesAndNewlines),
                                description: desc.trimmingCharacters(in: .whitespacesAndNewlines),
                                repo: repo.trimmingCharacters(in: .whitespacesAndNewlines),
                                benchCmd: nil
                            )
                            isSaving = false
                            if ok {
                                onSaved(hub.sandboxes.last?.id ?? "")
                                dismiss()
                            }
                        }
                    }
                    .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || isSaving)
                }
            }
        }
        .preferredColorScheme(hub.themeMode.colorScheme)
    }
}

struct SandboxTarget: Identifiable {
    let id = UUID()
    let title: String
    let url: URL
}

struct WorkspaceFileTarget: Identifiable {
    let id = UUID()
    let path: String
    let ownerAgentId: String?
    var displayName: String {
        let last = (path.trimmingCharacters(in: CharacterSet(charactersIn: "/")) as NSString).lastPathComponent
        return last.isEmpty ? path : last
    }
}

enum SandboxLinkAction {
    case sandbox(title: String, path: String)
    case media(title: String, path: String)
    case file(path: String)
}

enum SubcoreSandboxLinkHelper {
    private static let fencedRe = try? NSRegularExpression(pattern: #"(```[\s\S]*?```|~~~[\s\S]*?~~~)"#)
    private static let inlineRe = try? NSRegularExpression(pattern: #"(!?\[[^\]\n]*\]\([^)\n]+\)|`[^`\n]+`)"#)
    private static let mdLinkRe = try? NSRegularExpression(pattern: #"^\[([^\]\n]*)\]\(([^)\n]+)\)$"#)
    private static let bareRe = try? NSRegularExpression(
        pattern: #"(^|[\s(→\[])((?:subcore-file://[^\s<>)\]]+|file:///[^\s<>)\]]+|/(?:sandbox|workspace)/[A-Za-z0-9._\-/]+(?::\d+(?::\d+)?)?(?:#[A-Za-z0-9._\-]+)?|(?:/Users/|~/)[A-Za-z0-9._\-/]+(?::\d+(?::\d+)?)?(?:#[A-Za-z0-9._\-]+)?|(?:\./)?(?:data/sandbox|sandbox)/[A-Za-z0-9._\-/]+(?::\d+(?::\d+)?)?(?:#[A-Za-z0-9._\-]+)?|(?:\./)?(?:data|web|src-tauri|ios)/[A-Za-z0-9._\-/]+\.(?:md|markdown|txt|json|jsonl|rs|toml|html|css|js|mjs|cjs|jsx|ts|tsx|py|rb|go|java|swift|sh|zsh|yml|yaml|sql|csv|log|pdf|png|jpe?g|webp|gif|svg|xml)(?::\d+(?::\d+)?)?(?:#[A-Za-z0-9._\-]+)?))"#
    )
    private static let playableRe = try? NSRegularExpression(pattern: #"/(?:sandbox|workspace)/[A-Za-z0-9._\-/]+\.(?:html|svg)"#, options: [.caseInsensitive])
    private static let previewExts: Set<String> = ["html", "svg"]
    private static let imageExts: Set<String> = ["png", "jpg", "jpeg", "webp", "gif"]
    private static let localExts: Set<String> = [
        "md", "markdown", "txt", "json", "jsonl", "rs", "toml", "html", "css", "js", "mjs", "cjs", "jsx", "ts", "tsx",
        "py", "rb", "go", "java", "swift", "c", "cc", "cpp", "h", "hpp", "sh", "zsh", "yml", "yaml", "sql", "csv",
        "log", "pdf", "png", "jpg", "jpeg", "webp", "gif", "svg", "xml", "glsl", "wgsl", "vert", "frag", "wav"
    ]
    private static let extSchemes = ["http:", "https:", "mailto:", "music:", "vscode:", "cursor:", "obsidian:", "tel:"]

    private static func stripDecorations(_ raw: String) -> String {
        var s = raw
            .replacingOccurrences(of: "subcore-file://", with: "", options: [.anchored, .caseInsensitive])
            .replacingOccurrences(of: "file://", with: "", options: [.anchored, .caseInsensitive])
        if let i = s.firstIndex(of: "#") { s = String(s[..<i]) }
        if let i = s.firstIndex(of: "?") { s = String(s[..<i]) }
        for _ in 0..<2 {
            if let c = s.lastIndex(of: ":"), c > s.startIndex, !s[s.index(after: c)...].isEmpty, s[s.index(after: c)...].allSatisfy(\.isNumber) {
                s = String(s[..<c])
            } else { break }
        }
        return s
    }

    private static func extOf(_ path: String) -> String { (stripDecorations(path) as NSString).pathExtension.lowercased() }
    private static func isExternal(_ raw: String) -> Bool { extSchemes.contains { raw.lowercased().hasPrefix($0) } }

    static func normalizeVirtualSandboxPath(_ raw: String) -> String? {
        let t = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "subcore-file://", with: "", options: [.anchored, .caseInsensitive])
        let hashIdx = t.firstIndex(of: "#")
        let base = hashIdx.map { String(t[..<$0]) } ?? t
        let hash = hashIdx.map { String(t[$0...]) } ?? ""
        let pathOnly = base.split(separator: "?", maxSplits: 1).first.map(String.init) ?? base
        for p in ["/sandbox/", "/workspace/", "./data/sandbox/", "data/sandbox/", "./sandbox/", "sandbox/"] {
            if pathOnly.hasPrefix(p) {
                let rel = String(pathOnly.dropFirst(p.count))
                guard !rel.isEmpty, !rel.contains(".."), !rel.contains("\\") else { return nil }
                return "/sandbox/\(rel)\(hash)"
            }
        }
        return nil
    }

    private static func isLocalOrSandboxTarget(_ raw: String) -> Bool {
        let s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !s.isEmpty, !isExternal(s), !s.hasPrefix("/gallery/"), !s.hasPrefix("/api/"), !s.hasPrefix("#") else { return false }
        let low = s.lowercased()
        if low.hasPrefix("subcore-file://") || low.hasPrefix("file://") { return true }
        if s == "/sandbox" || s == "/workspace" { return true }
        let prefixes = ["/sandbox/", "/workspace/", "/Users/", "~/", "./", "/Applications/", "/tmp/", "data/", "sandbox/", "web/", "src-tauri/", "ios/"]
        return prefixes.contains(where: { s.hasPrefix($0) }) || localExts.contains(extOf(s))
    }

    private static func looksLikeInlinePath(_ raw: String) -> Bool {
        let s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !s.isEmpty, !isExternal(s), !s.contains(".."),
              s.rangeOfCharacter(from: CharacterSet.whitespacesAndNewlines.union(CharacterSet(charactersIn: "<>\"'`"))) == nil else { return false }
        let low = s.lowercased()
        if low.hasPrefix("subcore-file://") || low.hasPrefix("file:///") { return true }
        if s.hasPrefix("/sandbox/") || s.hasPrefix("/workspace/") { return s.count > 10 }
        if ["/Users/", "~/", "./data/sandbox/", "data/sandbox/", "./sandbox/", "sandbox/"].contains(where: { s.hasPrefix($0) }) { return true }
        return ["./data/", "data/", "./web/", "web/", "./src-tauri/", "src-tauri/", "./ios/", "ios/"].contains(where: { s.hasPrefix($0) })
            && localExts.contains(extOf(s))
    }

    static func displayLabel(for rawPath: String) -> String {
        let s = rawPath.trimmingCharacters(in: .whitespacesAndNewlines)
        if s.lowercased().hasPrefix("file://") {
            let last = (stripDecorations(s) as NSString).lastPathComponent
            return last.removingPercentEncoding ?? last
        }
        if s.lowercased().hasPrefix("subcore-file://") { return displayLabel(for: String(s.dropFirst(15))) }
        if s.hasPrefix("/sandbox/") { let r = String(s.dropFirst(9)); return r.isEmpty ? "sandbox" : r }
        if s.hasPrefix("/workspace/") { let r = String(s.dropFirst(11)); return r.isEmpty ? "workspace" : r }
        return s
    }

    private static func makeInternalURL(_ scheme: String, path: String) -> URL? {
        var c = URLComponents()
        c.scheme = scheme; c.host = "open"; c.queryItems = [URLQueryItem(name: "path", value: path)]
        return c.url
    }

    static func internalURL(for rawPath: String) -> URL? {
        let s = rawPath.trimmingCharacters(in: .whitespacesAndNewlines)
        if let norm = normalizeVirtualSandboxPath(s) {
            let ext = extOf(norm)
            if previewExts.contains(ext) { return makeInternalURL("subcore-sandbox", path: norm) }
            if imageExts.contains(ext) { return makeInternalURL("subcore-media", path: norm) }
        }
        let cleaned = s
            .replacingOccurrences(of: "subcore-file://", with: "", options: [.anchored, .caseInsensitive])
            .replacingOccurrences(of: "file://", with: "", options: [.anchored, .caseInsensitive])
        return makeInternalURL("subcore-file", path: cleaned)
    }

    private static func trimTrail(_ token: String) -> (String, String) {
        var core = token, trail = ""
        while core.count > 1, let ch = core.last {
            if [".", ",", ";", "!", "?", ":"].contains(ch) { trail = String(ch) + trail; core.removeLast(); continue }
            if ch == ")" && core.filter({ $0 == "(" }).count < core.filter({ $0 == ")" }).count { trail = ")" + trail; core.removeLast(); continue }
            if ch == "]" && core.filter({ $0 == "[" }).count < core.filter({ $0 == "]" }).count { trail = "]" + trail; core.removeLast(); continue }
            break
        }
        return (core, trail)
    }

    private static func visitPlain(_ segment: String, onText: (String) -> Void, onLink: (String, URL) -> Void) {
        guard let regex = bareRe else { onText(segment); return }
        let ns = segment as NSString
        let matches = regex.matches(in: segment, range: NSRange(location: 0, length: ns.length))
        guard !matches.isEmpty else { onText(segment); return }
        var cursor = 0
        for m in matches {
            if m.range.location > cursor { onText(ns.substring(with: NSRange(location: cursor, length: m.range.location - cursor))) }
            let prefix = m.numberOfRanges >= 2 ? ns.substring(with: m.range(at: 1)) : ""
            let raw = m.numberOfRanges >= 3 ? ns.substring(with: m.range(at: 2)) : ns.substring(with: m.range)
            let (core, trail) = trimTrail(raw)
            if !core.isEmpty, !core.contains(".."), core != "/sandbox/", core != "/workspace/", let url = internalURL(for: core) {
                if !prefix.isEmpty { onText(prefix) }
                onLink(displayLabel(for: core), url)
                if !trail.isEmpty { onText(trail) }
            } else {
                onText(ns.substring(with: m.range))
            }
            cursor = m.range.location + m.range.length
        }
        if cursor < ns.length { onText(ns.substring(from: cursor)) }
    }

    private static func linkifyPlain(_ segment: String) -> String {
        var out = ""
        visitPlain(segment, onText: { out += $0 }, onLink: { out += "[\($0)](\($1.absoluteString))" })
        return out
    }

    private static func processNonFenced(_ text: String) -> String {
        guard let regex = inlineRe else { return linkifyPlain(text) }
        let ns = text as NSString
        let matches = regex.matches(in: text, range: NSRange(location: 0, length: ns.length))
        if matches.isEmpty { return linkifyPlain(text) }
        var out = ""; var cursor = 0
        for m in matches {
            if m.range.location > cursor { out += linkifyPlain(ns.substring(with: NSRange(location: cursor, length: m.range.location - cursor))) }
            let tok = ns.substring(with: m.range)
            if tok.hasPrefix("`"), tok.hasSuffix("`"), tok.count >= 2 {
                let inner = String(tok.dropFirst().dropLast()).trimmingCharacters(in: .whitespacesAndNewlines)
                out += (looksLikeInlinePath(inner) ? internalURL(for: inner).map { "[\(displayLabel(for: inner))](\($0.absoluteString))" } : nil) ?? tok
            } else if !tok.hasPrefix("!["), let lre = mdLinkRe,
                      let lm = lre.firstMatch(in: tok, range: NSRange(location: 0, length: (tok as NSString).length)),
                      lm.numberOfRanges >= 3 {
                let tns = tok as NSString
                let label = tns.substring(with: lm.range(at: 1))
                let target = tns.substring(with: lm.range(at: 2)).trimmingCharacters(in: .whitespacesAndNewlines)
                out += (isLocalOrSandboxTarget(target) ? internalURL(for: target).map { "[\(label)](\($0.absoluteString))" } : nil) ?? tok
            } else { out += tok }
            cursor = m.range.location + m.range.length
        }
        if cursor < ns.length { out += linkifyPlain(ns.substring(from: cursor)) }
        return out
    }

    static func autoLinkMarkdown(_ text: String) -> String {
        guard let re = fencedRe else { return processNonFenced(text) }
        let ns = text as NSString
        let matches = re.matches(in: text, range: NSRange(location: 0, length: ns.length))
        if matches.isEmpty { return processNonFenced(text) }
        var out = ""; var cursor = 0
        for m in matches {
            if m.range.location > cursor { out += processNonFenced(ns.substring(with: NSRange(location: cursor, length: m.range.location - cursor))) }
            out += ns.substring(with: m.range)
            cursor = m.range.location + m.range.length
        }
        if cursor < ns.length { out += processNonFenced(ns.substring(from: cursor)) }
        return out
    }

    static func attributedUserText(_ text: String) -> AttributedString? {
        // Fast-path: skip regex scanning for plain chat messages without path/link tokens
        guard text.contains("/") || text.contains(":") || text.contains("`") else { return nil }
        var result = AttributedString(); var linkedAny = false
        let appendLink: (String, URL) -> Void = { label, url in
            var part = AttributedString(label); part.link = url; part.underlineStyle = .single
            result.append(part); linkedAny = true
        }
        let parts = text.split(separator: "`", omittingEmptySubsequences: false)
        if parts.count >= 3 && parts.count % 2 == 1 {
            for (idx, part) in parts.enumerated() {
                let seg = String(part)
                if idx % 2 == 1 {
                    let inner = seg.trimmingCharacters(in: .whitespacesAndNewlines)
                    if looksLikeInlinePath(inner), let url = internalURL(for: inner) {
                        appendLink(displayLabel(for: inner), url)
                    } else { result.append(AttributedString("`\(seg)`")) }
                } else {
                    visitPlain(seg, onText: { result.append(AttributedString($0)) }, onLink: appendLink)
                }
            }
        } else {
            visitPlain(text, onText: { result.append(AttributedString($0)) }, onLink: appendLink)
        }
        return linkedAny ? result : nil
    }

    static func extractPlayableSandboxPaths(from text: String) -> [String] {
        guard text.contains("/sandbox/") || text.contains("/workspace/"), let regex = playableRe else { return [] }
        let ns = text as NSString
        var seen = Set<String>(); var out: [String] = []
        for m in regex.matches(in: text, range: NSRange(location: 0, length: ns.length)) {
            let norm = normalizeVirtualSandboxPath(ns.substring(with: m.range)) ?? ns.substring(with: m.range)
            if seen.insert(norm).inserted { out.append(norm) }
        }
        return out
    }

    private static func classifySandboxOrFile(_ raw: String) -> SandboxLinkAction {
        if let norm = normalizeVirtualSandboxPath(raw) {
            let ext = extOf(norm)
            if previewExts.contains(ext) { return .sandbox(title: displayLabel(for: norm), path: norm) }
            if imageExts.contains(ext) {
                let fname = (stripDecorations(norm) as NSString).lastPathComponent
                return .media(title: fname.isEmpty ? "Image" : fname, path: norm)
            }
        }
        return .file(path: raw)
    }

    static func parseLinkAction(from url: URL) -> SandboxLinkAction? {
        let scheme = url.scheme?.lowercased()
        let qPath = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first(where: { $0.name == "path" })?.value
        switch scheme {
        case "subcore-sandbox":
            let raw = qPath ?? String(url.absoluteString.dropFirst(18)).removingPercentEncoding ?? ""
            guard let norm = normalizeVirtualSandboxPath(raw) else { return nil }
            return .sandbox(title: displayLabel(for: norm), path: norm)
        case "subcore-media":
            let raw = qPath ?? String(url.absoluteString.dropFirst(16)).removingPercentEncoding ?? ""
            guard let norm = normalizeVirtualSandboxPath(raw) else { return nil }
            let fname = (stripDecorations(norm) as NSString).lastPathComponent
            return .media(title: fname.isEmpty ? "Image" : fname, path: norm)
        case "subcore-file":
            let raw = qPath ?? String(url.absoluteString.dropFirst(15)).removingPercentEncoding ?? ""
            return raw.isEmpty ? nil : classifySandboxOrFile(raw)
        case "file":
            let raw = url.path.removingPercentEncoding ?? url.path
            return raw.isEmpty ? nil : .file(path: raw)
        case nil:
            return isLocalOrSandboxTarget(url.absoluteString) ? classifySandboxOrFile(url.absoluteString) : nil
        default:
            return nil
        }
    }
}

/// Native iOS reader sheet for sandbox & workspace files (Markdown, code, text, and directory listings).
struct WorkspaceFileSheetView: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss
    let target: WorkspaceFileTarget

    @State private var currentPath: String
    @State private var pathHistory: [String] = []
    @State private var loadedFile: WorkspaceFileContent?
    @State private var parsedMarkdownBlocks: [(id: Int, raw: String, attributed: AttributedString?)] = []
    @State private var isLoading = true
    @State private var errorMessage: String?
    @State private var copied = false
    @State private var nestedSandbox: SandboxTarget?

    init(target: WorkspaceFileTarget) {
        self.target = target
        _currentPath = State(initialValue: target.path)
    }

    private var navTitle: String {
        if let name = loadedFile?.name, !name.isEmpty { return name }
        let last = (currentPath.trimmingCharacters(in: CharacterSet(charactersIn: "/")) as NSString).lastPathComponent
        return last.isEmpty ? currentPath : last
    }

    var body: some View {
        NavigationStack {
            Group {
                if isLoading {
                    ProgressView("Loading…").frame(maxWidth: .infinity, maxHeight: .infinity)
                } else if let err = errorMessage {
                    ContentUnavailableView {
                        Label("Couldn't Open File", systemImage: "doc.questionmark")
                    } description: { Text(err) } actions: {
                        Button("Retry") { Task { await loadFile(currentPath) } }.buttonStyle(.borderedProminent)
                    }
                } else if let file = loadedFile {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 10) {
                            if file.isMarkdown {
                                markdownBody
                            } else {
                                Text(file.content)
                                    .font(.system(size: 12.5, design: .monospaced))
                                    .foregroundStyle(SubcoreTheme.fg)
                                    .textSelection(.enabled)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            }
                        }
                        .padding(16)
                    }
                }
            }
            .background(SubcoreTheme.canvas.ignoresSafeArea())
            .navigationTitle(navTitle)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    if let prev = pathHistory.last {
                        Button { pathHistory.removeLast(); currentPath = prev } label: { Image(systemName: "chevron.left") }
                    } else {
                        Button("Done") { dismiss() }
                    }
                }
                if let file = loadedFile {
                    ToolbarItemGroup(placement: .topBarTrailing) {
                        Button {
                            UIPasteboard.general.string = file.content
                            copied = true
                            DispatchQueue.main.asyncAfter(deadline: .now() + 1.4) { copied = false }
                        } label: { Image(systemName: copied ? "checkmark" : "doc.on.doc") }
                        ShareLink(item: file.content) { Image(systemName: "square.and.arrow.up") }
                    }
                }
            }
        }
        .preferredColorScheme(hub.themeMode.colorScheme)
        .sheet(item: $nestedSandbox) { SandboxSheetView(title: $0.title, url: $0.url) }
        .task(id: currentPath) { await loadFile(currentPath) }
    }

    @ViewBuilder
    private var markdownBody: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(parsedMarkdownBlocks, id: \.id) { block in
                Group { if let md = block.attributed { Text(md) } else { Text(block.raw) } }
                    .font(.system(size: 14.5))
                    .foregroundStyle(SubcoreTheme.fg)
                    .tint(Color(hex: 0x7DD3FC))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .environment(\.openURL, OpenURLAction { url in
            guard let action = SubcoreSandboxLinkHelper.parseLinkAction(from: url) else { return .systemAction }
            switch action {
            case .file(let nextPath):
                pathHistory.append(currentPath); currentPath = nextPath; return .handled
            case .sandbox(let title, let path), .media(let title, let path):
                if let resolved = hub.resolvedAssetURL(path, ownerAgentId: target.ownerAgentId) {
                    nestedSandbox = SandboxTarget(title: title, url: resolved); return .handled
                }
                return .discarded
            }
        })
    }

    private static func parseMarkdownBlocks(_ content: String) -> [(id: Int, raw: String, attributed: AttributedString?)] {
        let blocks = SubcoreSandboxLinkHelper.autoLinkMarkdown(content).components(separatedBy: "\n\n")
        var out: [(id: Int, raw: String, attributed: AttributedString?)] = []
        out.reserveCapacity(blocks.count)
        for (idx, block) in blocks.enumerated() {
            let trimmed = block.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { continue }
            let md = try? AttributedString(markdown: trimmed, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))
            out.append((id: idx, raw: trimmed, attributed: md))
        }
        return out
    }

    private func loadFile(_ path: String) async {
        isLoading = true; errorMessage = nil; parsedMarkdownBlocks = []
        do {
            let file = try await hub.fetchWorkspaceFile(path: path, agentId: target.ownerAgentId)
            loadedFile = file
            if file.isMarkdown {
                parsedMarkdownBlocks = Self.parseMarkdownBlocks(file.content)
            }
        } catch {
            errorMessage = error.localizedDescription
        }
        isLoading = false
    }
}
