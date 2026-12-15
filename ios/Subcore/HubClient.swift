import Foundation
import SwiftUI
import UIKit

@MainActor
final class HubClient: ObservableObject {
    private static let urlKey = "subcore.hubBaseURL"
    private static let tokenAccount = "ios_ingest_token"
    private static let bubbleColorKey = "subcore.agentBubbleColorHex"
    private static let chatTextScaleKey = "subcore.chatTextScale"
    private static let selectedVoiceKey = "subcore.selectedVoice"
    private static let voicesByAgentKey = "subcore.voicesByAgent.v1"
    private static let activeAgentKey = "subcore.activeAgentId"
    private static let themeModeKey = "subcore.themeMode"
    private static let liveVisionResolutionKey = "subcore.liveVisionResolution"
    private static let liveVisionThermalFallbackKey = "subcore.liveVisionThermalFallback"
    private static let liveVisionLocalOnlyKey = "subcore.liveVisionLocalOnly"

    @Published var hubBaseURL: String {
        didSet {
            UserDefaults.standard.set(hubBaseURL.trimmingCharacters(in: .whitespacesAndNewlines), forKey: Self.urlKey)
        }
    }

    @Published var agentBubbleColorHex: String {
        didSet {
            UserDefaults.standard.set(agentBubbleColorHex, forKey: Self.bubbleColorKey)
        }
    }

    @Published var chatTextScale: Double {
        didSet {
            UserDefaults.standard.set(chatTextScale, forKey: Self.chatTextScaleKey)
        }
    }

    @Published var voicesByAgent: [String: String] {
        didSet {
            UserDefaults.standard.set(voicesByAgent, forKey: Self.voicesByAgentKey)
        }
    }

    var selectedVoice: String {
        get { voice(for: activeAgentId) }
        set { setVoice(newValue, for: activeAgentId) }
    }

    func voice(for agentId: String? = nil) -> String {
        let target = (agentId?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0.isEmpty ? nil : $0 } ?? activeAgentId
        if let v = voicesByAgent[target]?.trimmingCharacters(in: .whitespacesAndNewlines), !v.isEmpty {
            return v
        }
        if let v = agents.first(where: { $0.id == target })?.ttsVoice?.trimmingCharacters(in: .whitespacesAndNewlines), !v.isEmpty {
            return v
        }
        if let v = inboxDms.first(where: { $0.agentId == target })?.ttsVoice?.trimmingCharacters(in: .whitespacesAndNewlines), !v.isEmpty {
            return v
        }
        return "am_michael"
    }

    func setVoice(_ voiceId: String, for agentId: String? = nil) {
        let clean = voiceId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty else { return }
        let target = (agentId?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0.isEmpty ? nil : $0 } ?? activeAgentId
        if voicesByAgent[target] != clean {
            voicesByAgent[target] = clean
        }
    }

    @Published var themeMode: SubcoreThemeMode {
        didSet {
            UserDefaults.standard.set(themeMode.rawValue, forKey: Self.themeModeKey)
        }
    }

    @Published var liveVisionResolution: Int { didSet { UserDefaults.standard.set(liveVisionResolution, forKey: Self.liveVisionResolutionKey) } }
    @Published var liveVisionThermalFallback: Bool { didSet { UserDefaults.standard.set(liveVisionThermalFallback, forKey: Self.liveVisionThermalFallbackKey) } }
    @Published var liveVisionLocalOnlyLock: Bool { didSet { UserDefaults.standard.set(liveVisionLocalOnlyLock, forKey: Self.liveVisionLocalOnlyKey) } }

    var agentBubbleColor: Color {
        Color(hexString: agentBubbleColorHex)
    }

    @Published var iosIngestToken: String {
        didSet {
            KeychainHelper.save(iosIngestToken.trimmingCharacters(in: .whitespacesAndNewlines), account: Self.tokenAccount)
        }
    }

    @Published var snapshot: LiveSnapshot?
    @Published var checkins: [ScheduledCheckin] = []
    @Published var actuatorActions: [ActuatorActionLog] = []
    @Published var recentActivations: [BrainActivationEvent] = []
    @Published var totem: TotemHubSnapshot?
    @Published var bluesky: BskySnapshot?
    @Published var autonomic: AutonomicSnapshot?
    @Published var vision: VisionStateSnapshot?
    @Published var fabric: FabricSnapshot?
    @Published var screenTime: ScreenTimeSnapshot?
    @Published var screenTimeByRange: [ScreenTimeRange: ScreenTimeSnapshot] = [:]
    @Published var sandboxes: [RegisteredSandbox] = []
    @Published var sandboxLivePorts: [Int] = []
    @Published var activeConnections: [String: ConnectionRuleState] = [:]
    @Published var agents: [AgentProfileItem] = []
    @Published var activeAgentId: String {
        didSet {
            UserDefaults.standard.set(activeAgentId, forKey: Self.activeAgentKey)
        }
    }
    @Published var backchannelMessages: [BackchannelMessageItem] = []
    @Published var backchannelParticipants: [BackchannelParticipant] = []
    @Published var backchannelActiveAgents: [BackchannelAgentActivity] = []
    @Published var backchannelTasks: [BackchannelTaskItem] = []
    @Published var backchannelAutoReply: Bool = true
    @Published var activeRoomId: String = "general"
    @Published var activeRoomMeta: RoomMetaItem?
    @Published var inboxDms: [DmThreadSummary] = []
    @Published var inboxRooms: [RoomThreadSummary] = []
    @Published var inboxLoaded: Bool = false
    @Published var inboxReadMap: [String: Int] = InboxReadStore.load()
    struct PendingOutgoingChat {
        var text: String?
        var imageData: Data?
        var image: UIImage?
    }

    private var snapshotCache: [String: LiveSnapshot] = [:]
    private var snapshotRefreshSeq: Int = 0
    private var backchannelRefreshSeq: Int = 0
    private var inboxRefreshSeq: Int = 0
    private var lastSnapshotData: Data?
    private var snapshotHasUnpublishedTelemetry: Bool = false
    private var lastBackchannelData: Data?
    private var lastInboxData: Data?
    private var lastActivationsData: Data?
    @Published var isConnected: Bool = false
    @Published var isSyncing: Bool = false
    @Published var sendingAgentIds: Set<String> = []
    @Published var pendingOutgoingByAgent: [String: PendingOutgoingChat] = [:]
    @Published var olderChatMessages: [ChatMessage] = []
    @Published var hasMoreChatHistory: Bool = true
    @Published var isLoadingOlderChat: Bool = false
    @Published var isExploring: Bool = false
    @Published var lastError: String?
    @Published var statusBanner: String?

    var isSending: Bool {
        sendingAgentIds.contains(activeAgentId)
    }

    func isSending(agentId: String) -> Bool {
        sendingAgentIds.contains(agentId)
    }

    var pendingOutgoingMessage: String? {
        pendingOutgoingByAgent[activeAgentId]?.text
    }

    var pendingOutgoingImageData: Data? {
        pendingOutgoingByAgent[activeAgentId]?.imageData
    }

    var pendingOutgoingImage: UIImage? {
        pendingOutgoingByAgent[activeAgentId]?.image
    }

    var combinedChatMessages: [ChatMessage] {
        let live = snapshot?.chatHistory ?? []
        if olderChatMessages.isEmpty { return live }
        let liveIds = Set(live.compactMap(\.id))
        let filteredOlder = olderChatMessages.filter { msg in
            if let id = msg.id { return !liveIds.contains(id) }
            return true
        }
        return filteredOlder + live
    }

    private let session: URLSession

    init() {
        let saved = UserDefaults.standard.string(forKey: Self.urlKey) ?? ""
        self.hubBaseURL = saved
        self.agentBubbleColorHex = UserDefaults.standard.string(forKey: Self.bubbleColorKey) ?? SubcoreTheme.defaultAgentBubbleHex
        let savedScale = UserDefaults.standard.double(forKey: Self.chatTextScaleKey)
        self.chatTextScale = savedScale >= 0.85 ? min(1.40, savedScale) : 1.06
        var savedVoices = (UserDefaults.standard.dictionary(forKey: Self.voicesByAgentKey) as? [String: String]) ?? [:]
        if savedVoices["primary"] == nil,
           let legacyVoice = UserDefaults.standard.string(forKey: Self.selectedVoiceKey)?.trimmingCharacters(in: .whitespacesAndNewlines),
           !legacyVoice.isEmpty {
            savedVoices["primary"] = legacyVoice
        }
        self.voicesByAgent = savedVoices
        let savedTheme = UserDefaults.standard.string(forKey: Self.themeModeKey) ?? SubcoreThemeMode.dark.rawValue
        self.themeMode = SubcoreThemeMode(rawValue: savedTheme) ?? .dark
        let savedRes = UserDefaults.standard.integer(forKey: Self.liveVisionResolutionKey)
        self.liveVisionResolution = [192, 256, 320].contains(savedRes) ? savedRes : 256
        self.liveVisionThermalFallback = UserDefaults.standard.object(forKey: Self.liveVisionThermalFallbackKey) == nil ? true : UserDefaults.standard.bool(forKey: Self.liveVisionThermalFallbackKey)
        self.liveVisionLocalOnlyLock = UserDefaults.standard.object(forKey: Self.liveVisionLocalOnlyKey) == nil ? true : UserDefaults.standard.bool(forKey: Self.liveVisionLocalOnlyKey)
        self.activeAgentId = UserDefaults.standard.string(forKey: Self.activeAgentKey) ?? "primary"
        self.iosIngestToken = KeychainHelper.load(account: Self.tokenAccount)

        let cfg = URLSessionConfiguration.default
        cfg.timeoutIntervalForRequest = 75
        cfg.timeoutIntervalForResource = 90
        self.session = URLSession(configuration: cfg)
    }

    var isHubLocalOrTailscale: Bool {
        guard let host = normalizedBaseURL?.host?.lowercased(), !host.isEmpty else { return false }
        if host == "localhost" || host == "::1" || host.hasSuffix(".local") || host.hasSuffix(".ts.net")
            || host.hasPrefix("127.") || host.hasPrefix("10.") || host.hasPrefix("192.168.") {
            return true
        }
        let octets = host.split(separator: ".").compactMap { Int($0) }
        return octets.count == 4 && ((octets[0] == 172 && (16...31).contains(octets[1])) || (octets[0] == 100 && (64...127).contains(octets[1])))
    }

    var isConfigured: Bool {
        normalizedBaseURL != nil
    }

    var normalizedBaseURL: URL? {
        var raw = hubBaseURL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !raw.isEmpty else { return nil }
        if !raw.hasPrefix("http://") && !raw.hasPrefix("https://") {
            let looksLocalOrPort = raw.contains(":")
                || raw.hasPrefix("10.")
                || raw.hasPrefix("100.")
                || raw.hasPrefix("192.168.")
                || raw.hasPrefix("172.")
                || raw.hasPrefix("127.")
                || raw.hasPrefix("localhost")
            raw = (looksLocalOrPort ? "http://" : "https://") + raw
        }
        while raw.hasSuffix("/") {
            raw.removeLast()
        }
        return URL(string: raw)
    }

    private func endpoint(_ path: String, scopedToAgent: Bool = true, agentId: String? = nil) throws -> URL {
        guard let base = normalizedBaseURL else {
            throw HubError.notConfigured
        }
        var full = base.absoluteString + path
        let targetAgent = agentId ?? (scopedToAgent ? activeAgentId : "")
        if !targetAgent.isEmpty
            && !path.hasPrefix("/api/agents")
            && !path.hasPrefix("/api/backchannel")
            && !path.hasPrefix("/api/inbox")
            && !path.hasPrefix("/api/rooms")
            && !path.contains("agent=")
        {
            let sep = path.contains("?") ? "&" : "?"
            full += "\(sep)agent=\(targetAgent.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? targetAgent)"
        }
        guard let url = URL(string: full) else {
            throw HubError.notConfigured
        }
        return url
    }

    func resolvedAssetURL(_ rawPath: String, ownerAgentId: String? = nil) -> URL? {
        let trimmed = rawPath.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        if trimmed.hasPrefix("http://") || trimmed.hasPrefix("https://") {
            return URL(string: trimmed)
        }
        guard let base = normalizedBaseURL else { return nil }
        var suffix = trimmed.hasPrefix("/") ? trimmed : "/" + trimmed
        let targetAgent = ownerAgentId ?? activeAgentId
        if !targetAgent.isEmpty
            && (ownerAgentId != nil || targetAgent != "primary")
            && !suffix.contains("agent=")
            && (suffix.hasPrefix("/gallery/") || suffix.hasPrefix("/sandbox/"))
        {
            let sep = suffix.contains("?") ? "&" : "?"
            suffix += "\(sep)agent=\(targetAgent.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? targetAgent)"
        }
        return URL(string: base.absoluteString + suffix)
    }

    private func decodeError(_ data: Data, status: Int) -> String {
        if let text = String(data: data, encoding: .utf8), !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return "HTTP \(status): \(text)"
        }
        return "HTTP \(status)"
    }

    private nonisolated static func decodeJSON<T: Decodable & Sendable>(_ type: T.Type, from data: Data) async throws -> T {
        try await Task.detached(priority: .userInitiated) {
            try JSONDecoder().decode(type, from: data)
        }.value
    }

    private nonisolated static func decodeJSONUnchecked<T: Decodable>(_ type: T.Type, from data: Data) async throws -> T {
        try await Task.detached(priority: .userInitiated) {
            try JSONDecoder().decode(type, from: data)
        }.value
    }

    private nonisolated static func buildImageRequestBody(
        imageData: Data,
        mimeType: String,
        source: String?,
        caption: String?,
        replyToKey: String,
        replyToId: Int?
    ) async throws -> Data {
        try await Task.detached(priority: .userInitiated) {
            var body: [String: Any] = [
                "image_base64": imageData.base64EncodedString(),
                "mime_type": mimeType,
            ]
            if let source {
                body["source"] = source
            }
            if let caption, !caption.isEmpty {
                body["caption"] = caption
            }
            if let replyToId {
                body[replyToKey] = replyToId
            }
            return try JSONSerialization.data(withJSONObject: body)
        }.value
    }

    func refreshAll() async {
        guard isConfigured else {
            isConnected = false
            lastError = "Enter a valid hub URL (e.g. http://100.x.y.z:8080)."
            return
        }
        isSyncing = true
        defer { isSyncing = false }
        await refreshAgents()
        await refreshInbox()
        await refreshSnapshot()
        await refreshRoom(activeRoomId)
        if isConnected {
            flashStatus("Connected to Mac Hub")
            await PushNotificationManager.shared.syncTokenToHubIfPossible(force: true)
            await MusicController.shared.syncNowPlayingToHub()
            await refreshCheckins()
            await refreshConnections()
            await refreshVoiceSetting()
            await refreshActuators()
            await refreshTotem()
            await refreshSandboxes()
        }
    }

    func refreshSandboxes() async {
        do {
            let url = try endpoint("/api/sandboxes")
            let (data, resp) = try await session.data(from: url)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            let decoded = try JSONDecoder().decode(SandboxesListResponse.self, from: data)
            self.sandboxes = decoded.sandboxes
            self.sandboxLivePorts = decoded.livePorts ?? []
        } catch {
            // Keep existing list on transient error
        }
    }

    func deleteSandbox(id: String) async -> Bool {
        do {
            let encoded = id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? id
            let url = try endpoint("/api/sandboxes/\(encoded)")
            var req = URLRequest(url: url)
            req.httpMethod = "DELETE"
            let (_, resp) = try await session.data(for: req)
            let ok = (resp as? HTTPURLResponse).map { (200..<300).contains($0.statusCode) } ?? false
            await refreshSandboxes()
            return ok
        } catch {
            return false
        }
    }

    func saveSandbox(
        id: String,
        name: String,
        entryUrl: String,
        description: String?,
        repo: String?,
        benchCmd: String?
    ) async -> Bool {
        do {
            let url = try endpoint("/api/sandboxes")
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            let body: [String: Any?] = [
                "id": id.isEmpty ? name : id,
                "name": name,
                "dir": id.isEmpty ? name : id,
                "entry_url": entryUrl,
                "description": (description?.isEmpty == false) ? description : nil,
                "repo": (repo?.isEmpty == false) ? repo : nil,
                "bench_cmd": (benchCmd?.isEmpty == false) ? benchCmd : nil,
            ]
            let compact = body.compactMapValues { $0 }
            req.httpBody = try JSONSerialization.data(withJSONObject: compact)
            let (_, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return false }
            await refreshSandboxes()
            return true
        } catch {
            return false
        }
    }

    func fetchWorkspaceFile(path: String, agentId: String? = nil) async throws -> WorkspaceFileContent {
        let allowed = CharacterSet.urlQueryAllowed.subtracting(CharacterSet(charactersIn: "&=+#"))
        let encoded = path.addingPercentEncoding(withAllowedCharacters: allowed) ?? path
        let url = try endpoint("/api/file?path=\(encoded)", agentId: agentId)
        let (data, resp) = try await session.data(from: url)
        guard let http = resp as? HTTPURLResponse else {
            throw HubError.server("Invalid response")
        }
        guard (200..<300).contains(http.statusCode) else {
            throw HubError.server(decodeError(data, status: http.statusCode))
        }
        return try await Self.decodeJSONUnchecked(WorkspaceFileContent.self, from: data)
    }

    func flushCachedSnapshot() {
        guard snapshotHasUnpublishedTelemetry, let cached = snapshotCache[activeAgentId] else { return }
        snapshotHasUnpublishedTelemetry = false
        snapshot = cached
    }

    func refreshSnapshot(chatOnlyDiff: Bool = false) async {
        let targetAgentId = activeAgentId
        snapshotRefreshSeq += 1
        let seq = snapshotRefreshSeq
        do {
            let url = try endpoint("/api/snapshot", agentId: targetAgentId)
            let (data, resp) = try await session.data(from: url)
            guard seq == snapshotRefreshSeq, targetAgentId == self.activeAgentId else { return }
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
                throw HubError.server(decodeError(data, status: code))
            }
            if !isConnected { isConnected = true }
            if lastError != nil { lastError = nil }
            if let prevData = lastSnapshotData, prevData == data {
                if !chatOnlyDiff { flushCachedSnapshot() }
                return
            }
            let decoded = try await Self.decodeJSONUnchecked(LiveSnapshot.self, from: data)
            guard seq == snapshotRefreshSeq, targetAgentId == self.activeAgentId else { return }
            self.lastSnapshotData = data
            self.snapshotCache[targetAgentId] = decoded
            // Clear optimistic pending bubble as soon as the server history contains it in the recent tail.
            if var pending = self.pendingOutgoingByAgent[targetAgentId],
               let pendingText = pending.text,
               decoded.chatHistory.suffix(6).contains(where: {
                   $0.role == "user" && $0.content.trimmingCharacters(in: .whitespacesAndNewlines) == pendingText
               }) {
                pending.text = nil
                if pending.image == nil && pending.imageData == nil {
                    self.pendingOutgoingByAgent.removeValue(forKey: targetAgentId)
                } else {
                    self.pendingOutgoingByAgent[targetAgentId] = pending
                }
            }
            if let pl = decoded.playlist, !pl.unsyncedTrackIds.isEmpty {
                Task { await self.syncAgentPlaylistIfNeeded(pl) }
            }
            if chatOnlyDiff, let prev = self.snapshot, !decoded.hasChatVisibleDifference(from: prev) {
                self.snapshotHasUnpublishedTelemetry = true
                return
            }
            self.snapshotHasUnpublishedTelemetry = false
            self.snapshot = decoded
            if self.actuatorActions != decoded.recentActions {
                self.actuatorActions = decoded.recentActions
            }
        } catch {
            if self.isConnected { self.isConnected = false }
            let msg = error.localizedDescription
            if self.lastError != msg { self.lastError = msg }
        }
    }

    func syncCorosNow() async {
        isSyncing = true
        defer { isSyncing = false }
        do {
            var req = URLRequest(url: try endpoint("/api/sync"))
            req.httpMethod = "POST"
            let (data, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
                throw HubError.server(decodeError(data, status: code))
            }
            let decoded = try JSONDecoder().decode(LiveSnapshot.self, from: data)
            self.snapshot = decoded
            self.isConnected = true
            self.lastError = nil
            flashStatus("Sensors synced")
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func sendChatOrCommand(_ rawText: String, replyToId: Int? = nil) async {
        let trimmed = rawText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !isSending else { return }

        if trimmed == "/sync" {
            await syncCorosNow()
            return
        }
        if trimmed == "/dream" {
            await triggerDreamCycle()
            return
        }
        if trimmed.hasPrefix("/note ") {
            let note = String(trimmed.dropFirst(6))
            await logNote(note)
            return
        }
        if trimmed == "/tinker" || trimmed.hasPrefix("/tinker ") {
            let idea = String(trimmed.dropFirst(7)).trimmingCharacters(in: .whitespacesAndNewlines)
            await triggerCuriosityForage(topic: idea.isEmpty ? nil : idea, mode: "sandbox_tinker")
            return
        }
        if trimmed == "/art" || trimmed.hasPrefix("/art ") {
            let topic = String(trimmed.dropFirst(4)).trimmingCharacters(in: .whitespacesAndNewlines)
            await triggerCuriosityForage(topic: topic.isEmpty ? nil : topic, mode: "visual_art")
            return
        }
        if trimmed == "/explore" || trimmed.hasPrefix("/explore ") {
            let topic = String(trimmed.dropFirst(8)).trimmingCharacters(in: .whitespacesAndNewlines)
            await triggerCuriosityForage(topic: topic.isEmpty ? nil : topic, mode: nil)
            return
        }
        if trimmed == "/revisit" {
            await triggerCuriosityForage(topic: nil, mode: "revisit")
            return
        }

        let targetAgentId = activeAgentId
        sendingAgentIds.insert(targetAgentId)
        pendingOutgoingByAgent[targetAgentId] = PendingOutgoingChat(text: trimmed)

        // Ask iOS for background execution time so leaving or locking the phone right after
        // tapping Send still finishes delivering the request to the Mac Hub cleanly.
        var bgTaskId: UIBackgroundTaskIdentifier = .invalid
        bgTaskId = UIApplication.shared.beginBackgroundTask(withName: "SubcoreSendMessage") {
            if bgTaskId != .invalid {
                UIApplication.shared.endBackgroundTask(bgTaskId)
                bgTaskId = .invalid
            }
        }
        defer {
            sendingAgentIds.remove(targetAgentId)
            pendingOutgoingByAgent.removeValue(forKey: targetAgentId)
            if bgTaskId != .invalid {
                UIApplication.shared.endBackgroundTask(bgTaskId)
                bgTaskId = .invalid
            }
        }

        do {
            var req = URLRequest(url: try endpoint("/api/message", agentId: targetAgentId))
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            var payload: [String: Any] = [
                "text": trimmed,
                "source": "ios",
            ]
            if let replyToId {
                payload["reply_to_id"] = replyToId
            }
            req.httpBody = try JSONSerialization.data(withJSONObject: payload)
            let (data, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
                throw HubError.server(decodeError(data, status: code))
            }
            let reply = try await Self.decodeJSONUnchecked(ChatReply.self, from: data)
            if reply.silentClosure == true {
                flashStatus("Seen · 0 tokens")
            }
            if activeAgentId == targetAgentId {
                lastSnapshotData = nil
                await refreshSnapshot()
            } else {
                snapshotCache.removeValue(forKey: targetAgentId)
                await refreshInbox()
            }
        } catch {
            // If iOS suspended the socket after backgrounding, the Mac hub still finishes
            // generating the reply and pushes it via APNs; avoid a spurious offline error.
            let isBackgroundDisconnect = UIApplication.shared.applicationState != .active
            if !isBackgroundDisconnect {
                self.lastError = error.localizedDescription
            }
        }
    }

    func logNote(_ note: String) async {
        do {
            var req = URLRequest(url: try endpoint("/api/note"))
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try JSONEncoder().encode(["note": note])
            let (data, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
                throw HubError.server(decodeError(data, status: code))
            }
            flashStatus("Episodic note logged")
            await refreshSnapshot()
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func triggerDreamCycle() async {
        isSyncing = true
        defer { isSyncing = false }
        do {
            var req = URLRequest(url: try endpoint("/api/dream"))
            req.httpMethod = "POST"
            let (data, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
                throw HubError.server(decodeError(data, status: code))
            }
            let summary = try JSONDecoder().decode(SleepCycleSummary.self, from: data)
            flashStatus("Dream saved (\(summary.eventsProcessed) events)")
            await refreshSnapshot()
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func togglePlasticity() async {
        do {
            var req = URLRequest(url: try endpoint("/api/plasticity"))
            req.httpMethod = "POST"
            let (_, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                throw HubError.server("Failed to toggle plasticity")
            }
            await refreshSnapshot()
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func sendIosSignal(_ payload: IosSignalPayload) async {
        do {
            let enriched = IosTelemetryBridge.enrich(payload)
            var req = URLRequest(url: try endpoint("/api/ingest/ios"))
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            let tok = iosIngestToken.trimmingCharacters(in: .whitespacesAndNewlines)
            if !tok.isEmpty {
                req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
            }
            req.httpBody = try JSONEncoder().encode(enriched)
            let (data, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
                throw HubError.server(decodeError(data, status: code))
            }
            let res = try JSONDecoder().decode(IosIngestResponse.self, from: data)
            let fired = res.triggeredActions.count
            if res.plasticityAutoLocked {
                flashStatus("Travel lock enabled")
            } else if fired > 0 {
                flashStatus("Sent · \(fired) reflex action\(fired == 1 ? "" : "s") fired")
            } else {
                flashStatus("iOS signal fused into Thalamus")
            }
            await refreshSnapshot()
            await refreshActuators()
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func registerApnsDeviceToken(_ token: String, environment: String, deviceName: String) async -> Bool {
        do {
            var req = URLRequest(url: try endpoint("/api/ios/device-token"))
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            let tok = iosIngestToken.trimmingCharacters(in: .whitespacesAndNewlines)
            if !tok.isEmpty {
                req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
            }
            req.httpBody = try JSONEncoder().encode([
                "device_token": token,
                "environment": environment,
                "device_name": deviceName,
            ])
            let (_, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                return false
            }
            return true
        } catch {
            return false
        }
    }

    func reportIosMusicState(
        isPlaying: Bool,
        title: String?,
        artist: String?,
        album: String?,
        auxMode: String
    ) async {
        do {
            var req = URLRequest(url: try endpoint("/api/ios/music-state"))
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            let tok = iosIngestToken.trimmingCharacters(in: .whitespacesAndNewlines)
            if !tok.isEmpty {
                req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
            }
            var body: [String: Any] = [
                "is_playing": isPlaying,
                "aux_mode": auxMode,
            ]
            if let title, !title.isEmpty { body["title"] = title }
            if let artist, !artist.isEmpty { body["artist"] = artist }
            if let album, !album.isEmpty { body["album"] = album }
            req.httpBody = try JSONSerialization.data(withJSONObject: body)
            _ = try await session.data(for: req)
        } catch {}
    }

    func markPlaylistSynced(_ trackIds: [String]) async {
        guard !trackIds.isEmpty else { return }
        do {
            var req = URLRequest(url: try endpoint("/api/playlist/mark-synced"))
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            let tok = iosIngestToken.trimmingCharacters(in: .whitespacesAndNewlines)
            if !tok.isEmpty {
                req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
            }
            req.httpBody = try JSONEncoder().encode(["track_ids": trackIds])
            _ = try await session.data(for: req)
        } catch {}
    }

    func syncAgentPlaylistIfNeeded(_ playlist: AgentPlaylistSnapshot?) async {
        guard let playlist, !playlist.unsyncedTrackIds.isEmpty else { return }
        guard !MusicController.shared.isSyncingPlaylist else { return }
        let synced = await MusicController.shared.syncAgentPlaylist(
            name: playlist.name,
            description: playlist.description,
            trackIds: playlist.unsyncedTrackIds
        )
        if !synced.isEmpty {
            await markPlaylistSynced(synced)
            flashStatus("Synced \(synced.count) track\(synced.count == 1 ? "" : "s") to Apple Music")
            await refreshSnapshot()
        }
    }

    func refreshCheckins() async {
        do {
            let (data, resp) = try await session.data(from: try endpoint("/api/checkins"))
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            self.checkins = try JSONDecoder().decode([ScheduledCheckin].self, from: data)
        } catch {}
    }

    func upsertCheckin(_ item: ScheduledCheckin) async {
        do {
            var req = URLRequest(url: try endpoint("/api/checkins"))
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try JSONEncoder().encode(item)
            let (_, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            await refreshCheckins()
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func deleteCheckin(id: Int) async {
        do {
            var req = URLRequest(url: try endpoint("/api/checkins/\(id)"))
            req.httpMethod = "DELETE"
            let (_, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            await refreshCheckins()
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func refreshActuators() async {
        do {
            let (data, resp) = try await session.data(from: try endpoint("/api/actuators"))
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            self.actuatorActions = try JSONDecoder().decode([ActuatorActionLog].self, from: data)
        } catch {}
    }

    func refreshTotem() async {
        do {
            let (data, resp) = try await session.data(from: try endpoint("/api/actuators/totem"))
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            self.totem = try JSONDecoder().decode(TotemHubSnapshot.self, from: data)
        } catch {}
    }

    func triggerTotemAction(action: String, target: String, setting: String? = nil, value: String? = nil) async {
        do {
            var req = URLRequest(url: try endpoint("/api/actuators/totem"))
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            var body: [String: Any] = [
                "action": action,
                "target": target,
                "reason": "Subcore iOS app",
            ]
            if let setting { body["setting"] = setting }
            if let value { body["value"] = value }
            req.httpBody = try JSONSerialization.data(withJSONObject: body)
            let (data, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
                throw HubError.server(decodeError(data, status: code))
            }
            let log = try JSONDecoder().decode(ActuatorActionLog.self, from: data)
            flashStatus("\(log.summary) (\(log.status))")
            await refreshTotem()
            await refreshActuators()
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func triggerCuriosityForage(topic: String?, mode: String?) async {
        guard !isExploring else { return }
        isExploring = true
        defer { isExploring = false }
        flashStatus(mode == "sandbox_tinker" ? "Tinkering in sandbox…" : "Exploring curiosity…")
        do {
            var req = URLRequest(url: try endpoint("/api/curiosity/forage"))
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            var body: [String: Any] = [:]
            if let topic, !topic.isEmpty { body["topic"] = topic }
            if let mode, !mode.isEmpty { body["mode"] = mode }
            req.httpBody = try JSONSerialization.data(withJSONObject: body)
            let (data, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
                throw HubError.server(decodeError(data, status: code))
            }
            let exp = try JSONDecoder().decode(AgentExperience.self, from: data)
            flashStatus(exp.mode == "sandbox_tinker" ? "Built \(exp.title)" : "Saved: \(exp.title)")
            await refreshSnapshot()
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func correctVibe(_ vibe: String) async {
        do {
            var req = URLRequest(url: try endpoint("/api/vibe/correct"))
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try JSONEncoder().encode(["vibe": vibe])
            let (_, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            flashStatus("Vibe trained → \(vibe)")
            await refreshSnapshot()
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func triggerDmnWander() async {
        guard !isExploring else { return }
        isExploring = true
        defer { isExploring = false }
        flashStatus("DMN drifting across memories…")
        do {
            var req = URLRequest(url: try endpoint("/api/dmn/wander"))
            req.httpMethod = "POST"
            let (_, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            flashStatus("DMN synthesis saved")
            await refreshSnapshot()
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func stopStudioLoop() async {
        do {
            var req = URLRequest(url: try endpoint("/api/studio/stop"))
            req.httpMethod = "POST"
            let (_, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            flashStatus("Stopping studio after current step…")
            await refreshSnapshot()
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func refreshBrainActivations() async {
        do {
            let url = try endpoint("/api/brain/activations")
            let (data, resp) = try await session.data(from: url)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            if let prev = lastActivationsData, prev == data { return }
            let decoded = try await Self.decodeJSONUnchecked([BrainActivationEvent].self, from: data)
            self.lastActivationsData = data
            if self.recentActivations != decoded {
                self.recentActivations = decoded
            }
        } catch {
            // Non-fatal telemetry poll
        }
    }

    func triggerMonologueThink() async {
        guard !isExploring else { return }
        isExploring = true
        defer { isExploring = false }
        flashStatus("Inner monologue thinking (local 3B)…")
        do {
            var req = URLRequest(url: try endpoint("/api/monologue/think"))
            req.httpMethod = "POST"
            let (_, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            flashStatus("New internal thought logged")
            await refreshSnapshot()
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func sendVoiceTurn(
        transcript: String,
        pcm16Base64: String?,
        sampleRate: Int = 16000,
        speakerHint: String? = nil,
        voice: String? = nil,
        includeLiveFrame: Bool = false,
        agentId: String? = nil
    ) async throws -> VoiceTurnResponse {
        var req = URLRequest(url: try endpoint("/api/voice/turn", agentId: agentId))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        var body: [String: Any] = [
            "transcript": transcript,
            "sample_rate": sampleRate,
            "voice": voice ?? self.voice(for: agentId),
        ]
        if let pcm = pcm16Base64, !pcm.isEmpty {
            body["pcm16_base64"] = pcm
        }
        if let hint = speakerHint, !hint.isEmpty {
            body["speaker_name_hint"] = hint
        }
        if includeLiveFrame {
            body["include_live_frame"] = true
        }
        req.httpBody = try JSONSerialization.data(withJSONObject: body)
        let (data, resp) = try await session.data(for: req)
        guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
            throw HubError.server(decodeError(data, status: code))
        }
        let decoded = try JSONDecoder().decode(VoiceTurnResponse.self, from: data)
        if !decoded.activations.isEmpty {
            self.recentActivations = decoded.activations + self.recentActivations.prefix(20)
        }
        Task { await self.refreshSnapshot() }
        return decoded
    }

    func streamVoiceTurn(
        transcript: String,
        pcm16Base64: String?,
        sampleRate: Int = 16000,
        voice: String? = nil,
        includeLiveFrame: Bool = false,
        agentId: String? = nil,
        onAudioChunk: @escaping @MainActor (Data) -> Void
    ) async throws {
        var req = URLRequest(url: try endpoint("/api/voice/turn/stream", agentId: agentId))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("text/event-stream", forHTTPHeaderField: "Accept")
        var body: [String: Any] = [
            "transcript": transcript,
            "sample_rate": sampleRate,
            "voice": voice ?? self.voice(for: agentId),
        ]
        if let pcm = pcm16Base64, !pcm.isEmpty { body["pcm16_base64"] = pcm }
        if includeLiveFrame { body["include_live_frame"] = true }
        req.httpBody = try JSONSerialization.data(withJSONObject: body)

        let (bytes, resp) = try await session.bytes(for: req)
        guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            let res = try await sendVoiceTurn(
                transcript: transcript, pcm16Base64: pcm16Base64, sampleRate: sampleRate,
                voice: voice, includeLiveFrame: includeLiveFrame, agentId: agentId
            )
            if let b64 = res.audioBase64, let data = Data(base64Encoded: b64) { onAudioChunk(data) }
            return
        }

        let decoder = JSONDecoder()
        for try await rawLine in bytes.lines {
            let line = rawLine.trimmingCharacters(in: .whitespacesAndNewlines)
            guard line.hasPrefix("data:") else { continue }
            let jsonStr = line.dropFirst(5).trimmingCharacters(in: .whitespaces)
            guard !jsonStr.isEmpty, jsonStr != "keep-alive",
                  let payload = jsonStr.data(using: .utf8),
                  let frame = try? decoder.decode(VoiceStreamFrame.self, from: payload) else { continue }
            if frame.type == "audio", let b64 = frame.audioBase64, let audioData = Data(base64Encoded: b64) {
                onAudioChunk(audioData)
            } else if frame.type == "done" {
                if let acts = frame.activations, !acts.isEmpty {
                    self.recentActivations = acts + self.recentActivations.prefix(20)
                }
                Task { await self.refreshSnapshot() }
            }
        }
    }

    func previewVoice(_ voiceId: String, agentId: String? = nil) async throws -> Data {
        var req = URLRequest(url: try endpoint("/api/voice/preview", agentId: agentId))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try JSONSerialization.data(withJSONObject: ["voice": voiceId])
        let (data, resp) = try await session.data(for: req)
        guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
            throw HubError.server(decodeError(data, status: code))
        }
        let decoded = try JSONDecoder().decode(VoicePreviewResponse.self, from: data)
        guard let audioData = Data(base64Encoded: decoded.audioBase64) else {
            throw HubError.server("Invalid preview audio")
        }
        return audioData
    }

    func refreshVoiceSetting(for agentId: String? = nil) async {
        let target = (agentId?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0.isEmpty ? nil : $0 } ?? activeAgentId
        guard let url = try? endpoint("/api/voice/voices", agentId: target) else { return }
        do {
            let (data, resp) = try await session.data(from: url)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            let decoded = try JSONDecoder().decode(VoiceCatalogResponse.self, from: data)
            let resolvedId = decoded.agentId ?? target
            setVoice(decoded.selectedVoice, for: resolvedId)
        } catch {}
    }

    func saveVoiceSetting(_ voiceId: String, for agentId: String? = nil) async {
        let target = (agentId?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0.isEmpty ? nil : $0 } ?? activeAgentId
        setVoice(voiceId, for: target)
        guard let url = try? endpoint("/api/config", agentId: target) else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["tts_voice": voiceId])
        if let (_, resp) = try? await session.data(for: req),
           let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) {
            await refreshAgents()
        }
    }

    func sendLiveVisionFrame(
        jpegData: Data,
        imuHeaderData: Data,
        lumaGrid: [Float],
        tier1Score: Float,
        panning: Bool,
        thermalMode: String,
        agentId: String? = nil
    ) async throws -> LiveVisionFrameResponse {
        if liveVisionLocalOnlyLock && !isHubLocalOrTailscale {
            throw HubError.server("Live Vision is restricted to local Wi-Fi or Tailscale networks in Settings.")
        }
        var req = URLRequest(url: try endpoint("/api/vision/live-frame", agentId: agentId))
        req.httpMethod = "POST"
        req.timeoutInterval = 35
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let body: [String: Any] = [
            "jpeg_base64": jpegData.base64EncodedString(),
            "imu_header_base64": imuHeaderData.base64EncodedString(),
            "luma_grid": lumaGrid,
            "tier1_score": tier1Score,
            "panning": panning,
            "thermal_mode": thermalMode,
            "voice": self.voice(for: agentId),
        ]
        req.httpBody = try JSONSerialization.data(withJSONObject: body)
        let (data, resp) = try await session.data(for: req)
        guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
            throw HubError.server(decodeError(data, status: code))
        }
        return try JSONDecoder().decode(LiveVisionFrameResponse.self, from: data)
    }

    func clearLiveVisionBuffer(agentId: String? = nil) async {
        guard let url = try? endpoint("/api/vision/live-frame", agentId: agentId) else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "DELETE"
        req.timeoutInterval = 5
        _ = try? await session.data(for: req)
    }

    func isConnectionEnabled(_ key: String) -> Bool {
        guard let rule = activeConnections[key] else { return true }
        return rule.enabled
    }

    func refreshConnections() async {
        guard let url = try? endpoint("/api/connections") else { return }
        do {
            let (data, resp) = try await session.data(from: url)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            let decoded = try JSONDecoder().decode(ConnectionsSnapshot.self, from: data)
            self.activeConnections = decoded.connections
        } catch {}
    }

    func refreshWorldSenses() async {
        await refreshConnections()
        if let url = try? endpoint("/api/bluesky"),
           let (data, resp) = try? await session.data(from: url),
           let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode),
           let decoded = try? JSONDecoder().decode(BskySnapshot.self, from: data) {
            self.bluesky = decoded
        }
        if let url = try? endpoint("/api/autonomic"),
           let (data, resp) = try? await session.data(from: url),
           let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode),
           let decoded = try? JSONDecoder().decode(AutonomicSnapshot.self, from: data) {
            self.autonomic = decoded
        }
        if let url = try? endpoint("/api/vision"),
           let (data, resp) = try? await session.data(from: url),
           let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode),
           let decoded = try? JSONDecoder().decode(VisionStateSnapshot.self, from: data) {
            self.vision = decoded
        }
        _ = await fetchScreenTime(range: .today)
    }

    @discardableResult
    func fetchScreenTime(range: ScreenTimeRange) async -> ScreenTimeSnapshot? {
        if let url = try? endpoint("/api/screen-time?range=\(range.rawValue)"),
           let (data, resp) = try? await session.data(from: url),
           let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode),
           let decoded = try? JSONDecoder().decode(ScreenTimeSnapshot.self, from: data) {
            self.screenTimeByRange[range] = decoded
            if range == .today {
                self.screenTime = decoded
            }
            return decoded
        }
        return self.screenTimeByRange[range]
    }

    func triggerBlueskyPulse() async {
        guard let url = try? endpoint("/api/bluesky/pulse") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        _ = try? await session.data(for: req)
        await refreshWorldSenses()
        await refreshSnapshot()
        flashStatus("Bluesky pulse complete")
    }

    func toggleAutonomic(_ enabled: Bool) async {
        guard let url = try? endpoint("/api/autonomic/toggle") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["enabled": enabled])
        if let (data, resp) = try? await session.data(for: req),
           let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode),
           let decoded = try? JSONDecoder().decode(AutonomicSnapshot.self, from: data) {
            self.autonomic = decoded
        }
    }

    func toggleVision(
        _ enabled: Bool,
        allowLlmGlances: Bool? = nil,
        intervalSec: Int? = nil,
        deviceIndex: String? = nil
    ) async {
        guard let url = try? endpoint("/api/vision/toggle") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        var body: [String: Any] = ["enabled": enabled]
        if let allowLlmGlances { body["allow_llm_glances"] = allowLlmGlances }
        if let intervalSec { body["interval_sec"] = intervalSec }
        if let deviceIndex { body["device_index"] = deviceIndex }
        req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        if let (data, resp) = try? await session.data(for: req),
           let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode),
           let decoded = try? JSONDecoder().decode(VisionStateSnapshot.self, from: data) {
            self.vision = decoded
        }
    }

    func triggerVisionGlance() async {
        guard let url = try? endpoint("/api/vision/glance") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        _ = try? await session.data(for: req)
        await refreshWorldSenses()
    }

    func sendImageMessage(
        imageData: Data,
        previewImage: UIImage? = nil,
        mimeType: String = "image/jpeg",
        caption: String?,
        replyToId: Int? = nil
    ) async {
        let targetAgentId = activeAgentId
        guard !sendingAgentIds.contains(targetAgentId) else { return }
        let cleanCaption = caption?.trimmingCharacters(in: .whitespacesAndNewlines)
        sendingAgentIds.insert(targetAgentId)
        pendingOutgoingByAgent[targetAgentId] = PendingOutgoingChat(
            text: (cleanCaption?.isEmpty == false) ? cleanCaption : nil,
            imageData: imageData,
            image: previewImage ?? UIImage(data: imageData)
        )

        var bgTaskId: UIBackgroundTaskIdentifier = .invalid
        bgTaskId = UIApplication.shared.beginBackgroundTask(withName: "SubcoreSendImage") {
            if bgTaskId != .invalid {
                UIApplication.shared.endBackgroundTask(bgTaskId)
                bgTaskId = .invalid
            }
        }
        defer {
            sendingAgentIds.remove(targetAgentId)
            pendingOutgoingByAgent.removeValue(forKey: targetAgentId)
            if bgTaskId != .invalid {
                UIApplication.shared.endBackgroundTask(bgTaskId)
                bgTaskId = .invalid
            }
        }

        do {
            var req = URLRequest(url: try endpoint("/api/chat/image", agentId: targetAgentId))
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try await Self.buildImageRequestBody(
                imageData: imageData,
                mimeType: mimeType,
                source: "ios",
                caption: cleanCaption,
                replyToKey: "reply_to_id",
                replyToId: replyToId
            )
            let (data, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
                throw HubError.server(decodeError(data, status: code))
            }
            _ = try? await Self.decodeJSONUnchecked(ChatImageUploadResponse.self, from: data)
            if activeAgentId == targetAgentId {
                lastSnapshotData = nil
                await refreshSnapshot()
            } else {
                snapshotCache.removeValue(forKey: targetAgentId)
                await refreshInbox()
            }
        } catch {
            let isBackgroundDisconnect = UIApplication.shared.applicationState != .active
            if !isBackgroundDisconnect {
                self.lastError = error.localizedDescription
            }
        }
    }

    func loadOlderChatMessages() async {
        guard !isLoadingOlderChat, hasMoreChatHistory else { return }
        let all = combinedChatMessages
        guard let oldestId = all.compactMap(\.id).min(), oldestId > 1 else {
            hasMoreChatHistory = false
            return
        }
        isLoadingOlderChat = true
        defer { isLoadingOlderChat = false }
        do {
            let url = try endpoint("/api/chat/messages?before_id=\(oldestId)&limit=40")
            let (data, resp) = try await session.data(from: url)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            let page = try JSONDecoder().decode(ChatMessagesPage.self, from: data)
            self.hasMoreChatHistory = page.hasMore
            if !page.messages.isEmpty {
                let existingIds = Set(olderChatMessages.compactMap(\.id))
                let fresh = page.messages.filter { msg in
                    if let id = msg.id { return !existingIds.contains(id) }
                    return true
                }
                self.olderChatMessages = fresh + self.olderChatMessages
            }
        } catch {}
    }

    func renameTotemDevice(deviceName: String, alias: String) async {
        do {
            var req = URLRequest(url: try endpoint("/api/actuators/totem/rename"))
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try JSONEncoder().encode([
                "device_name": deviceName,
                "alias": alias,
            ])
            let (_, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
            flashStatus("Light renamed")
            await refreshTotem()
        } catch {
            self.lastError = error.localizedDescription
        }
    }

    func fetchMonologuePage(beforeId: Int?) async -> MonologuePage? {
        let qs = beforeId.map { "?before_id=\($0)&limit=10" } ?? "?limit=5"
        guard let url = try? endpoint("/api/monologue/page\(qs)"),
              let (data, resp) = try? await session.data(from: url),
              let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode)
        else { return nil }
        return try? JSONDecoder().decode(MonologuePage.self, from: data)
    }

    func fetchActionsPage(beforeId: Int?) async -> ActionsPage? {
        let qs = beforeId.map { "?before_id=\($0)&limit=10" } ?? "?limit=5"
        guard let url = try? endpoint("/api/actions/page\(qs)"),
              let (data, resp) = try? await session.data(from: url),
              let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode)
        else { return nil }
        return try? JSONDecoder().decode(ActionsPage.self, from: data)
    }

    func fetchExperiencesPage(category: String, offset: Int, limit: Int = 10) async -> ExperiencesPage? {
        let qs = "?category=\(category)&offset=\(offset)&limit=\(limit)"
        guard let url = try? endpoint("/api/experiences/page\(qs)"),
              let (data, resp) = try? await session.data(from: url),
              let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode)
        else { return nil }
        return try? JSONDecoder().decode(ExperiencesPage.self, from: data)
    }

    func fetchFabric() async {
        guard let url = try? endpoint("/api/fabric"),
              let (data, resp) = try? await session.data(from: url),
              let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode),
              let decoded = try? JSONDecoder().decode(FabricSnapshot.self, from: data)
        else { return }
        self.fabric = decoded
    }

    func forgetFabricCell(_ cellId: Int) async {
        guard let url = try? endpoint("/api/fabric/forget") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["cell_id": cellId])
        _ = try? await session.data(for: req)
        await fetchFabric()
    }

    func markStoryViewed(id: Int) async {
        guard let url = try? endpoint("/api/stories/\(id)/view") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        _ = try? await session.data(for: req)
        await refreshSnapshot()
    }

    func reactToStory(id: Int, reaction: String) async {
        guard let url = try? endpoint("/api/stories/\(id)/react") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["reaction": reaction])
        _ = try? await session.data(for: req)
        await refreshSnapshot()
    }

    func replyToStory(id: Int, text: String) async -> Bool {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, let url = try? endpoint("/api/stories/\(id)/reply") else { return false }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["text": trimmed])
        do {
            let (_, resp) = try await session.data(for: req)
            let ok = (resp as? HTTPURLResponse).map { (200..<300).contains($0.statusCode) } ?? false
            if ok {
                flashStatus("Replied to story")
                await refreshSnapshot()
            }
            return ok
        } catch {
            return false
        }
    }

    func refreshAgents() async {
        guard let url = try? endpoint("/api/agents", scopedToAgent: false) else { return }
        do {
            let (data, resp) = try await session.data(from: url)
            guard (resp as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false else { return }
            let decoded = try JSONDecoder().decode(AgentsListResponse.self, from: data)
            agents = decoded.agents
            for ag in decoded.agents {
                if let v = ag.ttsVoice?.trimmingCharacters(in: .whitespacesAndNewlines), !v.isEmpty {
                    if voicesByAgent[ag.id] != v {
                        voicesByAgent[ag.id] = v
                    }
                }
            }
            if !agents.isEmpty && !agents.contains(where: { $0.id == activeAgentId }) {
                activeAgentId = decoded.activeId ?? agents[0].id
            }
        } catch {}
    }

    var switchableAgents: [(id: String, name: String, accent: String)] {
        if !agents.isEmpty {
            return agents.map { ($0.id, $0.name.isEmpty ? $0.id : $0.name, $0.accent ?? "#38bdf8") }
        }
        return inboxDms.map { ($0.agentId, $0.name.isEmpty ? $0.agentId : $0.name, $0.accent) }
    }

    func switchActiveAgent(to id: String) async {
        let target = id.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !target.isEmpty else { return }
        if target == activeAgentId {
            if snapshot == nil {
                await refreshSnapshot()
            }
            return
        }
        snapshotRefreshSeq += 1
        activeAgentId = target
        snapshotHasUnpublishedTelemetry = false
        snapshot = snapshotCache[target]
        lastSnapshotData = nil
        lastActivationsData = nil
        olderChatMessages = []
        hasMoreChatHistory = true
        bluesky = nil
        vision = nil
        if let url = try? endpoint("/api/agents/\(target)/activate", scopedToAgent: false) {
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            _ = try? await session.data(for: req)
        }
        await refreshSnapshot()
        await refreshAgents()
        await refreshVoiceSetting(for: target)
        await refreshConnections()
        await refreshSandboxes()
        await refreshWorldSenses()
    }

    func dmSummary(for agentId: String) -> DmThreadSummary? {
        inboxDms.first(where: { $0.agentId == agentId })
    }

    func roomSummary(for roomId: String) -> RoomThreadSummary? {
        inboxRooms.first(where: { $0.roomId == roomId })
    }

    func roomName(for roomId: String) -> String {
        if activeRoomMeta?.id == roomId, !activeRoomMeta!.name.isEmpty { return activeRoomMeta!.name }
        if let r = roomSummary(for: roomId), !r.name.isEmpty { return r.name }
        return roomId == "general" ? "General" : roomId
    }

    func isThreadUnread(kind: String, id: String, lastMessageId: Int?) -> Bool {
        guard let lastMessageId, lastMessageId > 0 else { return false }
        let readId = inboxReadMap[InboxReadStore.threadKey(kind: kind, id: id)] ?? 0
        return lastMessageId > readId
    }

    func markThreadRead(kind: String, id: String, messageId: Int?) {
        guard let messageId, messageId > 0 else { return }
        let key = InboxReadStore.threadKey(kind: kind, id: id)
        if (inboxReadMap[key] ?? 0) < messageId {
            inboxReadMap[key] = messageId
            InboxReadStore.save(inboxReadMap)
        }
    }

    func refreshInbox() async {
        guard let url = try? endpoint("/api/inbox", scopedToAgent: false) else { return }
        inboxRefreshSeq += 1
        let seq = inboxRefreshSeq
        do {
            let (data, resp) = try await session.data(from: url)
            guard seq == inboxRefreshSeq else { return }
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
                throw HubError.server(decodeError(data, status: code))
            }
            if !isConnected { isConnected = true }
            if lastError != nil { lastError = nil }
            if let prev = lastInboxData, prev == data {
                if !inboxLoaded { inboxLoaded = true }
                return
            }
            let decoded = try await Self.decodeJSONUnchecked(InboxResponse.self, from: data)
            guard seq == inboxRefreshSeq else { return }
            lastInboxData = data
            if inboxDms != decoded.dms { inboxDms = decoded.dms }
            for dm in decoded.dms {
                if let v = dm.ttsVoice?.trimmingCharacters(in: .whitespacesAndNewlines), !v.isEmpty, voicesByAgent[dm.agentId] != v {
                    voicesByAgent[dm.agentId] = v
                }
            }
            if inboxRooms != decoded.rooms { inboxRooms = decoded.rooms }
            if !inboxLoaded { inboxLoaded = true }
            if agents.count != decoded.dms.count {
                Task { await self.refreshAgents() }
            }
        } catch {
            if isConnected { isConnected = false }
            let msg = error.localizedDescription
            if lastError != msg { lastError = msg }
        }
    }

    func selectRoom(_ roomId: String) async {
        let target = roomId.isEmpty ? "general" : roomId
        if activeRoomId != target {
            activeRoomId = target
            activeRoomMeta = nil
            lastBackchannelData = nil
            backchannelMessages = []
            backchannelParticipants = []
            backchannelActiveAgents = []
            backchannelTasks = []
        }
        await refreshRoom(target)
    }

    func refreshBackchannel() async {
        await refreshRoom(activeRoomId)
    }

    func refreshRoom(_ roomId: String? = nil) async {
        let target = (roomId?.isEmpty == false ? roomId! : activeRoomId)
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        guard let url = try? endpoint("/api/rooms/\(enc)", scopedToAgent: false) else { return }
        backchannelRefreshSeq += 1
        let reqSeq = backchannelRefreshSeq
        do {
            let (data, resp) = try await session.data(from: url)
            guard reqSeq == backchannelRefreshSeq else { return }
            guard (resp as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false else { return }
            if let prev = lastBackchannelData, prev == data, activeRoomId == target { return }
            let decoded = try await Self.decodeJSONUnchecked(BackchannelStateResponse.self, from: data)
            guard reqSeq == backchannelRefreshSeq else { return }
            lastBackchannelData = data
            activeRoomId = target
            if let meta = decoded.room, activeRoomMeta != meta { activeRoomMeta = meta }
            let nextAuto = decoded.autoReply ?? decoded.room?.autoReply ?? true
            if backchannelAutoReply != nextAuto { backchannelAutoReply = nextAuto }
            if backchannelMessages != decoded.messages { backchannelMessages = decoded.messages }
            if let parts = decoded.participants, backchannelParticipants != parts { backchannelParticipants = parts }
            let nextActive = decoded.activeAgents ?? []
            if backchannelActiveAgents != nextActive { backchannelActiveAgents = nextActive }
            if let tasks = decoded.tasks, backchannelTasks != tasks { backchannelTasks = tasks }
        } catch {}
    }

    func createRoom(name: String, memberIds: [String]) async -> RoomMetaItem? {
        guard let url = try? endpoint("/api/rooms", scopedToAgent: false) else { return nil }
        var req = URLRequest(url: url); req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["name": name, "member_ids": memberIds])
        guard let (data, resp) = try? await session.data(for: req),
              (resp as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false,
              let decoded = try? JSONDecoder().decode(RoomMutationResponse.self, from: data) else { return nil }
        lastInboxData = nil; await refreshInbox()
        return decoded.room
    }

    func updateRoom(roomId: String, name: String? = nil, memberIds: [String]? = nil, autoReply: Bool? = nil) async -> Bool {
        let enc = roomId.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? roomId
        guard let url = try? endpoint("/api/rooms/\(enc)", scopedToAgent: false) else { return false }
        var req = URLRequest(url: url); req.httpMethod = "PATCH"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        var body: [String: Any] = [:]
        if let name { body["name"] = name }
        if let memberIds { body["member_ids"] = memberIds }
        if let autoReply { body["auto_reply"] = autoReply }
        req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        guard let (_, resp) = try? await session.data(for: req),
              (resp as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false else { return false }
        lastInboxData = nil; lastBackchannelData = nil; await refreshInbox()
        if activeRoomId == roomId { await refreshRoom(roomId) }
        return true
    }

    func createAgent(name: String, tagline: String?, accent: String?) async -> String? {
        guard let url = try? endpoint("/api/agents", scopedToAgent: false) else { return nil }
        var req = URLRequest(url: url); req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        var body: [String: Any] = ["name": name]
        if let tagline, !tagline.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { body["tagline"] = tagline }
        if let accent, !accent.isEmpty { body["accent"] = accent }
        req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        guard let (data, resp) = try? await session.data(for: req),
              (resp as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false else { return nil }
        let decoded = try? JSONDecoder().decode(AgentCreateResponse.self, from: data)
        lastInboxData = nil; await refreshAgents(); await refreshInbox()
        return decoded?.agent?.id
    }

    func updateAgent(id: String, name: String? = nil, tagline: String? = nil, accent: String? = nil) async -> Bool {
        let enc = id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? id
        guard let url = try? endpoint("/api/agents/\(enc)", scopedToAgent: false) else { return false }
        var req = URLRequest(url: url); req.httpMethod = "PATCH"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        var body: [String: Any] = [:]
        if let name { body["name"] = name }
        if let tagline { body["tagline"] = tagline.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? NSNull() : tagline }
        if let accent, !accent.isEmpty { body["accent"] = accent }
        req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        guard let (_, resp) = try? await session.data(for: req),
              (resp as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false else { return false }
        lastInboxData = nil; await refreshAgents(); await refreshInbox()
        if activeAgentId == id { await refreshSnapshot() }
        return true
    }

    func deleteAgent(id: String, purgeData: Bool = true) async -> Bool {
        let target = id.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !target.isEmpty, target != "primary" else { return false }
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        guard let url = try? endpoint("/api/agents/\(enc)?purge_data=\(purgeData ? "true" : "false")", scopedToAgent: false) else { return false }
        var req = URLRequest(url: url); req.httpMethod = "DELETE"
        guard let (data, resp) = try? await session.data(for: req),
              (resp as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false else { return false }
        let decoded = try? JSONDecoder().decode(AgentDeleteResponse.self, from: data)
        snapshotCache.removeValue(forKey: target)
        lastInboxData = nil
        await refreshAgents()
        await refreshInbox()
        if activeAgentId == target {
            await switchActiveAgent(to: decoded?.activeId ?? "primary")
        }
        return true
    }

    func reactToChatMessage(messageId: Int, emoji: String) async {
        guard let url = try? endpoint("/api/chat/react") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: [
            "message_id": messageId,
            "emoji": emoji,
        ])
        do {
            let (_, resp) = try await session.data(for: req)
            if (resp as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false {
                await refreshSnapshot()
            }
        } catch {}
    }

    func sendBackchannelMessage(_ text: String, replyTo: Int? = nil, roomId: String? = nil) async -> Bool {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let target = (roomId?.isEmpty == false ? roomId! : activeRoomId)
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        guard !trimmed.isEmpty, let url = try? endpoint("/api/rooms/\(enc)/send", scopedToAgent: false) else { return false }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        var payload: [String: Any] = ["text": trimmed]
        if let replyTo {
            payload["reply_to"] = replyTo
        }
        req.httpBody = try? JSONSerialization.data(withJSONObject: payload)
        do {
            let (_, resp) = try await session.data(for: req)
            let ok = (resp as? HTTPURLResponse).map { (200..<300).contains($0.statusCode) } ?? false
            if ok {
                lastBackchannelData = nil
                await refreshRoom(target)
            }
            return ok
        } catch {
            return false
        }
    }

    func sendBackchannelImage(
        imageData: Data,
        mimeType: String = "image/jpeg",
        caption: String?,
        replyTo: Int? = nil,
        roomId: String? = nil
    ) async -> Bool {
        let target = (roomId?.isEmpty == false ? roomId! : activeRoomId)
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        guard let url = try? endpoint("/api/rooms/\(enc)/image", scopedToAgent: false) else { return false }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let cleanCaption = caption?.trimmingCharacters(in: .whitespacesAndNewlines)
        do {
            req.httpBody = try await Self.buildImageRequestBody(
                imageData: imageData,
                mimeType: mimeType,
                source: nil,
                caption: cleanCaption,
                replyToKey: "reply_to",
                replyToId: replyTo
            )
            let (_, resp) = try await session.data(for: req)
            let ok = (resp as? HTTPURLResponse).map { (200..<300).contains($0.statusCode) } ?? false
            if ok {
                lastBackchannelData = nil
                await refreshRoom(target)
            }
            return ok
        } catch {
            return false
        }
    }

    func reactToBackchannelMessage(messageId: Int, emoji: String, roomId: String? = nil) async {
        let target = (roomId?.isEmpty == false ? roomId! : activeRoomId)
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        guard let url = try? endpoint("/api/rooms/\(enc)/react", scopedToAgent: false) else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: [
            "message_id": messageId,
            "emoji": emoji,
        ])
        do {
            let (_, resp) = try await session.data(for: req)
            if (resp as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false {
                await refreshRoom(target)
            }
        } catch {}
    }

    func sparkBackchannel(roomId: String? = nil) async {
        let target = (roomId?.isEmpty == false ? roomId! : activeRoomId)
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        guard let url = try? endpoint("/api/rooms/\(enc)/spark", scopedToAgent: false) else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = Data("{}".utf8)
        _ = try? await session.data(for: req)
        await refreshRoom(target)
    }

    func toggleBackchannelAutoReply(roomId: String? = nil) async {
        let target = (roomId?.isEmpty == false ? roomId! : activeRoomId)
        _ = await updateRoom(roomId: target, autoReply: !backchannelAutoReply)
    }

    @discardableResult
    private func mutateBackchannelTasks(path: String, method: String, body: [String: Any]? = nil) async -> String? {
        guard let url = try? endpoint(path, scopedToAgent: false) else { return "Hub URL not configured." }
        var req = URLRequest(url: url)
        req.httpMethod = method
        if let body {
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        }
        do {
            let (data, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                return decodeError(data, status: (resp as? HTTPURLResponse)?.statusCode ?? 0)
            }
            if let decoded = try? JSONDecoder().decode(BackchannelTasksResponse.self, from: data),
               let allTasks = decoded.tasks {
                let roomTarget = activeRoomId.isEmpty ? "general" : activeRoomId
                backchannelTasks = allTasks.filter { $0.effectiveRoomId == roomTarget }
            }
            lastBackchannelData = nil
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    func createBackchannelTask(title: String, priority: String = "normal", assigneeId: String? = nil) async -> String? {
        var body: [String: Any] = ["title": title, "priority": priority, "room_id": activeRoomId]
        if let assigneeId, !assigneeId.isEmpty { body["assignee_id"] = assigneeId }
        return await mutateBackchannelTasks(path: "/api/backchannel/tasks", method: "POST", body: body)
    }

    func updateBackchannelTask(
        id: Int,
        status: String? = nil,
        priority: String? = nil,
        assigneeId: String? = nil,
        clearAssignee: Bool = false
    ) async -> String? {
        var body: [String: Any] = [:]
        if let status { body["status"] = status }
        if let priority { body["priority"] = priority }
        if clearAssignee { body["clear_assignee"] = true }
        else if let assigneeId, !assigneeId.isEmpty { body["assignee_id"] = assigneeId }
        return await mutateBackchannelTasks(path: "/api/backchannel/tasks/\(id)", method: "POST", body: body)
    }

    func deleteBackchannelTask(id: Int) async -> String? {
        await mutateBackchannelTasks(path: "/api/backchannel/tasks/\(id)", method: "DELETE")
    }

    func clearDoneBackchannelTasks() async -> String? {
        await mutateBackchannelTasks(path: "/api/backchannel/tasks/clear-done", method: "POST")
    }

    func shareSandbox(id: String, agentIds: [String]) async -> Bool {
        guard let url = try? endpoint("/api/sandboxes/\(id)/share") else { return false }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["agent_ids": agentIds])
        do {
            let (_, resp) = try await session.data(for: req)
            let ok = (resp as? HTTPURLResponse).map { (200..<300).contains($0.statusCode) } ?? false
            if ok {
                await refreshSandboxes()
                flashStatus("Updated sandbox access")
            }
            return ok
        } catch {
            return false
        }
    }

    func flashStatus(_ message: String) {
        statusBanner = message
        Task {
            try? await Task.sleep(for: .seconds(2.8))
            if statusBanner == message {
                statusBanner = nil
            }
        }
    }
}

enum HubError: LocalizedError {
    case notConfigured
    case server(String)

    var errorDescription: String? {
        switch self {
        case .notConfigured:
            return "Set your Mac Hub Tailscale URL in Settings to connect."
        case .server(let msg):
            return msg
        }
    }
}
