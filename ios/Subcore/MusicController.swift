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
        case .off: return "Disabled — your companion won't touch Apple Music."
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
    @Published var isSyncingPlaylist: Bool = false
    @Published var lastSyncError: String?

    weak var hubClient: HubClient?
    private let player = MPMusicPlayerController.systemMusicPlayer
    private var observersRegistered = false
    private var lastReportedMusicKey: String?
    private var lastReportedMusicAt: Date = .distantPast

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

    func syncNowPlayingToHub(force: Bool = false) async {
        refreshLocalState()
        guard let hub = hubClient, hub.isConfigured else { return }
        let key = "\(isPlaying)|\(currentTitle ?? "")|\(currentArtist ?? "")|\(auxMode.rawValue)"
        let now = Date()
        if !force && key == lastReportedMusicKey && now.timeIntervalSince(lastReportedMusicAt) < 2.5 {
            return
        }
        lastReportedMusicKey = key
        lastReportedMusicAt = now
        await hub.reportIosMusicState(
            isPlaying: isPlaying,
            title: currentTitle,
            artist: currentArtist,
            album: currentAlbum,
            auxMode: auxMode.rawValue
        )
    }

    /// Executes an Apple Music queue or swap command from the agent.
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

    // MARK: - the agent's Real Apple Music Playlist Sync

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

    private func describeError(_ error: Error) -> String {
        let ns = error as NSError
        var parts = ["\(ns.localizedDescription) (\(ns.domain) #\(ns.code))"]
        if let under = ns.userInfo[NSUnderlyingErrorKey] as? NSError {
            parts.append("underlying: \(under.localizedDescription) (\(under.domain) #\(under.code))")
        }
        if let dbg = ns.userInfo["NSDebugDescription"] as? String, !dbg.isEmpty {
            parts.append(dbg)
        }
        return parts.joined(separator: " · ")
    }

    /// Creates or opens the agent's real Apple Music playlist on this iPhone (syncs via iCloud Music Library)
    /// and appends any unsynced Apple Music catalog track IDs sequentially with pacing & two-stage
    /// `MPMediaLibrary.addItem -> playlist.add(items)` fallback. Returns IDs successfully synced.
    func syncAgentPlaylist(
        name: String,
        description: String?,
        trackIds: [String]
    ) async -> [String] {
        refreshLocalState()
        guard authorizationStatus == .authorized, !trackIds.isEmpty else {
            return []
        }
        guard !isSyncingPlaylist else { return [] }
        isSyncingPlaylist = true
        defer { isSyncingPlaylist = false }

        let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let finalName = cleanName.isEmpty ? "Subcore Rotation" : cleanName
        let uuid = playlistUUID(for: finalName)

        // Always open via `getPlaylist(with:creationMetadata:)` so iOS returns a WRITABLE
        // app-owned MPMediaPlaylist handle (returns existing playlist for `uuid` if it exists).
        let meta = MPMediaPlaylistCreationMetadata(name: finalName)
        meta.authorDisplayName = "Subcore"
        meta.descriptionText = description?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false
            ? description!
            : "Quietly curated and mutated by Subcore."

        let (playlist, openErr): (MPMediaPlaylist?, Error?) = await withCheckedContinuation { cont in
            MPMediaLibrary.default().getPlaylist(with: uuid, creationMetadata: meta) { pl, err in
                cont.resume(returning: (pl, err))
            }
        }
        guard let playlist else {
            if let openErr {
                lastSyncError = "Open playlist failed: \(describeError(openErr))"
            } else {
                lastSyncError = "Could not open Apple Music playlist \"\(finalName)\""
            }
            lastActionNote = lastSyncError
            return []
        }

        let existingStoreIDs = Set(playlist.items.map { $0.playbackStoreID }.filter { !$0.isEmpty })
        var synced: [String] = []
        var firstErrorMsg: String?

        for (index, rawId) in trackIds.enumerated() {
            let trimmedId = rawId.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmedId.isEmpty else { continue }

            // Already inside the Apple Music playlist — mark synced without duplicating
            if existingStoreIDs.contains(trimmedId) {
                synced.append(trimmedId)
                continue
            }

            if index > 0 {
                try? await Task.sleep(for: .milliseconds(650))
            }

            // Attempt 1: direct catalog productID add onto the playlist
            var addErr: Error? = await withCheckedContinuation { cont in
                playlist.addItem(withProductID: trimmedId) { err in
                    cont.resume(returning: err)
                }
            }

            // Attempt 2: two-stage add — resolve catalog track into library entities, then `playlist.add(items)`
            if addErr != nil {
                let (entities, libErr): ([MPMediaEntity], Error?) = await withCheckedContinuation { cont in
                    MPMediaLibrary.default().addItem(withProductID: trimmedId) { items, err in
                        cont.resume(returning: (items, err))
                    }
                }
                let mediaItems = entities.compactMap { $0 as? MPMediaItem }
                if !mediaItems.isEmpty {
                    try? await Task.sleep(for: .milliseconds(450))
                    addErr = await withCheckedContinuation { cont in
                        playlist.add(mediaItems) { err in
                            cont.resume(returning: err)
                        }
                    }
                } else {
                    // Attempt 3: wait for iCloud Music Library to settle and retry productID add once
                    try? await Task.sleep(for: .milliseconds(900))
                    let retryErr: Error? = await withCheckedContinuation { cont in
                        playlist.addItem(withProductID: trimmedId) { err in
                            cont.resume(returning: err)
                        }
                    }
                    addErr = retryErr ?? libErr
                }
            }

            if let err = addErr {
                if firstErrorMsg == nil {
                    firstErrorMsg = "\(trimmedId): \(describeError(err))"
                }
            } else {
                synced.append(trimmedId)
            }
        }

        if let firstErrorMsg {
            lastSyncError = firstErrorMsg
        } else if !synced.isEmpty {
            lastSyncError = nil
        }

        if !synced.isEmpty {
            lastActionNote = "Synced \(synced.count) track\(synced.count == 1 ? "" : "s") to \"\(finalName)\""
        }
        return synced
    }

    /// Plays the agent's curated track list directly via Apple Music starting at `startAtIndex`.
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
        lastActionNote = "Playing curated playlist (\(ordered.count) tracks)"
        Task {
            try? await Task.sleep(for: .milliseconds(700))
            await syncNowPlayingToHub()
        }
    }
}
