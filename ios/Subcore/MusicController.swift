import Foundation
import MediaPlayer
import SwiftUI

enum AuxAccessMode: String, CaseIterable, Identifiable {
    case off = "off"
    case ask = "ask"
    case queueNext = "queue_next"
    case directHijack = "direct_hijack"

    var id: String { rawValue }

    var label: String {
        switch self {
        case .off: return "Off"
        case .ask: return "Ask First"
        case .queueNext: return "Queue Next"
        case .directHijack: return "Direct Hijack"
        }
    }

    var description: String {
        switch self {
        case .off: return "Disabled — Mote won't touch Apple Music."
        case .ask: return "Lock-screen buttons only (Play Now / Queue Next)."
        case .queueNext: return "While playing, slips picks into Up Next automatically."
        case .directHijack: return "While playing, can swap straight into a new track."
        }
    }
}

@MainActor
final class MusicController: ObservableObject {
    static let shared = MusicController()
    private static let auxModeKey = "subcore.auxAccessMode"

    @Published var auxMode: AuxAccessMode {
        didSet {
            UserDefaults.standard.set(auxMode.rawValue, forKey: Self.auxModeKey)
            Task { await syncNowPlayingToHub() }
        }
    }

    @Published var authorizationStatus: MPMediaLibraryAuthorizationStatus = MPMediaLibrary.authorizationStatus()
    @Published var isPlaying: Bool = false
    @Published var currentTitle: String?
    @Published var currentArtist: String?
    @Published var currentAlbum: String?
    @Published var lastActionNote: String?

    weak var hubClient: HubClient?
    private let player = MPMusicPlayerController.systemMusicPlayer
    private var observersRegistered = false

    private init() {
        let saved = UserDefaults.standard.string(forKey: Self.auxModeKey) ?? AuxAccessMode.queueNext.rawValue
        self.auxMode = AuxAccessMode(rawValue: saved) ?? .queueNext
        refreshLocalState()
    }

    func startObservingIfAuthorized() {
        authorizationStatus = MPMediaLibrary.authorizationStatus()
        guard authorizationStatus == .authorized else { return }
        if !observersRegistered {
            observersRegistered = true
            player.beginGeneratingPlaybackNotifications()
            NotificationCenter.default.addObserver(
                forName: .MPMusicPlayerControllerNowPlayingItemDidChange,
                object: player,
                queue: .main
            ) { [weak self] _ in
                Task { @MainActor in
                    self?.refreshLocalState()
                    await self?.syncNowPlayingToHub()
                }
            }
            NotificationCenter.default.addObserver(
                forName: .MPMusicPlayerControllerPlaybackStateDidChange,
                object: player,
                queue: .main
            ) { [weak self] _ in
                Task { @MainActor in
                    self?.refreshLocalState()
                    await self?.syncNowPlayingToHub()
                }
            }
        }
        refreshLocalState()
    }

    func requestPermission() {
        MPMediaLibrary.requestAuthorization { status in
            Task { @MainActor in
                self.authorizationStatus = status
                if status == .authorized {
                    self.startObservingIfAuthorized()
                    await self.syncNowPlayingToHub()
                }
            }
        }
    }

    func refreshLocalState() {
        authorizationStatus = MPMediaLibrary.authorizationStatus()
        guard authorizationStatus == .authorized else {
            isPlaying = false
            return
        }
        isPlaying = (player.playbackState == .playing)
        if let item = player.nowPlayingItem {
            currentTitle = item.title
            currentArtist = item.artist
            currentAlbum = item.albumTitle
        } else {
            currentTitle = nil
            currentArtist = nil
            currentAlbum = nil
        }
    }

    func syncNowPlayingToHub() async {
        refreshLocalState()
        guard let hub = hubClient, hub.isConfigured else { return }
        await hub.reportIosMusicState(
            isPlaying: isPlaying,
            title: currentTitle,
            artist: currentArtist,
            album: currentAlbum,
            auxMode: auxMode.rawValue
        )
    }

    /// Executes an Apple Music queue or swap command from Mote.
    /// Hard guardrail: unattended background takeovers ONLY fire when `playbackState == .playing`
    /// and the user's Aux Access toggle permits it.
    func handleTakeover(
        trackId: String,
        title: String,
        artist: String,
        requestedMode: String,
        fromUserTap: Bool
    ) {
        refreshLocalState()
        guard authorizationStatus == .authorized else {
            lastActionNote = "Apple Music permission not granted"
            return
        }

        if !fromUserTap {
            guard auxMode == .queueNext || auxMode == .directHijack else {
                lastActionNote = "Aux mode is \(auxMode.label) — awaiting tap"
                return
            }
            guard player.playbackState == .playing else {
                lastActionNote = "Skipped \"\(title)\" — not actively listening"
                return
            }
        }

        let shouldSwapNow: Bool
        if fromUserTap {
            shouldSwapNow = (requestedMode == "play_now")
        } else {
            shouldSwapNow = (auxMode == .directHijack && requestedMode == "play_now")
        }

        let descriptor = MPMusicPlayerStoreQueueDescriptor(storeIDs: [trackId])
        if shouldSwapNow {
            if player.playbackState == .playing {
                player.prepend(descriptor)
                player.skipToNextItem()
            } else {
                player.setQueue(with: descriptor)
                player.play()
            }
            lastActionNote = "Playing \"\(title)\" — \(artist)"
        } else {
            player.prepend(descriptor)
            lastActionNote = "Queued next: \"\(title)\" — \(artist)"
        }

        Task {
            try? await Task.sleep(for: .milliseconds(600))
            await syncNowPlayingToHub()
        }
    }
}
