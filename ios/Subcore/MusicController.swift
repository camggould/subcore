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

    // MARK: - Mote's Real Apple Music Playlist Sync

    private static let playlistUUIDMapKey = "subcore.agentPlaylistUUIDs"

    private func playlistUUID(for name: String) -> UUID {
        let key = name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        var map = UserDefaults.standard.dictionary(forKey: Self.playlistUUIDMapKey) as? [String: String] ?? [:]
        if let existing = map[key], let uuid = UUID(uuidString: existing) {
            return uuid
        }
        let fresh = UUID()
        map[key] = fresh.uuidString
        UserDefaults.standard.set(map, forKey: Self.playlistUUIDMapKey)
        return fresh
    }

    /// Creates or opens Mote's real Apple Music playlist on this iPhone (syncs via iCloud Music Library)
    /// and quietly appends any unsynced Apple Music catalog track IDs. Returns IDs successfully added.
    func syncAgentPlaylist(
        name: String,
        description: String?,
        trackIds: [String]
    ) async -> [String] {
        refreshLocalState()
        guard authorizationStatus == .authorized, !trackIds.isEmpty else {
            return []
        }

        let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let finalName = cleanName.isEmpty ? "Mote's Rotation" : cleanName
        let uuid = playlistUUID(for: finalName)
        let meta = MPMediaPlaylistCreationMetadata(name: finalName)
        meta.authorDisplayName = "Mote"
        meta.descriptionText = description?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false
            ? description!
            : "Quietly curated and mutated by Mote."

        let playlist: MPMediaPlaylist? = await withCheckedContinuation { cont in
            MPMediaLibrary.default().getPlaylist(with: uuid, creationMetadata: meta) { pl, _ in
                cont.resume(returning: pl)
            }
        }
        guard let playlist else {
            lastActionNote = "Could not open Apple Music playlist \"\(finalName)\""
            return []
        }

        var synced: [String] = []
        for trackId in trackIds {
            let trimmedId = trackId.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmedId.isEmpty else { continue }
            let ok: Bool = await withCheckedContinuation { cont in
                playlist.addItem(withProductID: trimmedId) { err in
                    cont.resume(returning: err == nil)
                }
            }
            if ok {
                synced.append(trimmedId)
            }
        }
        if !synced.isEmpty {
            lastActionNote = "Synced \(synced.count) track\(synced.count == 1 ? "" : "s") to \"\(finalName)\""
        }
        return synced
    }

    /// Plays Mote's curated track list directly via Apple Music starting at `startAtIndex`.
    func playAgentPlaylist(trackIds: [String], startAtIndex: Int = 0) {
        refreshLocalState()
        guard authorizationStatus == .authorized, !trackIds.isEmpty else {
            lastActionNote = "Apple Music permission required"
            return
        }
        let ordered: [String]
        if startAtIndex > 0 && startAtIndex < trackIds.count {
            ordered = Array(trackIds[startAtIndex...]) + Array(trackIds[..<startAtIndex])
        } else {
            ordered = trackIds
        }
        let descriptor = MPMusicPlayerStoreQueueDescriptor(storeIDs: ordered)
        player.setQueue(with: descriptor)
        player.play()
        lastActionNote = "Playing Mote's playlist (\(ordered.count) tracks)"
        Task {
            try? await Task.sleep(for: .milliseconds(700))
            await syncNowPlayingToHub()
        }
    }
}
