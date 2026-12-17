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
    @Published var totem: TotemHubSnapshot?
    @Published var bluesky: BskySnapshot?
    @Published var autonomic: AutonomicSnapshot?
    @Published var vision: VisionStateSnapshot?
    @Published var fabric: FabricSnapshot?
    @Published var screenTime: ScreenTimeSnapshot?
    @Published var screenTimeByRange: [ScreenTimeRange: ScreenTimeSnapshot] = [:]
    @Published var sandboxes: [RegisteredSandbox] = []
    @Published var activeConnections: [String: ConnectionRuleState] = [:]
    @Published var activeConnectionItems: [ConnectionDirectoryItem] = []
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
    @Published var activeRoomId: String = "general"
    @Published var activeRoomMeta: RoomMetaItem?
    @Published var inboxDms: [DmThreadSummary] = []
    @Published var inboxRooms: [RoomThreadSummary] = []
    @Published var inboxPeerDms: [PeerDmThreadSummary] = []
    @Published var activePeerDmThreadId: String = ""
    @Published var activePeerDmThread: PeerDmThreadSummary?
    @Published var peerDmMessages: [PeerDmMessageItem] = []
    @Published var peerDmActiveAgents: [PeerDmActiveAgent] = []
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
    private var peerDmListRefreshSeq: Int = 0
    private var peerDmThreadRefreshSeq: Int = 0
    private var lastSnapshotData: Data?
    private var snapshotHasUnpublishedTelemetry: Bool = false
    private var lastBackchannelData: Data?
    private var lastInboxData: Data?
    private var lastPeerDmListData: Data?
    private var lastPeerDmThreadData: Data?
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

    /// Dynamically resolves mentionable participants from active room participants, registered agents,
    /// optional thread extras, and configured user display name (never hardcoded).
    func mentionParticipants(extra: [MentionParticipant] = []) -> [MentionParticipant] {
        var seenIds = Set<String>()
        var seenNames = Set<String>()
        var out: [MentionParticipant] = []

        func appendUnique(_ item: MentionParticipant) {
            let trimmedName = item.name.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmedName.isEmpty else { return }
            let lowId = item.id.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            let lowName = trimmedName.lowercased()
            if (!lowId.isEmpty && seenIds.contains(lowId)) || seenNames.contains(lowName) {
                return
            }
            if !lowId.isEmpty { seenIds.insert(lowId) }
            seenNames.insert(lowName)
            out.append(MentionParticipant(
                id: lowId.isEmpty ? lowName : item.id,
                name: trimmedName,
                accentHex: item.accentHex,
                isUser: item.isUser
            ))
        }

        for p in backchannelParticipants {
            appendUnique(MentionParticipant(id: p.id, name: p.name, accentHex: p.accent))
        }
        for p in extra {
            appendUnique(p)
        }
        for a in agents {
            appendUnique(MentionParticipant(id: a.id, name: a.name, accentHex: a.accent))
        }
        if let activeName = snapshot?.identity?.name.trimmingCharacters(in: .whitespacesAndNewlines), !activeName.isEmpty {
            appendUnique(MentionParticipant(id: activeAgentId, name: activeName, accentHex: nil))
        }
        if let userMsg = backchannelMessages.last(where: { $0.senderId == "user" }) {
            let cleanUser = userMsg.senderName.trimmingCharacters(in: .whitespacesAndNewlines)
            let low = cleanUser.lowercased()
            if !cleanUser.isEmpty && low != "user" && low != "you" && low != "me" {
                appendUnique(MentionParticipant(id: "user", name: cleanUser, accentHex: "#38bdf8", isUser: true))
            }
        }
        return out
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
            && !path.hasPrefix("/api/peer-dms")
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

    private func makeJSONRequest(
        _ path: String,
        method: String = "POST",
        body: [String: Any]? = nil,
        rawBody: Data? = nil,
        scopedToAgent: Bool = true,
        agentId: String? = nil,
        bearerAuth: Bool = false,
        timeout: TimeInterval? = nil
    ) throws -> URLRequest {
        var req = URLRequest(url: try endpoint(path, scopedToAgent: scopedToAgent, agentId: agentId))
        req.httpMethod = method
        if let timeout { req.timeoutInterval = timeout }
        if bearerAuth {
            let tok = iosIngestToken.trimmingCharacters(in: .whitespacesAndNewlines)
            if !tok.isEmpty { req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization") }
        }
        if let rawBody {
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = rawBody
        } else if let body {
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try JSONSerialization.data(withJSONObject: body)
        }
        return req
    }

    @discardableResult
    private func requestData(
        _ path: String,
        method: String = "POST",
        body: [String: Any]? = nil,
        rawBody: Data? = nil,
        scopedToAgent: Bool = true,
        agentId: String? = nil,
        bearerAuth: Bool = false,
        timeout: TimeInterval? = nil
    ) async throws -> Data {
        let req = try makeJSONRequest(
            path, method: method, body: body, rawBody: rawBody,
            scopedToAgent: scopedToAgent, agentId: agentId, bearerAuth: bearerAuth, timeout: timeout
        )
        let (data, resp) = try await session.data(for: req)
        guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            throw HubError.server(decodeError(data, status: (resp as? HTTPURLResponse)?.statusCode ?? 0))
        }
        return data
    }

    private func requestJSON<T: Decodable>(
        _ path: String,
        as type: T.Type,
        method: String = "POST",
        body: [String: Any]? = nil,
        rawBody: Data? = nil,
        scopedToAgent: Bool = true,
        agentId: String? = nil,
        bearerAuth: Bool = false,
        timeout: TimeInterval? = nil
    ) async throws -> T {
        let data = try await requestData(
            path, method: method, body: body, rawBody: rawBody,
            scopedToAgent: scopedToAgent, agentId: agentId, bearerAuth: bearerAuth, timeout: timeout
        )
        return try SubcoreJSON.decoder.decode(type, from: data)
    }

    private func fetchDecoded<T: Decodable>(
        _ path: String,
        as type: T.Type,
        scopedToAgent: Bool = true,
        agentId: String? = nil
    ) async -> T? {
        try? await requestJSON(path, as: type, method: "GET", scopedToAgent: scopedToAgent, agentId: agentId)
    }

    private func postJSON(
        _ path: String,
        method: String = "POST",
        body: [String: Any]? = nil,
        rawBody: Data? = nil,
        scopedToAgent: Bool = true,
        agentId: String? = nil,
        bearerAuth: Bool = false,
        timeout: TimeInterval? = nil
    ) async -> Bool {
        (try? await requestData(
            path, method: method, body: body, rawBody: rawBody,
            scopedToAgent: scopedToAgent, agentId: agentId, bearerAuth: bearerAuth, timeout: timeout
        )) != nil
    }

    private nonisolated static func decodeJSONUnchecked<T: Decodable>(_ type: T.Type, from data: Data) async throws -> T {
        try await Task.detached(priority: .userInitiated) {
            try SubcoreJSON.decoder.decode(type, from: data)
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
        async let agentsTask: Void = refreshAgents()
        async let inboxTask: Void = refreshInbox()
        async let snapshotTask: Void = refreshSnapshot()
        async let roomTask: Void = refreshRoom(activeRoomId)
        _ = await (agentsTask, inboxTask, snapshotTask, roomTask)
        if isConnected {
            flashStatus("Connected to Mac Hub")
            async let pushTask: Void = PushNotificationManager.shared.syncTokenToHubIfPossible(force: true)
            async let musicTask: Void = MusicController.shared.syncNowPlayingToHub()
            async let checkinsTask: Void = refreshCheckins()
            async let connectionsTask: Void = refreshConnections()
            async let voiceTask: Void = refreshVoiceSetting()
            async let actuatorsTask: Void = refreshActuators()
            async let totemTask: Void = refreshTotem()
            async let sandboxesTask: Void = refreshSandboxes()
            _ = await (pushTask, musicTask, checkinsTask, connectionsTask, voiceTask, actuatorsTask, totemTask, sandboxesTask)
        }
    }

    func refreshSandboxes() async {
        if let decoded = await fetchDecoded("/api/sandboxes", as: SandboxesListResponse.self) {
            self.sandboxes = decoded.sandboxes
        }
    }

    func deleteSandbox(id: String) async -> Bool {
        let encoded = id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? id
        let ok = await postJSON("/api/sandboxes/\(encoded)", method: "DELETE")
        await refreshSandboxes()
        return ok
    }

    func saveSandbox(
        id: String,
        name: String,
        entryUrl: String,
        description: String?,
        repo: String?,
        benchCmd: String?
    ) async -> Bool {
        let body: [String: Any?] = [
            "id": id.isEmpty ? name : id,
            "name": name,
            "dir": id.isEmpty ? name : id,
            "entry_url": entryUrl,
            "description": (description?.isEmpty == false) ? description : nil,
            "repo": (repo?.isEmpty == false) ? repo : nil,
            "bench_cmd": (benchCmd?.isEmpty == false) ? benchCmd : nil,
        ]
        guard await postJSON("/api/sandboxes", body: body.compactMapValues { $0 }) else { return false }
        await refreshSandboxes()
        return true
    }

    func fetchWorkspaceFile(path: String, agentId: String? = nil) async throws -> WorkspaceFileContent {
        let allowed = CharacterSet.urlQueryAllowed.subtracting(CharacterSet(charactersIn: "&=+#"))
        let encoded = path.addingPercentEncoding(withAllowedCharacters: allowed) ?? path
        let data = try await requestData("/api/file?path=\(encoded)", method: "GET", agentId: agentId)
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
            self.snapshot = try await requestJSON("/api/sync", as: LiveSnapshot.self)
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
            var payload: [String: Any] = ["text": trimmed, "source": "ios"]
            if let replyToId { payload["reply_to_id"] = replyToId }
            let data = try await requestData("/api/message", body: payload, agentId: targetAgentId)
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
            try await requestData("/api/note", body: ["note": note])
            flashStatus("Episodic note logged")
            await refreshSnapshot()
        } catch { self.lastError = error.localizedDescription }
    }

    func triggerDreamCycle() async {
        isSyncing = true
        defer { isSyncing = false }
        do {
            let summary = try await requestJSON("/api/dream", as: SleepCycleSummary.self)
            flashStatus("Dream saved (\(summary.eventsProcessed) events)")
            await refreshSnapshot()
        } catch { self.lastError = error.localizedDescription }
    }

    func togglePlasticity() async {
        do {
            try await requestData("/api/plasticity")
            await refreshSnapshot()
        } catch { self.lastError = error.localizedDescription }
    }

    func sendIosSignal(_ payload: IosSignalPayload) async {
        do {
            let rawBody = try SubcoreJSON.encoder.encode(IosTelemetryBridge.enrich(payload))
            let res = try await requestJSON("/api/ingest/ios", as: IosIngestResponse.self, rawBody: rawBody, bearerAuth: true)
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
        } catch { self.lastError = error.localizedDescription }
    }

    func registerApnsDeviceToken(_ token: String, environment: String, deviceName: String) async -> Bool {
        await postJSON("/api/ios/device-token", body: [
            "device_token": token, "environment": environment, "device_name": deviceName,
        ], bearerAuth: true)
    }

    func reportIosMusicState(
        isPlaying: Bool,
        title: String?,
        artist: String?,
        album: String?,
        auxMode: String
    ) async {
        var body: [String: Any] = ["is_playing": isPlaying, "aux_mode": auxMode]
        if let title, !title.isEmpty { body["title"] = title }
        if let artist, !artist.isEmpty { body["artist"] = artist }
        if let album, !album.isEmpty { body["album"] = album }
        _ = await postJSON("/api/ios/music-state", body: body, bearerAuth: true)
    }

    func markPlaylistSynced(_ trackIds: [String]) async {
        guard !trackIds.isEmpty else { return }
        _ = await postJSON("/api/playlist/mark-synced", body: ["track_ids": trackIds], bearerAuth: true)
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
        if let decoded = await fetchDecoded("/api/checkins", as: [ScheduledCheckin].self) {
            self.checkins = decoded
        }
    }

    func upsertCheckin(_ item: ScheduledCheckin) async {
        do {
            let rawBody = try SubcoreJSON.encoder.encode(item)
            try await requestData("/api/checkins", rawBody: rawBody)
            await refreshCheckins()
        } catch { self.lastError = error.localizedDescription }
    }

    func deleteCheckin(id: Int) async {
        do {
            try await requestData("/api/checkins/\(id)", method: "DELETE")
            await refreshCheckins()
        } catch { self.lastError = error.localizedDescription }
    }

    func refreshActuators() async {
        if let decoded = await fetchDecoded("/api/actuators", as: [ActuatorActionLog].self) {
            self.actuatorActions = decoded
        }
    }

    func refreshTotem() async {
        if let decoded = await fetchDecoded("/api/actuators/totem", as: TotemHubSnapshot.self) {
            self.totem = decoded
        }
    }

    func triggerTotemAction(action: String, target: String, setting: String? = nil, value: String? = nil) async {
        do {
            var body: [String: Any] = ["action": action, "target": target, "reason": "Subcore iOS app"]
            if let setting { body["setting"] = setting }
            if let value { body["value"] = value }
            let log = try await requestJSON("/api/actuators/totem", as: ActuatorActionLog.self, body: body)
            flashStatus("\(log.summary) (\(log.status))")
            await refreshTotem()
            await refreshActuators()
        } catch { self.lastError = error.localizedDescription }
    }

    func triggerCuriosityForage(topic: String?, mode: String?) async {
        guard !isExploring else { return }
        isExploring = true
        defer { isExploring = false }
        flashStatus(mode == "sandbox_tinker" ? "Tinkering in sandbox…" : "Exploring curiosity…")
        do {
            var body: [String: Any] = [:]
            if let topic, !topic.isEmpty { body["topic"] = topic }
            if let mode, !mode.isEmpty { body["mode"] = mode }
            let exp = try await requestJSON("/api/curiosity/forage", as: AgentExperience.self, body: body)
            flashStatus(exp.mode == "sandbox_tinker" ? "Built \(exp.title)" : "Saved: \(exp.title)")
            await refreshSnapshot()
        } catch { self.lastError = error.localizedDescription }
    }

    func correctVibe(_ vibe: String) async {
        do {
            try await requestData("/api/vibe/correct", body: ["vibe": vibe])
            flashStatus("Vibe trained → \(vibe)")
            await refreshSnapshot()
        } catch { self.lastError = error.localizedDescription }
    }

    func triggerDmnWander() async {
        guard !isExploring else { return }
        isExploring = true
        defer { isExploring = false }
        flashStatus("DMN drifting across memories…")
        do {
            try await requestData("/api/dmn/wander")
            flashStatus("DMN synthesis saved")
            await refreshSnapshot()
        } catch { self.lastError = error.localizedDescription }
    }

    func stopStudioLoop() async {
        do {
            try await requestData("/api/studio/stop")
            flashStatus("Stopping studio after current step…")
            await refreshSnapshot()
        } catch { self.lastError = error.localizedDescription }
    }

    func triggerMonologueThink() async {
        guard !isExploring else { return }
        isExploring = true
        defer { isExploring = false }
        flashStatus("Inner monologue thinking (local 3B)…")
        do {
            try await requestData("/api/monologue/think")
            flashStatus("New internal thought logged")
            await refreshSnapshot()
        } catch { self.lastError = error.localizedDescription }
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
        var body: [String: Any] = [
            "transcript": transcript,
            "sample_rate": sampleRate,
            "voice": voice ?? self.voice(for: agentId),
        ]
        if let pcm = pcm16Base64, !pcm.isEmpty { body["pcm16_base64"] = pcm }
        if let hint = speakerHint, !hint.isEmpty { body["speaker_name_hint"] = hint }
        if includeLiveFrame { body["include_live_frame"] = true }
        let decoded = try await requestJSON("/api/voice/turn", as: VoiceTurnResponse.self, body: body, agentId: agentId)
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
        onHandoff: (@MainActor (String?, String?) -> Void)? = nil,
        onAudioChunk: @escaping @MainActor (Data) -> Void
    ) async throws {
        var body: [String: Any] = [
            "transcript": transcript,
            "sample_rate": sampleRate,
            "voice": voice ?? self.voice(for: agentId),
        ]
        if let pcm = pcm16Base64, !pcm.isEmpty { body["pcm16_base64"] = pcm }
        if includeLiveFrame { body["include_live_frame"] = true }
        var req = try makeJSONRequest("/api/voice/turn/stream", body: body, agentId: agentId)
        req.setValue("text/event-stream", forHTTPHeaderField: "Accept")

        let (bytes, resp) = try await session.bytes(for: req)
        guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            let res = try await sendVoiceTurn(
                transcript: transcript, pcm16Base64: pcm16Base64, sampleRate: sampleRate,
                voice: voice, includeLiveFrame: includeLiveFrame, agentId: agentId
            )
            if let b64 = res.audioBase64, let data = Data(base64Encoded: b64) { onAudioChunk(data) }
            return
        }

        for try await rawLine in bytes.lines {
            let line = rawLine.trimmingCharacters(in: .whitespacesAndNewlines)
            guard line.hasPrefix("data:") else { continue }
            let jsonStr = line.dropFirst(5).trimmingCharacters(in: .whitespaces)
            guard !jsonStr.isEmpty, jsonStr != "keep-alive",
                  let payload = jsonStr.data(using: .utf8),
                  let frame = try? SubcoreJSON.decoder.decode(VoiceStreamFrame.self, from: payload) else { continue }
            if frame.type == "handoff" {
                onHandoff?(frame.bridgeText, frame.reason)
            } else if frame.type == "audio", let b64 = frame.audioBase64, let audioData = Data(base64Encoded: b64) {
                onAudioChunk(audioData)
            } else if frame.type == "done" {
                Task { await self.refreshSnapshot() }
            }
        }
    }

    func previewVoice(_ voiceId: String, agentId: String? = nil) async throws -> Data {
        let decoded = try await requestJSON("/api/voice/preview", as: VoicePreviewResponse.self, body: ["voice": voiceId], agentId: agentId)
        guard let audioData = Data(base64Encoded: decoded.audioBase64) else {
            throw HubError.server("Invalid preview audio")
        }
        return audioData
    }

    func refreshVoiceSetting(for agentId: String? = nil) async {
        let target = (agentId?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0.isEmpty ? nil : $0 } ?? activeAgentId
        if let decoded = await fetchDecoded("/api/voice/voices", as: VoiceCatalogResponse.self, agentId: target) {
            setVoice(decoded.selectedVoice, for: decoded.agentId ?? target)
        }
    }

    func saveVoiceSetting(_ voiceId: String, for agentId: String? = nil) async {
        let target = (agentId?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0.isEmpty ? nil : $0 } ?? activeAgentId
        setVoice(voiceId, for: target)
        if await postJSON("/api/config", body: ["tts_voice": voiceId], agentId: target) {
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
        let body: [String: Any] = [
            "jpeg_base64": jpegData.base64EncodedString(),
            "imu_header_base64": imuHeaderData.base64EncodedString(),
            "luma_grid": lumaGrid,
            "tier1_score": tier1Score,
            "panning": panning,
            "thermal_mode": thermalMode,
            "voice": self.voice(for: agentId),
        ]
        return try await requestJSON("/api/vision/live-frame", as: LiveVisionFrameResponse.self, body: body, agentId: agentId, timeout: 35)
    }

    func clearLiveVisionBuffer(agentId: String? = nil) async {
        _ = await postJSON("/api/vision/live-frame", method: "DELETE", agentId: agentId, timeout: 5)
    }

    func sendLiveVisionSnapshot(jpegData: Data? = nil, prompt: String? = nil, agentId: String? = nil) async throws -> LiveVisionSnapshotResponse {
        if liveVisionLocalOnlyLock && !isHubLocalOrTailscale {
            throw HubError.server("Live Vision is restricted to local Wi-Fi or Tailscale networks in Settings.")
        }
        var body: [String: Any] = ["voice": self.voice(for: agentId)]
        if let jpegData { body["jpeg_base64"] = jpegData.base64EncodedString() }
        if let prompt, !prompt.isEmpty { body["prompt"] = prompt }
        return try await requestJSON("/api/vision/live-snapshot", as: LiveVisionSnapshotResponse.self, body: body, agentId: agentId, timeout: 35)
    }

    func fetchVjepaStatus(agentId: String? = nil) async -> VjepaStatusResponse? {
        await fetchDecoded("/api/vision/vjepa/status", as: VjepaStatusResponse.self, agentId: agentId)
    }

    func isConnectionEnabled(_ key: String) -> Bool {
        guard let rule = activeConnections[key] else { return true }
        return rule.enabled
    }

    private func applyConnectionsSnapshot(_ snapshot: ConnectionsSnapshot, for targetAgentId: String) {
        if targetAgentId == activeAgentId {
            self.activeConnections = snapshot.connections
            if let items = snapshot.items {
                self.activeConnectionItems = items
            }
        }
    }

    func fetchConnections(for agentId: String? = nil) async throws -> ConnectionsSnapshot {
        let target = (agentId?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0.isEmpty ? nil : $0 } ?? activeAgentId
        let decoded = try await requestJSON("/api/connections", as: ConnectionsSnapshot.self, method: "GET", agentId: target)
        applyConnectionsSnapshot(decoded, for: target)
        return decoded
    }

    func configureConnection(
        _ connId: String,
        payload: [String: Any],
        for agentId: String? = nil
    ) async throws -> ConnectionsSnapshot {
        let target = (agentId?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0.isEmpty ? nil : $0 } ?? activeAgentId
        let encoded = connId.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? connId
        let decoded = try await requestJSON(
            "/api/connections/\(encoded)/configure",
            as: ConnectionsSnapshot.self,
            body: payload,
            agentId: target
        )
        applyConnectionsSnapshot(decoded, for: target)
        if target == activeAgentId {
            if connId == "room_lights" {
                Task { await self.refreshTotem() }
            } else if connId == "bluesky" || connId == "ambient_vision" {
                Task { await self.refreshWorldSenses() }
            }
        }
        return decoded
    }

    func testConnection(_ connId: String, for agentId: String? = nil) async throws -> ConnectionTestResponse {
        let target = (agentId?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0.isEmpty ? nil : $0 } ?? activeAgentId
        let encoded = connId.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? connId
        return try await requestJSON("/api/connections/\(encoded)/test", as: ConnectionTestResponse.self, agentId: target)
    }

    func refreshConnections() async {
        let target = activeAgentId
        if let decoded = await fetchDecoded("/api/connections", as: ConnectionsSnapshot.self, agentId: target) {
            applyConnectionsSnapshot(decoded, for: target)
        }
    }

    func refreshWorldSenses() async {
        async let connTask: Void = refreshConnections()
        async let bskyTask = fetchDecoded("/api/bluesky", as: BskySnapshot.self)
        async let autoTask = fetchDecoded("/api/autonomic", as: AutonomicSnapshot.self)
        async let visTask = fetchDecoded("/api/vision", as: VisionStateSnapshot.self)
        async let stTask = fetchScreenTime(range: .today)
        let (_, bsky, auto, vis, _) = await (connTask, bskyTask, autoTask, visTask, stTask)
        if let bsky { self.bluesky = bsky }
        if let auto { self.autonomic = auto }
        if let vis { self.vision = vis }
    }

    @discardableResult
    func fetchScreenTime(range: ScreenTimeRange) async -> ScreenTimeSnapshot? {
        if let decoded = await fetchDecoded("/api/screen-time?range=\(range.rawValue)", as: ScreenTimeSnapshot.self) {
            self.screenTimeByRange[range] = decoded
            if range == .today {
                self.screenTime = decoded
            }
            return decoded
        }
        return self.screenTimeByRange[range]
    }

    func triggerBlueskyPulse() async {
        _ = await postJSON("/api/bluesky/pulse")
        await refreshWorldSenses()
        await refreshSnapshot()
        flashStatus("Bluesky pulse complete")
    }

    func toggleAutonomic(_ enabled: Bool) async {
        if let decoded = try? await requestJSON("/api/autonomic/toggle", as: AutonomicSnapshot.self, body: ["enabled": enabled]) {
            self.autonomic = decoded
        }
    }

    func toggleVision(
        _ enabled: Bool,
        allowLlmGlances: Bool? = nil,
        intervalSec: Int? = nil,
        deviceIndex: String? = nil
    ) async {
        var body: [String: Any] = ["enabled": enabled]
        if let allowLlmGlances { body["allow_llm_glances"] = allowLlmGlances }
        if let intervalSec { body["interval_sec"] = intervalSec }
        if let deviceIndex { body["device_index"] = deviceIndex }
        if let decoded = try? await requestJSON("/api/vision/toggle", as: VisionStateSnapshot.self, body: body) {
            self.vision = decoded
        }
    }

    func triggerVisionGlance() async {
        _ = await postJSON("/api/vision/glance")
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
            let rawBody = try await Self.buildImageRequestBody(
                imageData: imageData, mimeType: mimeType, source: "ios",
                caption: cleanCaption, replyToKey: "reply_to_id", replyToId: replyToId
            )
            let data = try await requestData("/api/chat/image", rawBody: rawBody, agentId: targetAgentId)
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
        if let page = await fetchDecoded("/api/chat/messages?before_id=\(oldestId)&limit=40", as: ChatMessagesPage.self) {
            self.hasMoreChatHistory = page.hasMore
            if !page.messages.isEmpty {
                let existingIds = Set(olderChatMessages.compactMap(\.id))
                let fresh = page.messages.filter { msg in
                    if let id = msg.id { return !existingIds.contains(id) }
                    return true
                }
                self.olderChatMessages = fresh + self.olderChatMessages
            }
        }
    }

    func renameTotemDevice(deviceName: String, alias: String) async {
        do {
            try await requestData("/api/actuators/totem/rename", body: ["device_name": deviceName, "alias": alias])
            flashStatus("Light renamed")
            await refreshTotem()
        } catch { self.lastError = error.localizedDescription }
    }

    func fetchMonologuePage(beforeId: Int?) async -> MonologuePage? {
        let qs = beforeId.map { "?before_id=\($0)&limit=10" } ?? "?limit=5"
        return await fetchDecoded("/api/monologue/page\(qs)", as: MonologuePage.self)
    }

    func fetchActionsPage(beforeId: Int?) async -> ActionsPage? {
        let qs = beforeId.map { "?before_id=\($0)&limit=10" } ?? "?limit=5"
        return await fetchDecoded("/api/actions/page\(qs)", as: ActionsPage.self)
    }

    func fetchExperiencesPage(category: String, offset: Int, limit: Int = 10) async -> ExperiencesPage? {
        await fetchDecoded("/api/experiences/page?category=\(category)&offset=\(offset)&limit=\(limit)", as: ExperiencesPage.self)
    }

    func fetchFabric() async {
        if let decoded = await fetchDecoded("/api/fabric", as: FabricSnapshot.self) {
            self.fabric = decoded
        }
    }

    func forgetFabricCell(_ cellId: Int) async {
        _ = await postJSON("/api/fabric/forget", body: ["cell_id": cellId])
        await fetchFabric()
    }

    func markStoryViewed(id: Int) async {
        _ = await postJSON("/api/stories/\(id)/view")
        await refreshSnapshot()
    }

    func reactToStory(id: Int, reaction: String) async {
        _ = await postJSON("/api/stories/\(id)/react", body: ["reaction": reaction])
        await refreshSnapshot()
    }

    func replyToStory(id: Int, text: String) async -> Bool {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return false }
        let ok = await postJSON("/api/stories/\(id)/reply", body: ["text": trimmed])
        if ok {
            flashStatus("Replied to story")
            await refreshSnapshot()
        }
        return ok
    }

    func refreshAgents() async {
        guard let decoded = await fetchDecoded("/api/agents", as: AgentsListResponse.self, scopedToAgent: false) else { return }
        agents = decoded.agents
        for ag in decoded.agents {
            if let v = ag.ttsVoice?.trimmingCharacters(in: .whitespacesAndNewlines), !v.isEmpty, voicesByAgent[ag.id] != v {
                voicesByAgent[ag.id] = v
            }
        }
        if !agents.isEmpty && !agents.contains(where: { $0.id == activeAgentId }) {
            activeAgentId = decoded.activeId ?? agents[0].id
        }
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
        olderChatMessages = []
        hasMoreChatHistory = true
        bluesky = nil
        vision = nil
        _ = await postJSON("/api/agents/\(target)/activate", scopedToAgent: false)
        async let snapTask: Void = refreshSnapshot()
        async let agentsTask: Void = refreshAgents()
        async let voiceTask: Void = refreshVoiceSetting(for: target)
        async let sandboxesTask: Void = refreshSandboxes()
        async let sensesTask: Void = refreshWorldSenses()
        _ = await (snapTask, agentsTask, voiceTask, sandboxesTask, sensesTask)
    }

    func dmSummary(for agentId: String) -> DmThreadSummary? {
        inboxDms.first(where: { $0.agentId == agentId })
    }

    func roomSummary(for roomId: String) -> RoomThreadSummary? {
        inboxRooms.first(where: { $0.roomId == roomId })
    }

    func peerDmSummary(for threadId: String) -> PeerDmThreadSummary? {
        inboxPeerDms.first(where: { $0.threadId == threadId })
    }

    var hasUnreadPeerDms: Bool {
        inboxPeerDms.contains {
            isThreadUnread(kind: "peer_dm", id: $0.threadId, lastMessageId: $0.lastMessageId)
        }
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
            let nextPeerDms = decoded.peerDms ?? []
            if inboxPeerDms != nextPeerDms { inboxPeerDms = nextPeerDms }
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

    func refreshPeerDms() async {
        guard let url = try? endpoint("/api/peer-dms", scopedToAgent: false) else { return }
        peerDmListRefreshSeq += 1
        let seq = peerDmListRefreshSeq
        do {
            let (data, resp) = try await session.data(from: url)
            guard seq == peerDmListRefreshSeq else { return }
            guard (resp as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false else { return }
            if let prev = lastPeerDmListData, prev == data { return }
            let decoded = try await Self.decodeJSONUnchecked(PeerDmListResponse.self, from: data)
            guard seq == peerDmListRefreshSeq else { return }
            lastPeerDmListData = data
            if inboxPeerDms != decoded.threads { inboxPeerDms = decoded.threads }
        } catch {}
    }

    func selectPeerDm(_ threadId: String) async {
        let target = threadId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !target.isEmpty else { return }
        if activePeerDmThreadId != target {
            activePeerDmThreadId = target
            activePeerDmThread = peerDmSummary(for: target)
            lastPeerDmThreadData = nil
            peerDmMessages = []
            peerDmActiveAgents = activePeerDmThread?.activeAgents ?? []
        }
        await refreshPeerDmThread(target)
    }

    func refreshPeerDmThread(_ threadId: String? = nil) async {
        let target = (threadId?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0.isEmpty ? nil : $0 } ?? activePeerDmThreadId
        guard !target.isEmpty else { return }
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        guard let url = try? endpoint("/api/peer-dms/\(enc)", scopedToAgent: false) else { return }
        peerDmThreadRefreshSeq += 1
        let seq = peerDmThreadRefreshSeq
        do {
            let (data, resp) = try await session.data(from: url)
            guard seq == peerDmThreadRefreshSeq else { return }
            guard (resp as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false else { return }
            if let prev = lastPeerDmThreadData, prev == data, activePeerDmThreadId == target { return }
            let decoded = try await Self.decodeJSONUnchecked(PeerDmThreadResponse.self, from: data)
            guard seq == peerDmThreadRefreshSeq else { return }
            lastPeerDmThreadData = data
            if activePeerDmThreadId != target { activePeerDmThreadId = target }
            if activePeerDmThread != decoded.thread { activePeerDmThread = decoded.thread }
            if peerDmMessages != decoded.messages { peerDmMessages = decoded.messages }
            let nextActive = decoded.activeAgents ?? decoded.thread.activeAgents
            if peerDmActiveAgents != nextActive { peerDmActiveAgents = nextActive }
            if let idx = inboxPeerDms.firstIndex(where: { $0.threadId == decoded.thread.threadId }) {
                if inboxPeerDms[idx] != decoded.thread { inboxPeerDms[idx] = decoded.thread }
            }
        } catch {}
    }

    func clearPeerDmThread(_ threadId: String) async -> Bool {
        let target = threadId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !target.isEmpty else { return false }
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        let ok = await postJSON("/api/peer-dms/\(enc)/clear", scopedToAgent: false)
        if ok {
            lastInboxData = nil
            lastPeerDmListData = nil
            lastPeerDmThreadData = nil
            if activePeerDmThreadId == target {
                peerDmMessages = []
            }
            async let listTask: Void = refreshPeerDms()
            async let inboxTask: Void = refreshInbox()
            async let threadTask: Void = refreshPeerDmThread(target)
            _ = await (listTask, inboxTask, threadTask)
        }
        return ok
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
            if activeRoomId != target { activeRoomId = target }
            if let meta = decoded.room, activeRoomMeta != meta { activeRoomMeta = meta }
            if backchannelMessages != decoded.messages { backchannelMessages = decoded.messages }
            if let parts = decoded.participants, backchannelParticipants != parts { backchannelParticipants = parts }
            let nextActive = decoded.activeAgents ?? []
            if backchannelActiveAgents != nextActive { backchannelActiveAgents = nextActive }
            if let tasks = decoded.tasks, backchannelTasks != tasks { backchannelTasks = tasks }
        } catch {}
    }

    func createRoom(name: String, memberIds: [String]) async -> RoomMetaItem? {
        guard let decoded = try? await requestJSON(
            "/api/rooms", as: RoomMutationResponse.self,
            body: ["name": name, "member_ids": memberIds], scopedToAgent: false
        ) else { return nil }
        lastInboxData = nil; await refreshInbox()
        return decoded.room
    }

    func updateRoom(roomId: String, name: String? = nil, memberIds: [String]? = nil) async -> Bool {
        let enc = roomId.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? roomId
        var body: [String: Any] = [:]
        if let name { body["name"] = name }
        if let memberIds { body["member_ids"] = memberIds }
        guard await postJSON("/api/rooms/\(enc)", method: "PATCH", body: body, scopedToAgent: false) else { return false }
        lastInboxData = nil; lastBackchannelData = nil; await refreshInbox()
        if activeRoomId == roomId { await refreshRoom(roomId) }
        return true
    }

    func clearRoomHistory(roomId: String) async -> Bool {
        let target = roomId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !target.isEmpty else { return false }
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        let path = target == "general" ? "/api/backchannel/clear" : "/api/rooms/\(enc)/clear"
        guard await postJSON(path, scopedToAgent: false) else { return false }
        lastInboxData = nil
        lastBackchannelData = nil
        if activeRoomId == target {
            backchannelMessages = []
        }
        async let inboxTask: Void = refreshInbox()
        async let roomTask: Void = refreshRoom(target)
        _ = await (inboxTask, roomTask)
        return true
    }

    func deleteRoom(roomId: String) async -> Bool {
        let target = roomId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !target.isEmpty, target != "general" else { return false }
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        guard await postJSON("/api/rooms/\(enc)", method: "DELETE", scopedToAgent: false) else { return false }
        lastInboxData = nil
        lastBackchannelData = nil
        inboxRooms.removeAll { $0.roomId == target }
        if activeRoomId == target {
            activeRoomMeta = nil
            backchannelMessages = []
            backchannelParticipants = []
            backchannelActiveAgents = []
            backchannelTasks = []
        }
        await refreshInbox()
        return true
    }

    func updateAgent(id: String, name: String? = nil, tagline: String? = nil, accent: String? = nil) async -> Bool {
        let target = id.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !target.isEmpty else { return false }
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        var body: [String: Any] = [:]
        if let name {
            let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { return false }
            body["name"] = String(trimmed.prefix(40))
        }
        if let tagline { body["tagline"] = tagline }
        if let accent, !accent.isEmpty { body["accent"] = accent }
        guard !body.isEmpty else { return false }
        guard await postJSON("/api/agents/\(enc)", method: "PATCH", body: body, scopedToAgent: false) else { return false }
        lastInboxData = nil
        lastBackchannelData = nil
        snapshotCache.removeValue(forKey: target)
        async let agentsTask: Void = refreshAgents()
        async let inboxTask: Void = refreshInbox()
        async let roomTask: Void = refreshRoom(activeRoomId)
        _ = await (agentsTask, inboxTask, roomTask)
        if activeAgentId == target { await refreshSnapshot() }
        return true
    }

    func createAgent(name: String, tagline: String?, accent: String?) async -> String? {
        var body: [String: Any] = ["name": name]
        if let tagline, !tagline.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { body["tagline"] = tagline }
        if let accent, !accent.isEmpty { body["accent"] = accent }
        guard let data = try? await requestData("/api/agents", body: body, scopedToAgent: false) else { return nil }
        let decoded = try? SubcoreJSON.decoder.decode(AgentCreateResponse.self, from: data)
        lastInboxData = nil; await refreshAgents(); await refreshInbox()
        return decoded?.agent?.id
    }

    func deleteAgent(id: String, purgeData: Bool = true) async -> Bool {
        let target = id.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !target.isEmpty, target != "primary" else { return false }
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        guard let data = try? await requestData(
            "/api/agents/\(enc)?purge_data=\(purgeData ? "true" : "false")",
            method: "DELETE", scopedToAgent: false
        ) else { return false }
        let decoded = try? SubcoreJSON.decoder.decode(AgentDeleteResponse.self, from: data)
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
        if await postJSON("/api/chat/react", body: ["message_id": messageId, "emoji": emoji]) {
            await refreshSnapshot()
        }
    }

    func sendBackchannelMessage(_ text: String, replyTo: Int? = nil, roomId: String? = nil) async -> Bool {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return false }
        let target = (roomId?.isEmpty == false ? roomId! : activeRoomId)
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        var payload: [String: Any] = ["text": trimmed]
        if let replyTo { payload["reply_to"] = replyTo }
        let ok = await postJSON("/api/rooms/\(enc)/send", body: payload, scopedToAgent: false)
        if ok {
            lastBackchannelData = nil
            await refreshRoom(target)
        }
        return ok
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
        let cleanCaption = caption?.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let rawBody = try? await Self.buildImageRequestBody(
            imageData: imageData, mimeType: mimeType, source: nil,
            caption: cleanCaption, replyToKey: "reply_to", replyToId: replyTo
        ) else { return false }
        let ok = await postJSON("/api/rooms/\(enc)/image", rawBody: rawBody, scopedToAgent: false)
        if ok {
            lastBackchannelData = nil
            await refreshRoom(target)
        }
        return ok
    }

    func reactToBackchannelMessage(messageId: Int, emoji: String, roomId: String? = nil) async {
        let target = (roomId?.isEmpty == false ? roomId! : activeRoomId)
        let enc = target.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? target
        if await postJSON("/api/rooms/\(enc)/react", body: ["message_id": messageId, "emoji": emoji], scopedToAgent: false) {
            await refreshRoom(target)
        }
    }

    @discardableResult
    private func mutateBackchannelTasks(path: String, method: String, body: [String: Any]? = nil) async -> String? {
        do {
            let data = try await requestData(path, method: method, body: body, scopedToAgent: false)
            if let decoded = try? SubcoreJSON.decoder.decode(BackchannelTasksResponse.self, from: data),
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
        let ok = await postJSON("/api/sandboxes/\(id)/share", body: ["agent_ids": agentIds])
        if ok {
            await refreshSandboxes()
            flashStatus("Updated sandbox access")
        }
        return ok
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
