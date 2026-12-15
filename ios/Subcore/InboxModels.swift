import Foundation

struct InboxParticipantChip: Codable, Identifiable, Equatable, Hashable {
    let id, name, accent: String
    let avatarUrl: String?
    enum CodingKeys: String, CodingKey { case id, name, accent; case avatarUrl = "avatar_url" }
}

struct DmThreadSummary: Codable, Identifiable, Equatable {
    let agentId, name, accent, mood, energyState: String
    let isPrimary: Bool?
    let avatarUrl, tagline, ttsVoice, lastSnippet, lastRole, lastAt: String?
    let studioActive, chatInFlight: Bool
    let lastMessageId: Int?
    let unseenStories: Int
    var id: String { agentId }
    var isPrimaryAgent: Bool { isPrimary ?? (agentId == "primary") }

    enum CodingKeys: String, CodingKey {
        case name, accent, tagline, mood
        case agentId = "agent_id", isPrimary = "is_primary", avatarUrl = "avatar_url", ttsVoice = "tts_voice", energyState = "energy_state"
        case studioActive = "studio_active", chatInFlight = "chat_in_flight"
        case lastMessageId = "last_message_id", lastSnippet = "last_snippet"
        case lastRole = "last_role", lastAt = "last_at", unseenStories = "unseen_stories"
    }
}

struct RoomThreadSummary: Codable, Identifiable, Equatable {
    let roomId, name: String
    let memberIds: [String]
    let members: [InboxParticipantChip]
    let autoReply: Bool
    let activeAgents: [BackchannelAgentActivity]
    let lastMessageId: Int?
    let lastSnippet, lastSenderName, lastAt: String?
    var id: String { roomId }

    enum CodingKeys: String, CodingKey {
        case name, members
        case roomId = "room_id", memberIds = "member_ids", autoReply = "auto_reply"
        case activeAgents = "active_agents", lastMessageId = "last_message_id"
        case lastSnippet = "last_snippet", lastSenderName = "last_sender_name", lastAt = "last_at"
    }
}

struct InboxResponse: Codable {
    let dms: [DmThreadSummary]
    let rooms: [RoomThreadSummary]
    let serverTs: String?
    enum CodingKeys: String, CodingKey { case dms, rooms; case serverTs = "server_ts" }
}

struct RoomMetaItem: Codable, Identifiable, Equatable {
    let id, name: String
    let memberIds: [String]
    let autoReply: Bool
    let createdAt: String?
    let archived: Bool?
    enum CodingKeys: String, CodingKey {
        case id, name, archived
        case memberIds = "member_ids", autoReply = "auto_reply", createdAt = "created_at"
    }
}

struct RoomMutationResponse: Codable { let ok: Bool?; let room: RoomMetaItem? }
struct AgentCreateResponse: Codable { let ok: Bool?; let agent: AgentProfileItem? }
struct AgentDeleteResponse: Codable {
    let ok: Bool?
    let removed: String?
    let activeId: String?
    let purgedData: Bool?
    enum CodingKeys: String, CodingKey {
        case ok, removed
        case activeId = "active_id", purgedData = "purged_data"
    }
}

enum InboxThread: Identifiable, Equatable {
    case dm(DmThreadSummary)
    case room(RoomThreadSummary)

    var id: String { switch self { case .dm(let d): return "dm:\(d.agentId)"; case .room(let r): return "room:\(r.roomId)" } }
    var kind: String { switch self { case .dm: return "dm"; case .room: return "room" } }
    var targetId: String { switch self { case .dm(let d): return d.agentId; case .room(let r): return r.roomId } }
    var name: String {
        switch self {
        case .dm(let d): return d.name.isEmpty ? d.agentId : d.name
        case .room(let r): return r.name.isEmpty ? r.roomId : r.name
        }
    }
    var sortAt: String { switch self { case .dm(let d): return d.lastAt ?? ""; case .room(let r): return r.lastAt ?? "" } }
    var lastMessageId: Int? { switch self { case .dm(let d): return d.lastMessageId; case .room(let r): return r.lastMessageId } }

    static func unified(dms: [DmThreadSummary], rooms: [RoomThreadSummary], query: String) -> [InboxThread] {
        var items: [InboxThread] = dms.map { .dm($0) } + rooms.map { .room($0) }
        items.sort { a, b in
            if a.sortAt != b.sortAt { return a.sortAt > b.sortAt }
            if a.kind != b.kind { return a.kind == "dm" }
            return a.name.localizedCaseInsensitiveCompare(b.name) == .orderedAscending
        }
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return items }
        return items.filter { item in
            if item.name.lowercased().contains(q) { return true }
            switch item {
            case .dm(let d): return (d.lastSnippet ?? "").lowercased().contains(q) || (d.tagline ?? "").lowercased().contains(q)
            case .room(let r): return (r.lastSnippet ?? "").lowercased().contains(q) || r.members.contains { $0.name.lowercased().contains(q) }
            }
        }
    }
}

enum InboxReadStore {
    private static let key = "subcore.inboxReadMap.v1"
    static func threadKey(kind: String, id: String) -> String { "\(kind):\(id)" }
    static func load() -> [String: Int] { (UserDefaults.standard.dictionary(forKey: key) as? [String: Int]) ?? [:] }
    static func save(_ map: [String: Int]) { UserDefaults.standard.set(map, forKey: key) }
}

enum InboxTimeFormatter {
    private static let isoFrac: ISO8601DateFormatter = { let f = ISO8601DateFormatter(); f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]; return f }()
    private static let isoPlain: ISO8601DateFormatter = { let f = ISO8601DateFormatter(); f.formatOptions = [.withInternetDateTime]; return f }()
    private static let weekdayFmt: DateFormatter = { let f = DateFormatter(); f.dateFormat = "EEE"; return f }()
    private static let shortDateFmt: DateFormatter = { let f = DateFormatter(); f.dateFormat = "MMM d"; return f }()

    static func shortString(from iso: String?) -> String {
        guard let raw = iso?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty,
              let date = isoFrac.date(from: raw) ?? isoPlain.date(from: raw) else { return "" }
        let sec = max(0, Int(Date().timeIntervalSince(date)))
        if sec < 60 { return "now" }
        if sec < 3600 { return "\(sec / 60)m" }
        if sec < 86_400 { return "\(sec / 3600)h" }
        return sec < 86_400 * 6 ? weekdayFmt.string(from: date) : shortDateFmt.string(from: date)
    }
}
