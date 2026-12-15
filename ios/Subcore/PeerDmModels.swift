import Foundation

struct PeerDmActiveAgent: Codable, Identifiable, Equatable {
    let agentId: String
    let name: String
    let accent: String
    let avatarUrl: String?
    let updatedAtMs: Int64?

    var id: String { agentId }

    enum CodingKeys: String, CodingKey {
        case name, accent
        case agentId = "agent_id"
        case avatarUrl = "avatar_url"
        case updatedAtMs = "updated_at_ms"
    }

    init(
        agentId: String,
        name: String,
        accent: String = "#38bdf8",
        avatarUrl: String? = nil,
        updatedAtMs: Int64? = nil
    ) {
        self.agentId = agentId
        self.name = name
        self.accent = accent
        self.avatarUrl = avatarUrl
        self.updatedAtMs = updatedAtMs
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        agentId = try c.decode(String.self, forKey: .agentId)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? agentId
        accent = try c.decodeIfPresent(String.self, forKey: .accent) ?? "#38bdf8"
        avatarUrl = try c.decodeIfPresent(String.self, forKey: .avatarUrl)
        updatedAtMs = try c.decodeIfPresent(Int64.self, forKey: .updatedAtMs)
    }
}

struct PeerDmThreadSummary: Codable, Identifiable, Equatable {
    let threadId: String
    let agentIds: [String]
    let participants: [InboxParticipantChip]
    let messageCount: Int
    let activeAgents: [PeerDmActiveAgent]
    let lastMessageId: Int?
    let lastSenderId: String?
    let lastSenderName: String?
    let lastSnippet: String?
    let lastAt: String?

    var id: String { threadId }

    var displayTitle: String {
        let names = participants
            .map { $0.name.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        if names.count >= 2 { return "\(names[0]) · \(names[1])" }
        if names.count == 1 { return names[0] }
        let fallback = threadId.replacingOccurrences(of: "__", with: " · ")
        return fallback.isEmpty ? "Agent DM" : fallback
    }

    var preview: (text: String, isLive: Bool) {
        if !activeAgents.isEmpty {
            let names = activeAgents.prefix(2).map { agent in
                let trimmed = agent.name.trimmingCharacters(in: .whitespacesAndNewlines)
                return trimmed.isEmpty ? agent.agentId : trimmed
            }.joined(separator: ", ")
            return ("\(names) replying…", true)
        }
        let snippet = (lastSnippet ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if !snippet.isEmpty {
            if let sender = lastSenderName?.trimmingCharacters(in: .whitespacesAndNewlines), !sender.isEmpty {
                return ("\(sender): \(snippet)", false)
            }
            return (snippet, false)
        }
        return ("No messages yet", false)
    }

    static func filtered(_ threads: [PeerDmThreadSummary], query: String) -> [PeerDmThreadSummary] {
        let sorted = threads.sorted { a, b in
            let aAt = a.lastAt ?? ""
            let bAt = b.lastAt ?? ""
            if aAt != bAt { return aAt > bAt }
            return a.displayTitle.localizedCaseInsensitiveCompare(b.displayTitle) == .orderedAscending
        }
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return sorted }
        return sorted.filter { thread in
            if thread.displayTitle.lowercased().contains(q) { return true }
            if (thread.lastSnippet ?? "").lowercased().contains(q) { return true }
            return thread.participants.contains {
                $0.name.lowercased().contains(q) || $0.id.lowercased().contains(q)
            }
        }
    }

    enum CodingKeys: String, CodingKey {
        case participants
        case threadId = "thread_id"
        case agentIds = "agent_ids"
        case messageCount = "message_count"
        case activeAgents = "active_agents"
        case lastMessageId = "last_message_id"
        case lastSenderId = "last_sender_id"
        case lastSenderName = "last_sender_name"
        case lastSnippet = "last_snippet"
        case lastAt = "last_at"
    }

    init(
        threadId: String,
        agentIds: [String],
        participants: [InboxParticipantChip],
        messageCount: Int,
        activeAgents: [PeerDmActiveAgent] = [],
        lastMessageId: Int? = nil,
        lastSenderId: String? = nil,
        lastSenderName: String? = nil,
        lastSnippet: String? = nil,
        lastAt: String? = nil
    ) {
        self.threadId = threadId
        self.agentIds = agentIds
        self.participants = participants
        self.messageCount = messageCount
        self.activeAgents = activeAgents
        self.lastMessageId = lastMessageId
        self.lastSenderId = lastSenderId
        self.lastSenderName = lastSenderName
        self.lastSnippet = lastSnippet
        self.lastAt = lastAt
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        threadId = try c.decode(String.self, forKey: .threadId)
        agentIds = try c.decodeIfPresent([String].self, forKey: .agentIds) ?? []
        participants = try c.decodeIfPresent([InboxParticipantChip].self, forKey: .participants) ?? []
        messageCount = try c.decodeIfPresent(Int.self, forKey: .messageCount) ?? 0
        activeAgents = try c.decodeIfPresent([PeerDmActiveAgent].self, forKey: .activeAgents) ?? []
        lastMessageId = try c.decodeIfPresent(Int.self, forKey: .lastMessageId)
        lastSenderId = try c.decodeIfPresent(String.self, forKey: .lastSenderId)
        lastSenderName = try c.decodeIfPresent(String.self, forKey: .lastSenderName)
        lastSnippet = try c.decodeIfPresent(String.self, forKey: .lastSnippet)
        lastAt = try c.decodeIfPresent(String.self, forKey: .lastAt)
    }
}

struct PeerDmMessageItem: Codable, Identifiable, Equatable {
    let id: Int
    let threadId: String
    let fromId: String
    let fromName: String
    let fromAccent: String
    let fromAvatarUrl: String?
    let toId: String
    let toName: String
    let content: String
    let hop: Int
    let timestamp: String

    enum CodingKeys: String, CodingKey {
        case id, content, hop, timestamp
        case threadId = "thread_id"
        case fromId = "from_id"
        case fromName = "from_name"
        case fromAccent = "from_accent"
        case fromAvatarUrl = "from_avatar_url"
        case toId = "to_id"
        case toName = "to_name"
    }

    init(
        id: Int,
        threadId: String,
        fromId: String,
        fromName: String,
        fromAccent: String = "#38bdf8",
        fromAvatarUrl: String? = nil,
        toId: String,
        toName: String,
        content: String,
        hop: Int = 0,
        timestamp: String
    ) {
        self.id = id
        self.threadId = threadId
        self.fromId = fromId
        self.fromName = fromName
        self.fromAccent = fromAccent
        self.fromAvatarUrl = fromAvatarUrl
        self.toId = toId
        self.toName = toName
        self.content = content
        self.hop = hop
        self.timestamp = timestamp
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(Int.self, forKey: .id)
        threadId = try c.decodeIfPresent(String.self, forKey: .threadId) ?? ""
        fromId = try c.decode(String.self, forKey: .fromId)
        fromName = try c.decodeIfPresent(String.self, forKey: .fromName) ?? fromId
        fromAccent = try c.decodeIfPresent(String.self, forKey: .fromAccent) ?? "#38bdf8"
        fromAvatarUrl = try c.decodeIfPresent(String.self, forKey: .fromAvatarUrl)
        toId = try c.decodeIfPresent(String.self, forKey: .toId) ?? ""
        toName = try c.decodeIfPresent(String.self, forKey: .toName) ?? toId
        content = try c.decodeIfPresent(String.self, forKey: .content) ?? ""
        hop = try c.decodeIfPresent(Int.self, forKey: .hop) ?? 0
        timestamp = try c.decodeIfPresent(String.self, forKey: .timestamp) ?? ""
    }
}

struct PeerDmListResponse: Codable {
    let threads: [PeerDmThreadSummary]
    let agents: [InboxParticipantChip]?
    let serverTs: String?

    enum CodingKeys: String, CodingKey {
        case threads, agents
        case serverTs = "server_ts"
    }
}

struct PeerDmThreadResponse: Codable {
    let thread: PeerDmThreadSummary
    let messages: [PeerDmMessageItem]
    let activeAgents: [PeerDmActiveAgent]?

    enum CodingKeys: String, CodingKey {
        case thread, messages
        case activeAgents = "active_agents"
    }
}

enum PeerDmSide: Equatable {
    case left
    case right
}

struct PeerDmGroupedMessage: Identifiable, Equatable {
    let message: PeerDmMessageItem
    let sender: InboxParticipantChip
    let side: PeerDmSide
    let showHeader: Bool
    let date: Date?
    let dividerDate: Date?

    var id: Int { message.id }
}

enum PeerDmGrouping {
    private static let dividerGapSeconds: TimeInterval = 10 * 60

    static func resolveSide(for message: PeerDmMessageItem, participants: [InboxParticipantChip]) -> PeerDmSide {
        guard let firstId = participants.first?.id, !firstId.isEmpty else { return .left }
        return message.fromId == firstId ? .left : .right
    }

    static func resolveSender(
        for message: PeerDmMessageItem,
        participantsById: [String: InboxParticipantChip]
    ) -> InboxParticipantChip {
        if let chip = participantsById[message.fromId] {
            return chip
        }
        let fallbackName = message.fromName.isEmpty ? message.fromId : message.fromName
        let fallbackAccent = message.fromAccent.isEmpty ? "#38bdf8" : message.fromAccent
        return InboxParticipantChip(
            id: message.fromId,
            name: fallbackName,
            accent: fallbackAccent,
            avatarUrl: message.fromAvatarUrl
        )
    }

    static func group(
        messages: [PeerDmMessageItem],
        participants: [InboxParticipantChip]
    ) -> [PeerDmGroupedMessage] {
        let participantsById = Dictionary(
            participants.map { ($0.id, $0) },
            uniquingKeysWith: { first, _ in first }
        )
        var prevSenderId: String?
        var prevDate: Date?

        return messages.map { msg in
            let msgDate = RelativeTimeFormatter.parseISO(msg.timestamp)
            let needsDivider: Bool = {
                guard let msgDate else { return false }
                guard let prevDate else { return true }
                if !Calendar.current.isDate(prevDate, inSameDayAs: msgDate) { return true }
                return abs(msgDate.timeIntervalSince(prevDate)) >= dividerGapSeconds
            }()
            let dividerDate = needsDivider ? msgDate : nil
            let showHeader = needsDivider || msg.fromId != prevSenderId
            if let msgDate { prevDate = msgDate }
            prevSenderId = msg.fromId

            return PeerDmGroupedMessage(
                message: msg,
                sender: resolveSender(for: msg, participantsById: participantsById),
                side: resolveSide(for: msg, participants: participants),
                showHeader: showHeader,
                date: msgDate,
                dividerDate: dividerDate
            )
        }
    }
}

enum PeerDmTimeFormatter {
    private static let clockFmt: DateFormatter = {
        let f = DateFormatter()
        f.dateStyle = .none
        f.timeStyle = .short
        return f
    }()

    private static let monthDayFmt: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "MMM d"
        return f
    }()

    static func shortClock(for date: Date) -> String {
        clockFmt.string(from: date)
    }

    static func dividerLabel(for date: Date, relativeTo now: Date = Date()) -> String {
        let cal = Calendar.current
        let time = clockFmt.string(from: date)
        if cal.isDate(date, inSameDayAs: now) { return "Today \(time)" }
        if let yesterday = cal.date(byAdding: .day, value: -1, to: now),
           cal.isDate(date, inSameDayAs: yesterday) {
            return "Yesterday \(time)"
        }
        return "\(monthDayFmt.string(from: date)) \(time)"
    }
}
