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

/// Extensible native iOS screen for interacting with any user-registered sandbox.
struct SandboxesView: View {
    @EnvironmentObject var hub: HubClient
    @State private var selectedId: String?
    @State private var reloadNonce: Int = 0
    @State private var showAddSheet: Bool = false

    private var activeSandbox: RegisteredSandbox? {
        if let id = selectedId, let match = hub.sandboxes.first(where: { $0.id == id }) {
            return match
        }
        return hub.sandboxes.first
    }

    var body: some View {
        Group {
            if !hub.isConfigured {
                ContentUnavailableView(
                    "Hub Not Connected",
                    systemImage: "macwindow",
                    description: Text("Configure your Subcore hub URL in Settings to open sandboxes.")
                )
            } else if let sb = activeSandbox, let url = hub.resolvedAssetURL(sb.entryUrl) {
                SandboxWKWebView(url: url, reloadNonce: reloadNonce)
                    .ignoresSafeArea(edges: .bottom)
            } else {
                ContentUnavailableView {
                    Label("No Sandboxes Yet", systemImage: "square.grid.2x2")
                } description: {
                    Text("Add an interactive sandbox here or ask your companion in chat to set one up.")
                } actions: {
                    Button("Add Sandbox") { showAddSheet = true }
                        .buttonStyle(.borderedProminent)
                }
            }
        }
        .background(SubcoreTheme.canvas)
        .navigationTitle(activeSandbox?.name ?? "Sandboxes")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            await hub.refreshSandboxes()
            if selectedId == nil { selectedId = hub.sandboxes.first?.id }
        }
        .toolbar {
            if hub.sandboxes.count > 1 {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        ForEach(hub.sandboxes) { sb in
                            Button {
                                selectedId = sb.id
                            } label: {
                                if sb.id == activeSandbox?.id {
                                    Label(sb.name, systemImage: "checkmark")
                                } else {
                                    Text(sb.name)
                                }
                            }
                        }
                    } label: {
                        Image(systemName: "square.stack")
                    }
                    .accessibilityLabel("Switch Sandbox")
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button { showAddSheet = true } label: {
                    Image(systemName: "plus")
                }
                .accessibilityLabel("Add Sandbox")
            }
            if activeSandbox != nil {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { reloadNonce += 1 } label: {
                        Image(systemName: "arrow.clockwise")
                    }
                    .accessibilityLabel("Reload Sandbox")
                }
            }
        }
        .sheet(isPresented: $showAddSheet) {
            AddSandboxSheetView { savedId in
                selectedId = savedId
                reloadNonce += 1
            }
            .environmentObject(hub)
        }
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
