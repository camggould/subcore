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

/// Extensible Sandboxes gallery: card list -> sandbox detail -> full-screen interactive app.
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
                    description: Text("Configure your Subcore hub URL in Settings to browse sandboxes.")
                )
            } else if hub.sandboxes.isEmpty {
                ContentUnavailableView {
                    Label("No Sandboxes Yet", systemImage: "square.grid.2x2")
                } description: {
                    Text("Add an interactive sandbox here or ask your companion in chat to set one up.")
                } actions: {
                    Button("Add Sandbox") { showAddSheet = true }
                        .buttonStyle(.borderedProminent)
                }
            } else {
                ScrollView {
                    VStack(spacing: 14) {
                        if !hub.sandboxLivePorts.isEmpty {
                            HStack(spacing: 6) {
                                Circle()
                                    .fill(Color(hex: 0x34D399))
                                    .frame(width: 7, height: 7)
                                Text("Live ports: \(hub.sandboxLivePorts.map { ":\($0)" }.joined(separator: ", "))")
                                    .font(.caption.monospaced())
                                    .foregroundStyle(Color(hex: 0x6EE7B7))
                                Spacer()
                            }
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .background(Color(hex: 0x10B981).opacity(0.10), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(Color(hex: 0x10B981).opacity(0.24), lineWidth: 1))
                        }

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
        let ready = sb.installed ?? false
        let bench = sb.lastBench

        return VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                HStack(spacing: 5) {
                    Circle()
                        .fill(ready ? Color(hex: 0x34D399) : SubcoreTheme.faint)
                        .frame(width: 7, height: 7)
                    Text(ready ? "Ready" : "Setup needed")
                        .font(.caption.weight(.medium))
                        .foregroundStyle(ready ? Color(hex: 0x6EE7B7) : SubcoreTheme.secondary)
                }
                Spacer()
                if let bench {
                    let checks = bench.checks ?? []
                    let passCount = checks.filter(\.pass).count
                    let label = checks.isEmpty
                        ? (bench.passed ? "PASS" : "FAIL")
                        : "\(passCount)/\(checks.count) \(bench.passed ? "PASS" : "FAIL")"
                    Text(label)
                        .font(.caption2.weight(.semibold).monospacedDigit())
                        .foregroundStyle(bench.passed ? Color(hex: 0x6EE7B7) : Color(hex: 0xFDA4AF))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(
                            (bench.passed ? Color(hex: 0x10B981) : Color(hex: 0xF43F5E)).opacity(0.14),
                            in: Capsule()
                        )
                }
            }

            VStack(alignment: .leading, spacing: 3) {
                Text(sb.name)
                    .font(.headline)
                    .foregroundStyle(SubcoreTheme.fg)
                Text([sb.repo, "/workspace/\(sb.dir)"].compactMap { $0 }.joined(separator: " · "))
                    .font(.caption.monospaced())
                    .foregroundStyle(SubcoreTheme.secondary)
                    .lineLimit(1)
            }

            if let desc = sb.description, !desc.isEmpty {
                Text(desc)
                    .font(.subheadline)
                    .foregroundStyle(SubcoreTheme.secondary)
                    .lineLimit(2)
            }

            SubcoreTheme.hairline.frame(height: 1)

            HStack {
                let age = RelativeTimeFormatter.string(from: sb.lastModified)
                Text([
                    "\(apps.count) \(apps.count == 1 ? "app" : "apps")",
                    sb.fileCount.map { "\($0) files" },
                    age.isEmpty ? nil : "updated \(age)",
                ].compactMap { $0 }.joined(separator: " · "))
                    .font(.caption)
                    .foregroundStyle(SubcoreTheme.faint)
                    .lineLimit(1)

                Spacer()

                if let firstApp = apps.first, let url = hub.resolvedAssetURL(firstApp.url) {
                    Button {
                        quickLaunchTarget = SandboxTarget(title: sb.name, url: url)
                    } label: {
                        Label("Open", systemImage: "play.fill")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(Color(hex: 0x8AB4FF))
                            .padding(.horizontal, 12)
                            .padding(.vertical, 6)
                            .background(SubcoreTheme.accent.opacity(0.16), in: Capsule())
                            .overlay(Capsule().stroke(SubcoreTheme.accent.opacity(0.32), lineWidth: 1))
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

/// Detail screen for a single registered sandbox: apps, bench gate, workspace metadata, and protocol.
struct SandboxDetailView: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    let sandboxId: String

    @State private var activeApp: SandboxTarget?
    @State private var isRunningBench = false
    @State private var showDeleteConfirm = false

    private var sandbox: RegisteredSandbox? {
        hub.sandboxes.first(where: { $0.id == sandboxId })
    }

    var body: some View {
        Group {
            if let sb = sandbox {
                ScrollView {
                    VStack(alignment: .leading, spacing: 16) {
                        appsSection(sb)
                        if let benchCmd = sb.benchCmd, !benchCmd.isEmpty {
                            benchSection(sb, benchCmd: benchCmd)
                        }
                        workspaceSection(sb)
                        if let instr = sb.instructions, !instr.isEmpty {
                            protocolSection(instr)
                        }
                        Button(role: .destructive) {
                            showDeleteConfirm = true
                        } label: {
                            Text("Unregister Sandbox")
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
            } else {
                ContentUnavailableView("Sandbox Not Found", systemImage: "square.grid.2x2")
            }
        }
        .background(SubcoreTheme.canvas.ignoresSafeArea())
        .sheet(item: $activeApp) { target in
            SandboxSheetView(title: target.title, url: target.url)
        }
        .confirmationDialog("Unregister this sandbox? Files on disk will stay intact.", isPresented: $showDeleteConfirm, titleVisibility: .visible) {
            Button("Unregister", role: .destructive) {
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
        VStack(alignment: .leading, spacing: 10) {
            Text("Apps")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(SubcoreTheme.fg)

            VStack(spacing: 0) {
                ForEach(Array(apps.enumerated()), id: \.element.id) { idx, app in
                    if idx > 0 { SubcoreTheme.hairline.frame(height: 1) }
                    HStack(spacing: 12) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(app.label)
                                .font(.subheadline.weight(.medium))
                                .foregroundStyle(SubcoreTheme.fg)
                            Text(app.url)
                                .font(.caption2.monospaced())
                                .foregroundStyle(SubcoreTheme.secondary)
                                .lineLimit(1)
                        }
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
                                activeApp = SandboxTarget(title: "\(sb.name) — \(app.label)", url: url)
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
    private func benchSection(_ sb: RegisteredSandbox, benchCmd: String) -> some View {
        let checks = sb.lastBench?.checks ?? []
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Verification Gate")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(SubcoreTheme.fg)
                    Text(benchCmd)
                        .font(.caption.monospaced())
                        .foregroundStyle(SubcoreTheme.secondary)
                }
                Spacer()
                Button {
                    isRunningBench = true
                    Task {
                        _ = await hub.runSandboxBench(id: sb.id)
                        isRunningBench = false
                    }
                } label: {
                    Text(isRunningBench ? "Running…" : "Run Bench")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color(hex: 0x8AB4FF))
                        .padding(.horizontal, 12)
                        .padding(.vertical, 6)
                        .background(SubcoreTheme.accent.opacity(0.16), in: Capsule())
                }
                .disabled(isRunningBench)
            }

            VStack(alignment: .leading, spacing: 0) {
                if checks.isEmpty {
                    Text("No checks recorded yet. Tap Run Bench to verify.")
                        .font(.caption)
                        .foregroundStyle(SubcoreTheme.secondary)
                        .padding(14)
                } else {
                    ForEach(Array(checks.enumerated()), id: \.element.id) { idx, chk in
                        if idx > 0 { SubcoreTheme.hairline.frame(height: 1) }
                        HStack(alignment: .top, spacing: 10) {
                            Circle()
                                .fill(chk.pass ? Color(hex: 0x34D399) : Color(hex: 0xF43F5E))
                                .frame(width: 7, height: 7)
                                .padding(.top, 5)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(chk.name)
                                    .font(.caption.monospaced())
                                    .foregroundStyle(SubcoreTheme.fg)
                                if let detail = chk.detail, !detail.isEmpty {
                                    Text(detail)
                                        .font(.caption2)
                                        .foregroundStyle(SubcoreTheme.secondary)
                                }
                            }
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 10)
                    }
                }
            }
            .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
        }
    }

    @ViewBuilder
    private func workspaceSection(_ sb: RegisteredSandbox) -> some View {
        let age = RelativeTimeFormatter.string(from: sb.lastModified)
        VStack(alignment: .leading, spacing: 10) {
            Text("Workspace")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(SubcoreTheme.fg)

            VStack(spacing: 0) {
                detailRow("Directory", "/workspace/\(sb.dir)")
                if let repo = sb.repo {
                    SubcoreTheme.hairline.frame(height: 1)
                    detailRow("Repository", repo)
                }
                if let tick = sb.tickCmd {
                    SubcoreTheme.hairline.frame(height: 1)
                    detailRow("Headless Tick", tick)
                }
                if let count = sb.fileCount {
                    SubcoreTheme.hairline.frame(height: 1)
                    detailRow("Files", "\(count)")
                }
                if !age.isEmpty {
                    SubcoreTheme.hairline.frame(height: 1)
                    detailRow("Last Updated", age)
                }
            }
            .background(SubcoreTheme.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(SubcoreTheme.hairline, lineWidth: 1))
        }
    }

    @ViewBuilder
    private func protocolSection(_ instr: String) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Companion Protocol")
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
                .font(.caption.monospaced())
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
    @State private var benchCmd = ""
    @State private var isSaving = false

    var body: some View {
        NavigationStack {
            Form {
                Section("Sandbox") {
                    TextField("Name (e.g. Synth Lab)", text: $name)
                    TextField("ID / Folder (optional)", text: $slug)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    TextField("Entry URL (e.g. /sandbox/lab/index.html)", text: $entryUrl)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    TextField("Description (optional)", text: $desc)
                }
                Section("Optional Co-Dev") {
                    TextField("GitHub Repo (owner/repo)", text: $repo)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    TextField("Bench Gate Cmd (e.g. node bench.mjs)", text: $benchCmd)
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
                                benchCmd: benchCmd.trimmingCharacters(in: .whitespacesAndNewlines)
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
