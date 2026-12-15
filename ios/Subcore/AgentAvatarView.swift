import SwiftUI
import UIKit
import WebKit

/// In-memory cache + SVG/raster image loader so custom SVGs created by the agent
/// (like `/gallery/avatar-*.svg`) render at crisp Retina quality and animate at 120fps.
@MainActor
final class AvatarImageLoader: ObservableObject {
    private static let cache: NSCache<NSURL, UIImage> = {
        let c = NSCache<NSURL, UIImage>()
        c.countLimit = 120
        return c
    }()
    private static var inFlight: [URL: Task<UIImage?, Never>] = [:]

    @Published var image: UIImage?
    private var loadedURL: URL?

    static func cachedImage(for url: URL?) -> UIImage? {
        guard let url else { return nil }
        return cache.object(forKey: url as NSURL)
    }

    func load(url: URL?) {
        guard let url else {
            self.image = nil
            self.loadedURL = nil
            return
        }
        if loadedURL == url, image != nil {
            return
        }
        loadedURL = url

        if let cached = Self.cache.object(forKey: url as NSURL) {
            if self.image !== cached {
                self.image = cached
            }
            return
        }

        Task {
            let rendered = await Self.fetchAndRender(url: url)
            if self.loadedURL == url {
                self.image = rendered
            }
        }
    }

    private static func fetchAndRender(url: URL) async -> UIImage? {
        let key = url as NSURL
        if let cached = cache.object(forKey: key) { return cached }
        if let existing = inFlight[url] { return await existing.value }

        let task = Task<UIImage?, Never> {
            do {
                let (data, resp) = try await URLSession.shared.data(from: url)
                guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                    return nil
                }

                // Decode raster images off MainActor to keep scrolling hitch-free
                if let raster = await Task.detached(priority: .userInitiated, operation: { UIImage(data: data) }).value {
                    return raster
                }

                // Fallback: SVG -> render once via offscreen WKWebView into a crisp Retina UIImage
                let isSvg = url.pathExtension.lowercased() == "svg"
                    || (String(data: data.prefix(256), encoding: .utf8)?.lowercased().contains("<svg") == true)
                if isSvg, let svgText = String(data: data, encoding: .utf8) {
                    return await SVGSnapshotRenderer.render(svg: svgText, size: CGSize(width: 128, height: 128))
                }
            } catch {
                return nil
            }
            return nil
        }

        inFlight[url] = task
        let img = await task.value
        inFlight[url] = nil
        if let img {
            cache.setObject(img, forKey: key)
        }
        return img
    }
}

@MainActor
private final class SVGSnapshotRenderer: NSObject, WKNavigationDelegate {
    private var webView: WKWebView?
    private var continuation: CheckedContinuation<UIImage?, Never>?
    private let size: CGSize

    private init(size: CGSize) {
        self.size = size
    }

    static func render(svg: String, size: CGSize) async -> UIImage? {
        let renderer = SVGSnapshotRenderer(size: size)
        return await renderer.run(svg: svg)
    }

    private func run(svg: String) async -> UIImage? {
        await withCheckedContinuation { cont in
            self.continuation = cont
            let cfg = WKWebViewConfiguration()
            let wv = WKWebView(frame: CGRect(origin: .zero, size: size), configuration: cfg)
            wv.isOpaque = false
            wv.backgroundColor = .clear
            wv.scrollView.backgroundColor = .clear
            wv.navigationDelegate = self
            self.webView = wv

            let html = """
            <!doctype html>
            <html>
            <head>
            <meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1">
            <style>
              html, body { margin: 0; padding: 0; width: 100%; height: 100%; overflow: hidden; background: transparent; }
              svg { width: 100%; height: 100%; display: block; }
            </style>
            </head>
            <body>\(svg)</body>
            </html>
            """
            wv.loadHTMLString(html, baseURL: nil)
        }
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        let snapConfig = WKSnapshotConfiguration()
        snapConfig.rect = CGRect(origin: .zero, size: size)
        snapConfig.snapshotWidth = NSNumber(value: Double(size.width))
        webView.takeSnapshot(with: snapConfig) { [weak self] img, _ in
            guard let self else { return }
            self.continuation?.resume(returning: img)
            self.continuation = nil
            self.webView = nil
        }
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        continuation?.resume(returning: nil)
        continuation = nil
        self.webView = nil
    }
}

struct AgentAvatarView: View {
    let url: URL?
    let fallbackTint: Color
    var size: CGFloat = 28

    @StateObject private var loader = AvatarImageLoader()

    var body: some View {
        let resolvedImage = AvatarImageLoader.cachedImage(for: url) ?? loader.image
        Group {
            if let uiImage = resolvedImage {
                Image(uiImage: uiImage)
                    .resizable()
                    .scaledToFill()
            } else {
                ZStack {
                    Circle().fill(SubcoreTheme.elevated)
                    Image(systemName: "brain.head.profile")
                        .font(.system(size: size * 0.5, weight: .semibold))
                        .foregroundStyle(fallbackTint)
                }
            }
        }
        .frame(width: size, height: size)
        .clipShape(Circle())
        .overlay(Circle().stroke(Color.white.opacity(0.16), lineWidth: 1))
        .onAppear {
            if AvatarImageLoader.cachedImage(for: url) == nil {
                loader.load(url: url)
            }
        }
        .onChange(of: url) { _, newURL in
            if AvatarImageLoader.cachedImage(for: newURL) == nil {
                loader.load(url: newURL)
            }
        }
    }
}

/// GPU-driven 3-dot pulsing indicator (zero TimelineView ticks, zero ScrollView layout invalidation).
struct SubcorePulsingDots: View {
    var dotSize: CGFloat = 7.5
    var spacing: CGFloat = 5
    var lift: CGFloat = 3.2
    var color: Color = .white
    var baseOpacity: Double = 0.42
    var peakOpacity: Double = 0.95

    @State private var animating = false

    var body: some View {
        HStack(spacing: spacing) {
            ForEach(0..<3, id: \.self) { idx in
                Circle()
                    .fill(color)
                    .frame(width: dotSize, height: dotSize)
                    .opacity(animating ? peakOpacity : baseOpacity)
                    .scaleEffect(animating ? 1.08 : 0.86)
                    .offset(y: animating ? -lift : 0)
                    .animation(
                        .easeInOut(duration: 0.55)
                            .repeatForever(autoreverses: true)
                            .delay(Double(idx) * 0.16),
                        value: animating
                    )
            }
        }
        .task {
            animating = false
            await Task.yield()
            guard !Task.isCancelled else { return }
            animating = true
        }
        .onDisappear { animating = false }
    }
}

/// Classic iMessage 3-dot animated typing indicator bubble with agent PFP on the left.
struct ImessageTypingIndicator: View {
    let avatarURL: URL?
    let fallbackTint: Color

    var body: some View {
        HStack(alignment: .bottom, spacing: 8) {
            AgentAvatarView(url: avatarURL, fallbackTint: fallbackTint, size: 28)

            SubcorePulsingDots(
                dotSize: 7.5,
                spacing: 5,
                lift: 3.2,
                color: SubcoreTheme.fg,
                baseOpacity: 0.36,
                peakOpacity: 0.88
            )
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .background(
                ZStack(alignment: .bottomLeading) {
                    RoundedRectangle(cornerRadius: 18, style: .continuous)
                        .fill(SubcoreTheme.incomingBubble)
                    // Subtle iMessage tail nub on bottom-left
                    Circle()
                        .fill(SubcoreTheme.incomingBubble)
                        .frame(width: 10, height: 10)
                        .offset(x: -2, y: 1)
                }
            )
            .overlay(
                RoundedRectangle(cornerRadius: 18, style: .continuous)
                    .stroke(SubcoreTheme.hairline, lineWidth: 1)
            )

            Spacer(minLength: 48)
        }
        .transition(.opacity.combined(with: .move(edge: .bottom)))
    }
}
