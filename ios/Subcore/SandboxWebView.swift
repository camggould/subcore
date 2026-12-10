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
        return webView
    }

    func updateUIView(_ uiView: WKWebView, context: Context) {
        if context.coordinator.lastNonce != reloadNonce {
            context.coordinator.lastNonce = reloadNonce
            uiView.load(URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData))
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }
    final class Coordinator { var lastNonce: Int = 0 }
}

/// Dedicated native iOS screen for interacting live with `subcore-organism`.
struct OrganismLiveView: View {
    @EnvironmentObject var hub: HubClient
    @State private var reloadNonce: Int = 0

    var body: some View {
        Group {
            if let url = hub.resolvedAssetURL("/sandbox/organism/index.html") {
                SandboxWKWebView(url: url, reloadNonce: reloadNonce)
                    .ignoresSafeArea(edges: .bottom)
            } else {
                ContentUnavailableView(
                    "Hub Not Connected",
                    systemImage: "waveform.path.ecg",
                    description: Text("Configure your Subcore hub URL in Settings to interact with the organism.")
                )
            }
        }
        .background(SubcoreTheme.canvas)
        .navigationTitle("Organism Lab")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    reloadNonce += 1
                } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .accessibilityLabel("Reload Organism")
            }
        }
    }
}

struct SandboxTarget: Identifiable {
    let id = UUID()
    let title: String
    let url: URL
}
