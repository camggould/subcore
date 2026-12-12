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
        .padding(16)
        .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .stroke(SubcoreTheme.hairline, lineWidth: 1)
        )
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
                    .preferredColorScheme(.dark)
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
        .preferredColorScheme(.dark)
    }
}

struct SandboxTarget: Identifiable {
    let id = UUID()
    let title: String
    let url: URL
}
