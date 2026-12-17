import Foundation

enum SubcoreJSON {
    static let decoder: JSONDecoder = {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        return d
    }()
    static let encoder: JSONEncoder = {
        let e = JSONEncoder()
        e.keyEncodingStrategy = .convertToSnakeCase
        return e
    }()
}

struct TelemetryTick: Codable {
    let timestamp: String
    let source: String
    let hrBpm: Double?
    let hrvMs: Double?
    let hrv7dBaselineMs: Double?
    let stressScore: Double?
    let sleepScore: Double?
    let sleepHours: Double?
    let recoveryPct: Double?
    let trainingLoad: Double?
    let lastWorkoutId: String?
    let lastWorkoutSummary: String?
    let wizPowerOn: Bool?
    let wizBrightness: Int?
    let wizColorTemp: Int?
    let macIdleSec: Double?
    let macAppCategory: String?
    let focusStreakMin: Double?

    enum CodingKeys: String, CodingKey {
        case timestamp, source, hrBpm, hrvMs, stressScore, sleepScore, sleepHours, recoveryPct, trainingLoad, lastWorkoutId, lastWorkoutSummary, wizPowerOn, wizBrightness, wizColorTemp, macIdleSec, macAppCategory, focusStreakMin
        case hrv7dBaselineMs = "hrv7DBaselineMs"
    }
}

struct StateVector: Codable {
    let timestamp: String
    let familiarity: Double
    let energy: Double
    let surprise: Double
    let friction: Double
    let plasticityLocked: Bool

}

struct VibeScore: Codable, Identifiable {
    var id: String { name }
    let name: String
    let pct: Int
}

struct ModulationPolicy: Codable {
    let mode: String
    let effort: String
    let maxSentences: Int
    let tone: String
    let rationale: String
    let directives: [String]
    let vibes: [VibeScore]
    let hrvDeltaPct: Double?
    let focusStreakMin: Double
    let contextSwitches10m: Int
    let learnedHours: Int

    enum CodingKeys: String, CodingKey {
        case mode, effort, tone, rationale, directives, vibes, maxSentences, hrvDeltaPct, focusStreakMin, learnedHours
        case contextSwitches10m = "contextSwitches10M"
    }
}

struct ReplyPreview: Codable, Equatable {
    let id: Int
    let sender: String
    let snippet: String
    let kind: String?
    let icon: String?
    let title: String?
    let blurb: String?

    init(id: Int, sender: String, snippet: String, kind: String? = nil, icon: String? = nil, title: String? = nil, blurb: String? = nil) {
        self.id = id; self.sender = sender; self.snippet = snippet
        self.kind = kind; self.icon = icon; self.title = title; self.blurb = blurb
    }
}

struct MessageReaction: Codable, Equatable, Identifiable {
    let emoji: String
    let by: [String]
    var id: String { emoji }
}

struct ChatMessage: Codable, Identifiable, Equatable {
    let id: Int?
    let timestamp: String
    let role: String
    let content: String
    let mode: String?
    let proactive: Bool
    let replyToId: Int?
    let replyPreview: ReplyPreview?
    let reactions: [MessageReaction]

    enum CodingKeys: String, CodingKey { case id, timestamp, role, content, mode, proactive, reactions, replyToId, replyPreview }

    init(
        id: Int?,
        timestamp: String,
        role: String,
        content: String,
        mode: String?,
        proactive: Bool,
        replyToId: Int? = nil,
        replyPreview: ReplyPreview? = nil,
        reactions: [MessageReaction] = []
    ) {
        self.id = id
        self.timestamp = timestamp
        self.role = role
        self.content = content
        self.mode = mode
        self.proactive = proactive
        self.replyToId = replyToId
        self.replyPreview = replyPreview
        self.reactions = reactions
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decodeIfPresent(Int.self, forKey: .id)
        timestamp = try c.decode(String.self, forKey: .timestamp)
        role = try c.decode(String.self, forKey: .role)
        content = try c.decode(String.self, forKey: .content)
        mode = try c.decodeIfPresent(String.self, forKey: .mode)
        proactive = (try? c.decode(Bool.self, forKey: .proactive)) ?? false
        replyToId = try c.decodeIfPresent(Int.self, forKey: .replyToId)
        replyPreview = try c.decodeIfPresent(ReplyPreview.self, forKey: .replyPreview)
        reactions = (try? c.decodeIfPresent([MessageReaction].self, forKey: .reactions)) ?? []
    }

    var stableId: String {
        if let id { return "\(id)" }
        return "\(timestamp)-\(role)-\(content.prefix(16))"
    }
}

struct ScheduledCheckin: Codable, Identifiable {
    var id: Int?
    var label: String
    var kind: String
    var triggerKey: String
    var prompt: String
    var cooldownMin: Int
    var enabled: Bool
    var lastFiredAt: String?

}

struct IosState: Codable {
    let locationContext: String?
    let etaHomeMin: Double?
    let focusMode: String?
    let carplayConnected: Bool?
    let isCharging: Bool?
    let batteryPct: Double?
    let stepsToday: Int?
    let activeEnergyKcal: Double?
    let mindfulMinutes: Double?
    let lastEventType: String
    let updatedAt: String

}

struct SalienceDelta: Codable, Identifiable {
    var id: String { "\(channel)-\(label)" }
    let channel: String
    let label: String
    let zScore: Double
    let direction: String
    let detail: String

}

struct ThalamusSnapshot: Codable {
    let fusedHr: Double?
    let fusedHrv: Double?
    let fusedStress: Double?
    let fusedSleep: Double?
    let fusedRecovery: Double?
    let fusedEnergy: Double
    let fusedStrain: Double
    let solarElevationDeg: Double?
    let solarPhase: String
    let topSalience: [SalienceDelta]
    let iosState: IosState?
    let fusionCount: Int
    let lastFusionAt: String

}

struct ActuatorActionLog: Codable, Identifiable, Equatable {
    let id: Int?
    let timestamp: String
    let actuator: String
    let tier: String
    let summary: String
    let status: String
    let payloadJson: String
    let reversible: Bool

    var stableId: String {
        if let id { return "\(id)" }
        return "\(timestamp)-\(actuator)-\(summary.prefix(12))"
    }

    var tierBadge: String {
        switch tier {
        case "tier0_reflex": return "T0"
        case "tier1_device": return "T1"
        default: return "T2"
        }
    }

}

struct InterestRecord: Codable, Identifiable {
    let slug: String
    let topic: String
    let category: String
    let salience: Double
    let mentions: Int

    var id: String { slug }
}

struct SandboxArtifact: Codable, Identifiable {
    let filename: String
    let previewUrl: String
    let bytes: Int
    let isPlayable: Bool

    var id: String { filename }

}

struct AgentExperience: Codable, Identifiable {
    let id: Int?
    let createdAt: String
    let topicSlug: String
    let source: String
    let mode: String?
    let title: String
    let url: String?
    let imageUrl: String?
    let excerpt: String
    let reflection: String
    let shareability: Double
    let sharedAt: String?

    var stableId: String {
        if let id { return "\(id)" }
        return "\(createdAt)-\(title.prefix(20))"
    }

}

struct CuriositySnapshot: Codable {
    let curiosityPressure: Double
    let foragesToday: Int
    let dailyCap: Int
    let unsharedFinds: Int
    let topInterests: [InterestRecord]
    let recentExperiences: [AgentExperience]
    let lastForageTopic: String?
    let impulseChecksTotal: Int?
    let quietDecisionsTotal: Int?
    let notebookEntries: Int?
    let sandboxArtifacts: [SandboxArtifact]?

}

struct TotemDevice: Codable, Identifiable {
    let name: String
    let displayName: String?
    let room: String?
    let state: String
    let kind: String?
    let path: String?
    let on: Bool?
    let brightness: Int?
    let colorTempKelvin: Int?
    let hue: Double?
    let saturation: Double?
    let capabilities: [String]?

    var id: String { "\(room ?? "")/\(name)" }
    var effectiveName: String {
        if let dn = displayName?.trimmingCharacters(in: .whitespacesAndNewlines), !dn.isEmpty {
            return dn
        }
        return name
    }
    var targetName: String {
        if let room, !room.isEmpty { return "\(room)/\(name)" }
        return name
    }
    var isOn: Bool { on ?? state.lowercased().hasPrefix("on") }
    var brightnessPct: Int {
        if let b = brightness { return max(5, min(100, b)) }
        return isOn ? 100 : 50
    }

}

struct KokoroVoiceOption: Identifiable, Hashable, Codable {
    let id: String
    let label: String
    let accent: String

    static let all: [KokoroVoiceOption] = [
        .init(id: "am_puck", label: "Puck", accent: "US"),
        .init(id: "am_liam", label: "Liam", accent: "US"),
        .init(id: "am_eric", label: "Eric", accent: "US"),
        .init(id: "am_echo", label: "Echo", accent: "US"),
        .init(id: "am_michael", label: "Michael", accent: "US"),
        .init(id: "am_fenrir", label: "Fenrir", accent: "US"),
        .init(id: "af_heart", label: "Heart", accent: "US"),
        .init(id: "af_bella", label: "Bella", accent: "US"),
        .init(id: "af_nova", label: "Nova", accent: "US"),
        .init(id: "af_sarah", label: "Sarah", accent: "US"),
        .init(id: "af_sky", label: "Sky", accent: "US"),
        .init(id: "bm_fable", label: "Fable", accent: "UK"),
        .init(id: "bm_daniel", label: "Daniel", accent: "UK"),
        .init(id: "bm_george", label: "George", accent: "UK"),
        .init(id: "bf_emma", label: "Emma", accent: "UK"),
        .init(id: "bf_alice", label: "Alice", accent: "UK"),
        .init(id: "bf_lily", label: "Lily", accent: "UK"),
    ]

    static func label(for id: String) -> String {
        all.first(where: { $0.id == id })?.label ?? "Michael"
    }
}

struct TotemHubSnapshot: Codable {
    let installed: Bool
    let running: Bool
    let hubUrl: String
    let version: String?
    let deviceCount: Int
    let roomCount: Int
    let integrationsRunning: Int
    let approvalsWaiting: Int
    let devices: [TotemDevice]
    let scenes: [String]
    let detail: String

}

struct AgentIdentity: Codable, Equatable {
    let name: String
    let tagline: String?
    let avatarUrl: String?

}

struct StudioStepLog: Codable, Identifiable, Equatable {
    let step: Int
    let phase: String
    let summary: String
    let timestamp: String

    var id: String { "\(step)-\(timestamp)" }
}

struct StudioLoopStatus: Codable, Equatable {
    let active: Bool
    let title: String?
    let phase: String?
    let progress: Double?
    let goal: String?
    let step: Int
    let maxSteps: Int
    let effort: String
    let lastNote: String?
    let startedAt: String?
    let recentSteps: [StudioStepLog]?
    let artifacts: [String]?

}

struct AgentPlaylistTrack: Codable, Identifiable {
    let id: Int?
    let trackId: String
    let title: String
    let artist: String
    let album: String?
    let note: String?
    let addedAt: String
    let syncedToIos: Bool

    var stableId: String {
        if let id { return "\(id)-\(trackId)" }
        return trackId
    }

}

struct AgentPlaylistSnapshot: Codable {
    let name: String
    let description: String?
    let tracks: [AgentPlaylistTrack]
    let unsyncedTrackIds: [String]

}

struct EndocrineSnapshot: Codable {
    let drive: Double
    let strain: Double
    let bonding: Double
    let quiet: Double
    let agitation: Double
    let valence: Double
    let arousal: Double
    let dominance: Double
    let emotionLabel: String
    let driveSensitivity: Double
    let strainSensitivity: Double
    let tideLabel: String
    let plasticityGain: Double
    let inwardDmnGain: Double
    let outwardActionBias: Double

}

struct InsulaSnapshot: Codable {
    let energy: Double?
    let energyState: String?
    let energySpentToday: Double?
    let comfortWarmth: Double?
    let stamina: Double?
    let muscleStrengths: [String: Double]?
    let preferredAction: String?
    let policyUpdates: Int?
    let boredom: Double
    let creativeItch: Double
    let curiosityDebt: Double
    let socialSaturation: Double
    let boredomAnnoyance: Double
    let studioUrge: Double
    let impulsePaceMultiplier: Double
    let dominantDrive: String
    let feltTexture: String
    let endocrine: EndocrineSnapshot?

}

struct MemoryVitalitySnapshot: Codable {
    let totalTraces: Int
    let vividCount: Int
    let blurredCount: Int
    let fadedCount: Int
    let avgEmotionalWeight: Double
    let reconsolidationsTotal: Int

}

struct DmnThread: Codable, Identifiable {
    let slug: String
    let thesis: String
    let status: String
    let conviction: Double
    let emotionalCharge: Double
    let revisionCount: Int
    let stanceHistory: [String]
    let createdAt: String
    let updatedAt: String

    var id: String { slug }

}

struct DmnSnapshot: Codable {
    let totalWanderings: Int
    let mindChangesTotal: Int
    let lastWanderAt: String?
    let lastSynthesis: String?
    let activeThreads: [DmnThread]
    let evolvedThreads: [DmnThread]

}

struct MonologueEntry: Codable, Identifiable {
    let id: Int?
    let timestamp: String
    let kind: String
    let driveContext: String
    let content: String
    let impulseAction: String?
    let actedOn: Bool

    var stableId: String {
        if let id { return "\(id)" }
        return "\(timestamp)-\(content.prefix(18))"
    }

}

struct MonologueSnapshot: Codable {
    let totalEntries: Int
    let lastThoughtAt: String?
    let recentEntries: [MonologueEntry]

}

struct SpeakerMatchResult: Codable {
    let key: String
    let label: String
    let similarity: Double
    let isNovel: Bool
    let familiarityCount: Int
    let valence: Double
    let arousal: Double
    let trust: Double

}

struct VoiceTurnResponse: Codable {
    let replyText: String
    let audioBase64: String?
    let audioMime: String?
    let voiceName: String
    let speechRateWpm: Int
    let speaker: SpeakerMatchResult?

}

struct VoiceStreamFrame: Codable {
    let type: String
    let index: Int?
    let text: String?
    let audioBase64: String?
    let replyText: String?
    let error: String?
    let tier: String?
    let bridgeText: String?
    let reason: String?

}

struct VoicePreviewResponse: Codable {
    let audioBase64: String
    let audioMime: String
    let voiceName: String

}

struct VoiceCatalogResponse: Codable {
    let agentId: String?
    let selectedVoice: String
    let kokoroReachable: Bool
    let voices: [KokoroVoiceOption]

}

struct AgentStory: Codable, Identifiable, Equatable {
    let id: Int
    let createdAt: String
    let expiresAt: String
    let kind: String
    let caption: String
    let title: String?
    let source: String?
    let url: String?
    let mediaPath: String?
    let moodColor: String?
    let viewedAt: String?
    let reaction: String?
    let replied: Bool?

}

struct StoriesSnapshot: Codable, Equatable {
    let activeStories: [AgentStory]
    let unseenCount: Int
    let totalPosted: Int

}

struct LiveSnapshot: Codable {
    let state: StateVector
    let policy: ModulationPolicy
    let latestTick: TelemetryTick?
    let chatHistory: [ChatMessage]
    let corosStatus: String
    let thalamus: ThalamusSnapshot
    let recentActions: [ActuatorActionLog]
    let vibeCorrections: Int?
    let curiosity: CuriositySnapshot?
    let identity: AgentIdentity?
    let studio: StudioLoopStatus?
    let playlist: AgentPlaylistSnapshot?
    let insula: InsulaSnapshot?
    let memoryVitality: MemoryVitalitySnapshot?
    let dmn: DmnSnapshot?
    let monologue: MonologueSnapshot?
    let stories: StoriesSnapshot?
    let chatInFlight: Bool?

    /// True only when fields rendered by `ChatView` changed, letting background polling skip
    /// telemetry-only churn (e.g. `energy.avg_total_mw`) that would otherwise re-diff the scroll list every 2s.
    func hasChatVisibleDifference(from other: LiveSnapshot) -> Bool {
        if chatInFlight != other.chatInFlight { return true }
        if chatHistory != other.chatHistory { return true }
        if studio != other.studio { return true }
        if identity != other.identity { return true }
        if stories != other.stories { return true }
        if policy.mode != other.policy.mode || policy.rationale != other.policy.rationale { return true }
        if insula?.endocrine?.emotionLabel != other.insula?.endocrine?.emotionLabel { return true }
        if latestTick?.hrBpm != other.latestTick?.hrBpm { return true }
        return false
    }
}

struct ChatReply: Codable {
    let text: String
    let bubbles: [String]?
    let state: StateVector
    let policy: ModulationPolicy
    let silentClosure: Bool?

}

struct SleepCycleSummary: Codable {
    let timestamp: String
    let eventsProcessed: Int
    let dreamsPath: String
    let plasticityLocked: Bool
    let preview: String

}

struct IosSignalPayload: Codable {
    let eventType: String
    var locationContext: String? = nil
    var etaHomeMin: Double? = nil
    var focusMode: String? = nil
    var carplayConnected: Bool? = nil
    var isCharging: Bool? = nil
    var batteryPct: Double? = nil
    var stepsToday: Int? = nil
    var activeEnergyKcal: Double? = nil
    var mindfulMinutes: Double? = nil
    var moodNote: String? = nil

}

struct IosIngestResponse: Codable {
    let status: String
    let plasticityAutoLocked: Bool
    let thalamus: ThalamusSnapshot
    let state: StateVector
    let policy: ModulationPolicy
    let triggeredActions: [ActuatorActionLog]

}

struct BskyPostCardPayload: Codable, Identifiable {
    var id: String { "\(url ?? handle)-\(text.prefix(24))" }
    let handle: String
    let authorName: String?
    let text: String
    let url: String?
    let createdAt: String?
    let isSelf: Bool?

}

struct BskyRecentPost: Codable, Identifiable {
    let uri: String
    let cid: String?
    let text: String
    let replyToHandle: String?
    let createdAt: String

    var id: String { uri }

    func webURL(handle: String) -> URL? {
        let parts = uri.split(separator: "/")
        guard let rkey = parts.last else { return URL(string: "https://bsky.app/profile/\(handle)") }
        return URL(string: "https://bsky.app/profile/\(handle)/post/\(rkey)")
    }
}

struct BskySnapshot: Codable {
    let configured: Bool
    let enabled: Bool
    let handle: String?
    let did: String?
    let profileUrl: String?
    let postsTotal: Int
    let repliesTotal: Int
    let likesGivenTotal: Int
    let repostsGivenTotal: Int?
    let followsTotal: Int
    let unfollowsTotal: Int?
    let engagementReceivedTotal: Int
    let hijackAttemptsBlocked: Int
    let recentPosts: [BskyRecentPost]?

}

struct AutonomicSnapshot: Codable {
    let enabled: Bool
    let reflexesFiredTotal: Int
    let overridesLearned: Int
    let confirmationsLearned: Int
    let policyUpdates: Int
    let lastReflexSummary: String?

}

struct VisionStateSnapshot: Codable {
    let enabled: Bool
    let allowLlmGlances: Bool?
    let intervalSec: Int?
    let deviceIndex: String
    let lastGlanceAt: String?
    let lastLuma: Double?
    let lastWarmth: Double?
    let lastMotion: Double?
    let lastSceneCue: String?
    let lastError: String?

}

struct ActionCardLink: Codable, Hashable, Identifiable {
    let label: String
    let url: String
    let primary: Bool

    var id: String { "\(label)|\(url)" }

    enum CodingKeys: String, CodingKey { case label, url, primary }

    init(label: String, url: String, primary: Bool = false) {
        self.label = label
        self.url = url
        self.primary = primary
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let rawUrl = (try container.decode(String.self, forKey: .url))
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !rawUrl.isEmpty else {
            throw DecodingError.dataCorruptedError(
                forKey: .url,
                in: container,
                debugDescription: "ActionCardLink url must not be empty"
            )
        }
        let rawLabel = (try container.decodeIfPresent(String.self, forKey: .label) ?? "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        self.label = rawLabel.isEmpty ? ActionCardPayload.inferLinkLabel(rawUrl) : rawLabel
        self.url = rawUrl
        self.primary = (try container.decodeIfPresent(Bool.self, forKey: .primary)) ?? false
    }
}

struct ActionCardPayload: Codable, Identifiable {
    let kind: String
    let icon: String?
    let title: String
    let subtitle: String?
    let url: String?
    let links: [ActionCardLink]
    let details: [String]

    var id: String { "\(kind)-\(title)-\(subtitle ?? "")-\(url ?? "")-\(links.count)-\(details.count)" }

    var isRichCard: Bool {
        ["device_deploy", "device_deploy_error", "studio_complete", "studio_halt"].contains(kind)
            || !links.isEmpty || !details.isEmpty
    }

    var resolvedLinks: [ActionCardLink] {
        var out: [ActionCardLink] = []; var seen = Set<String>(); var seenPrimary = false
        for item in links where !item.url.isEmpty && !seen.contains(item.url) && out.count < 4 {
            seen.insert(item.url)
            let isPrimary = item.primary && !seenPrimary
            if isPrimary { seenPrimary = true }
            out.append(ActionCardLink(label: item.label, url: item.url, primary: isPrimary))
        }
        if out.isEmpty, let fallback = url, !fallback.isEmpty {
            out.append(ActionCardLink(label: Self.inferLinkLabel(fallback), url: fallback, primary: true))
        }
        return out
    }

    static func inferLinkLabel(_ rawUrl: String) -> String {
        let s = rawUrl.trimmingCharacters(in: .whitespacesAndNewlines)
        for (needle, prefix) in [("/pull/", "PR #"), ("/issues/", "Issue #")] {
            if let r = s.range(of: needle) {
                let digits = s[r.upperBound...].prefix { $0.isNumber }
                if !digits.isEmpty { return "\(prefix)\(digits)" }
            }
        }
        if s.hasPrefix("/sandbox/") {
            let clean = (String(s.dropFirst(9)).split(whereSeparator: { $0 == "?" || $0 == "#" }).first.map(String.init) ?? "")
                .trimmingCharacters(in: CharacterSet(charactersIn: "/"))
            if clean.hasSuffix("/index.html"), let name = clean.dropLast(11).split(separator: "/").last.map(String.init), !name.isEmpty {
                return name.lowercased().contains("preview") ? name : "\(name) preview"
            }
            let segs = clean.split(separator: "/").map(String.init)
            if segs.count >= 2 { return "\(segs[segs.count - 2])/\(segs[segs.count - 1])" }
            if let last = segs.last, !last.isEmpty { return last }
        }
        if let host = URL(string: s)?.host, !host.isEmpty { return host.hasPrefix("www.") ? String(host.dropFirst(4)) : host }
        return "Open"
    }

    init(kind: String = "action", icon: String? = nil, title: String, subtitle: String? = nil, url: String? = nil, links: [ActionCardLink] = [], details: [String] = []) {
        self.kind = kind; self.icon = icon; self.title = title; self.subtitle = subtitle; self.url = url; self.links = links; self.details = details
    }

    enum CodingKeys: String, CodingKey { case kind, icon, title, subtitle, url, links, details }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let rawTitle = (try container.decode(String.self, forKey: .title))
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !rawTitle.isEmpty else {
            throw DecodingError.dataCorruptedError(
                forKey: .title,
                in: container,
                debugDescription: "ActionCardPayload title must not be empty"
            )
        }
        let rawKind = (try container.decodeIfPresent(String.self, forKey: .kind))?
            .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let rawIcon = (try container.decodeIfPresent(String.self, forKey: .icon))?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let rawSub = (try container.decodeIfPresent(String.self, forKey: .subtitle))?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let rawUrl = (try container.decodeIfPresent(String.self, forKey: .url))?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let rawLinks = (try? container.decodeIfPresent([ActionCardLink].self, forKey: .links)) ?? []
        var parsedDetails: [String] = []
        if let arr = try? container.decodeIfPresent([String].self, forKey: .details) {
            parsedDetails = arr
                .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
                .filter { !$0.isEmpty }
        } else if let single = try? container.decodeIfPresent(String.self, forKey: .details) {
            parsedDetails = single
                .components(separatedBy: .newlines)
                .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
                .filter { !$0.isEmpty }
        }
        self.kind = rawKind.isEmpty ? "action" : rawKind
        self.icon = (rawIcon?.isEmpty == false) ? rawIcon : nil
        self.title = rawTitle
        self.subtitle = (rawSub?.isEmpty == false) ? rawSub : nil
        self.url = (rawUrl?.isEmpty == false) ? rawUrl : nil
        self.links = Array(rawLinks.prefix(4))
        self.details = Array(parsedDetails.prefix(8))
    }
}

enum ScreenTimeRange: String, CaseIterable, Identifiable {
    case today = "today"
    case last24h = "24h"
    case last7d = "7d"
    case last30d = "30d"

    var id: String { rawValue }

    var pillLabel: String {
        switch self {
        case .today: return "Today"
        case .last24h: return "24h"
        case .last7d: return "7d"
        case .last30d: return "30d"
        }
    }

    var fullTitle: String {
        switch self {
        case .today: return "Today"
        case .last24h: return "Last 24 hours"
        case .last7d: return "Last 7 days"
        case .last30d: return "Last 30 days"
        }
    }

    var comparisonTarget: String {
        switch self {
        case .today: return "yesterday"
        case .last24h: return "prior 24h"
        case .last7d: return "prior week"
        case .last30d: return "prior 30d"
        }
    }
}

struct ScreenTimeCategory: Codable, Identifiable {
    let id: String
    let label: String
    let minutes: Double
    let actions: Int
    let sharePct: Double
    let color: String

}

struct ScreenTimeBucketSlice: Codable, Identifiable {
    let category: String
    let minutes: Double
    let color: String

    var id: String { category }
}

struct ScreenTimeBucket: Codable, Identifiable {
    let index: Int
    let label: String
    let shortLabel: String
    let minutes: Double
    let capacityMinutes: Double
    let events: Int
    let topCategory: String
    let isFuture: Bool
    let slices: [ScreenTimeBucketSlice]

    var id: Int { index }

}

struct ScreenTimeHourBucket: Codable, Identifiable {
    let hour: Int
    let minutes: Double
    let events: Int
    let topCategory: String

    var id: Int { hour }

}

struct ScreenTimeRecentItem: Codable, Identifiable {
    let timestamp: String
    let category: String
    let label: String

    var id: String { "\(timestamp)-\(label.prefix(24))" }
}

struct ScreenTimeSnapshot: Codable {
    let range: String
    let rangeLabel: String
    let bucketUnit: String
    let windowHours: Int
    let totalActiveMinutes: Double
    let dailyAverageMinutes: Double
    let previousPeriodMinutes: Double?
    let deltaPct: Double?
    let totalActions: Int
    let topCategory: String
    let axisLabels: [String]
    let categories: [ScreenTimeCategory]
    let buckets: [ScreenTimeBucket]
    let hourly: [ScreenTimeHourBucket]
    let recentActivity: [ScreenTimeRecentItem]

    enum CodingKeys: String, CodingKey { case range, categories, buckets, hourly, rangeLabel, bucketUnit, windowHours, totalActiveMinutes, dailyAverageMinutes, previousPeriodMinutes, deltaPct, totalActions, topCategory, axisLabels, recentActivity }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        range = try c.decodeIfPresent(String.self, forKey: .range) ?? "today"
        rangeLabel = try c.decodeIfPresent(String.self, forKey: .rangeLabel) ?? "Today"
        bucketUnit = try c.decodeIfPresent(String.self, forKey: .bucketUnit) ?? "hour"
        windowHours = try c.decodeIfPresent(Int.self, forKey: .windowHours) ?? 24
        totalActiveMinutes = try c.decodeIfPresent(Double.self, forKey: .totalActiveMinutes) ?? 0
        dailyAverageMinutes = try c.decodeIfPresent(Double.self, forKey: .dailyAverageMinutes) ?? totalActiveMinutes
        previousPeriodMinutes = try c.decodeIfPresent(Double.self, forKey: .previousPeriodMinutes)
        deltaPct = try c.decodeIfPresent(Double.self, forKey: .deltaPct)
        totalActions = try c.decodeIfPresent(Int.self, forKey: .totalActions) ?? 0
        topCategory = try c.decodeIfPresent(String.self, forKey: .topCategory) ?? "Quiet"
        axisLabels = try c.decodeIfPresent([String].self, forKey: .axisLabels) ?? []
        categories = try c.decodeIfPresent([ScreenTimeCategory].self, forKey: .categories) ?? []
        buckets = try c.decodeIfPresent([ScreenTimeBucket].self, forKey: .buckets) ?? []
        hourly = try c.decodeIfPresent([ScreenTimeHourBucket].self, forKey: .hourly) ?? []
        recentActivity = try c.decodeIfPresent([ScreenTimeRecentItem].self, forKey: .recentActivity) ?? []
    }
}

struct ChatMessagesPage: Codable {
    let messages: [ChatMessage]
    let hasMore: Bool
    let oldestId: Int?

}

struct MonologuePage: Codable {
    let entries: [MonologueEntry]
    let hasMore: Bool
    let oldestId: Int?

}

struct ActionsPage: Codable {
    let actions: [ActuatorActionLog]
    let hasMore: Bool
    let oldestId: Int?

}

struct ExperiencesPage: Codable {
    let items: [AgentExperience]
    let hasMore: Bool

    var experiences: [AgentExperience] { items }

}

struct ChatImageUploadResponse: Codable {
    let imageUrl: String
    let reply: ChatReply

}

struct FabricMotorBinding: Codable {
    let kind: String
    let target: String
    let payload: String
    let armed: Bool
    let firesCount: Int

}

struct FabricNeighborView: Codable, Identifiable {
    let id: Int
    let label: String
    let kind: String
    let weight: Double
}

struct FabricCellView: Codable, Identifiable {
    let id: Int
    let kind: String
    let label: String
    let key: String?
    let layer: Int
    let x: Double
    let y: Double
    let activation: Double
    let vitality: Double
    let adaptation: Double
    let myelination: Double
    let valence: Double
    let tension: Double?
    let fireCount: Int
    let distinctDays: Int
    let ageLabel: String
    let motor: FabricMotorBinding?
    let neighbors: [FabricNeighborView]

}

struct FabricEdgeView: Codable {
    let source: Int
    let target: Int
    let weight: Double
}

struct RemBridgeRecord: Codable, Identifiable {
    let cellId: Int
    let parentALabel: String
    let parentBLabel: String
    let insight: String
    let createdAt: String

    var id: Int { cellId }

}

struct DayHorizonBeat: Codable, Identifiable {
    let window: String
    let action: String
    let label: String
    let energyEst: Double

    var id: String { "\(window)-\(action)" }

}

struct DayHorizonProjection: Codable {
    let generatedAt: String
    let anchorCellId: Int?
    let anchorLabel: String?
    let anchorTension: Double
    let summary: String
    let beats: [DayHorizonBeat]
    let trajectoryValue: Double

}

struct FabricSnapshot: Codable {
    let cellCount: Int
    let capacity: Int
    let edgeCount: Int
    let memoryKb: Double
    let feltLine: String
    let energy: Double
    let endocrine: EndocrineSnapshot?
    let cells: [FabricCellView]
    let edges: [FabricEdgeView]
    let armedIntentions: [FabricCellView]
    let myelinatedSkills: [FabricCellView]
    let peopleClusters: [FabricCellView]
    let tastePull: [FabricCellView]
    let tasteSatiated: [FabricCellView]
    let openTensions: [FabricCellView]?
    let dayHorizon: DayHorizonProjection?
    let remBridges: [RemBridgeRecord]

}

enum RelativeTimeFormatter {
    private static let isoFractional: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()

    private static let isoPlain: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime]
        return f
    }()

    private static let sameYearDate: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "MMM d"
        return f
    }()

    private static let otherYearDate: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "MMM d, yyyy"
        return f
    }()

    private static let parsedDateCache: NSCache<NSString, NSDate> = {
        let c = NSCache<NSString, NSDate>()
        c.countLimit = 400
        return c
    }()

    static func parseISO(_ raw: String?) -> Date? {
        guard let trimmed = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
            return nil
        }
        let key = trimmed as NSString
        if let cached = parsedDateCache.object(forKey: key) {
            return cached as Date
        }
        guard let parsed = isoFractional.date(from: trimmed) ?? isoPlain.date(from: trimmed) else {
            return nil
        }
        parsedDateCache.setObject(parsed as NSDate, forKey: key)
        return parsed
    }

    static func string(from iso: String?) -> String {
        guard let date = parseISO(iso) else {
            return ""
        }
        let sec = Int(Date().timeIntervalSince(date))
        if sec < 45 { return "Just now" }
        let min = sec / 60
        if min < 60 { return "\(min)m ago" }
        let hr = min / 60
        if hr < 24 { return "\(hr)h ago" }
        let day = hr / 24
        if day < 7 { return "\(day)d ago" }
        let cal = Calendar.current
        if cal.component(.year, from: date) == cal.component(.year, from: Date()) {
            return sameYearDate.string(from: date)
        }
        return otherYearDate.string(from: date)
    }
}

struct SandboxAppEntry: Codable, Identifiable, Equatable {
    var id: String { url }
    let label: String
    let url: String
    let kind: String?
}

struct RegisteredSandbox: Codable, Identifiable, Equatable {
    let id: String
    let name: String
    let description: String?
    let repo: String?
    let dir: String
    let entryUrl: String
    let benchCmd: String?
    let tickCmd: String?
    let instructions: String?
    let installed: Bool?
    let fileCount: Int?
    let lastModified: String?
    let apps: [SandboxAppEntry]?
    let sharedAgents: [BackchannelParticipant]?
    let isShared: Bool?

    var resolvedApps: [SandboxAppEntry] {
        if let apps, !apps.isEmpty { return apps }
        return [SandboxAppEntry(label: "Main App", url: entryUrl, kind: "primary")]
    }

}

struct SandboxesListResponse: Codable {
    let sandboxes: [RegisteredSandbox]
}

struct AgentProfileItem: Codable, Identifiable, Equatable {
    let id: String
    let name: String
    let tagline: String?
    let accent: String?
    let avatarUrl: String?
    let ttsVoice: String?
    let isPrimary: Bool?
    let active: Bool?

}

struct AgentsListResponse: Codable {
    let activeId: String?
    let agents: [AgentProfileItem]

}

struct BackchannelParticipant: Codable, Identifiable, Equatable {
    let id: String
    let name: String
    let accent: String?
    let avatarUrl: String?
    let studio: StudioLoopStatus?

}

struct BackchannelAgentActivity: Codable, Identifiable, Equatable {
    let agentId: String
    let name: String
    let accent: String?
    let avatarUrl: String?
    let kind: String
    let label: String
    let startedAtMs: Int64?
    let updatedAtMs: Int64?

    var id: String { agentId }

}

struct BackchannelMessageItem: Codable, Identifiable, Equatable {
    let id: Int
    let senderId: String
    let senderName: String
    let senderAccent: String?
    let senderAvatarUrl: String?
    let content: String
    let replyTo: Int?
    let replyPreview: ReplyPreview?
    let reactions: [MessageReaction]
    let timestamp: String

    enum CodingKeys: String, CodingKey { case id, content, timestamp, reactions, senderId, senderName, senderAccent, senderAvatarUrl, replyTo, replyPreview }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(Int.self, forKey: .id)
        senderId = try c.decode(String.self, forKey: .senderId)
        senderName = try c.decode(String.self, forKey: .senderName)
        senderAccent = try c.decodeIfPresent(String.self, forKey: .senderAccent)
        senderAvatarUrl = try c.decodeIfPresent(String.self, forKey: .senderAvatarUrl)
        content = try c.decode(String.self, forKey: .content)
        replyTo = try c.decodeIfPresent(Int.self, forKey: .replyTo)
        replyPreview = try c.decodeIfPresent(ReplyPreview.self, forKey: .replyPreview)
        reactions = (try? c.decodeIfPresent([MessageReaction].self, forKey: .reactions)) ?? []
        timestamp = try c.decode(String.self, forKey: .timestamp)
    }
}

struct BackchannelTaskExecution: Codable, Equatable {
    let agentId, startedAt, state: String
    let studioTitle, endedAt: String?
}

struct BackchannelLiveWork: Codable, Equatable {
    let agentId: String
    let agentName, title, phase, startedAt, updatedAt: String?
    let step, maxSteps, linkedTaskId: Int?
}

struct BackchannelTaskItem: Codable, Identifiable, Equatable {
    let id: Int
    let title, status, priority: String
    let assigneeId, assigneeName, note, roomId, prUrl, executionState: String?
    let execution: BackchannelTaskExecution?
    let liveWork: BackchannelLiveWork?
    let isStaleClaim, studioLive: Bool?
    let staleMinutes: Int?

    var effectiveRoomId: String { let t = roomId?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""; return t.isEmpty ? "general" : t }
    var isDone: Bool { status == "done" }
    var isHighPriority: Bool { priority == "high" }
    var nextStatus: String { status == "triage" ? "active" : (status == "active" ? "done" : "triage") }

}

struct BackchannelTasksResponse: Codable { let ok: Bool?; let tasks: [BackchannelTaskItem]? }

struct BackchannelStateResponse: Codable {
    let room: RoomMetaItem?
    let messages: [BackchannelMessageItem]
    let participants: [BackchannelParticipant]?
    let activeAgents: [BackchannelAgentActivity]?
    let tasks: [BackchannelTaskItem]?

}

struct PeerDmMetadata: Codable, Equatable {
    let direction: String?
    let peerId: String?
    let peerName: String?
    let peerAccent: String?
    let peerAvatarUrl: String?

}

enum ConnectionPermission: String, CaseIterable, Identifiable, Codable, Equatable {
    case off = "off"
    case readOnly = "read_only"
    case ask = "ask"
    case autonomous = "autonomous"

    var id: String { rawValue }

    var shortLabel: String {
        switch self {
        case .off: return "Off"
        case .readOnly: return "Read"
        case .ask: return "Ask"
        case .autonomous: return "Auto"
        }
    }

    var fullLabel: String {
        switch self {
        case .off: return "Off"
        case .readOnly: return "Read only"
        case .ask: return "Ask"
        case .autonomous: return "Autonomous"
        }
    }
}

struct ConnectionRuleState: Codable, Equatable {
    let enabled: Bool
    let permission: String?
}

struct ConnectionFields: Codable, Equatable {
    let bskyHandle: String?
    let bskyPdsUrl: String?
    let hasAppPassword: Bool?
    let totemUrl: String?
    let totemArrivalScene: String?
    let wizBulbIps: String?
    let hasTotemToken: Bool?
    let cameraEnabled: Bool?
    let deviceIndex: String?
    let intervalSec: Int?
    let allowLlmGlances: Bool?
    let micEnabled: Bool?
}

struct ConnectionDirectoryItem: Codable, Identifiable, Equatable {
    let id: String
    let name: String
    let category: String
    let summary: String
    let status: String
    let statusDetail: String
    let configured: Bool
    let enabled: Bool
    let permission: String
    let supportsAutonomous: Bool
    let fields: ConnectionFields?

    var isOff: Bool { !enabled || status == "off" }

    var activePermission: ConnectionPermission {
        guard enabled else { return .off }
        return ConnectionPermission(rawValue: permission) ?? .readOnly
    }

    var permissionOptions: [ConnectionPermission] {
        supportsAutonomous ? [.off, .readOnly, .ask, .autonomous] : [.off, .readOnly]
    }

    var hasSetupFields: Bool {
        ["bluesky", "room_lights", "ambient_vision", "ambient_soundscape"].contains(id)
    }

    var needsSetup: Bool {
        !isOff && !configured && hasSetupFields
    }

    var displayDetail: String {
        if isOff {
            return summary.isEmpty ? statusDetail : summary
        }
        return statusDetail.isEmpty ? summary : statusDetail
    }

    var stateTag: String? {
        guard !isOff else { return nil }
        switch status {
        case "unconfigured": return "Needs setup"
        case "offline": return "Offline"
        default: return nil
        }
    }
}

struct ConnectionsSnapshot: Codable {
    let agentId: String?
    let connections: [String: ConnectionRuleState]
    let items: [ConnectionDirectoryItem]?
}

struct ConnectionTestResponse: Codable, Equatable {
    let ok: Bool
    let status: String
    let detail: String
}

struct LiveVisionFrameResponse: Codable {
    let ok: Bool
    let bufferedFrames: Int
    let surpriseZ: Float
    let triggered: Bool
    let cooldownRemainingMs: UInt64
    let surpriseBackend: String?
    let latentError: Float?
    let spatialHotspot: String?
    let vjepaLatencyMs: UInt64?
    let replyText: String?
    let audioBase64: String?
    let audioMime: String?

}

struct LiveVisionSnapshotResponse: Codable {
    let ok: Bool; let capturedFrom: String?; let surpriseBackend: String?
    let spatialHotspot: String?; let replyText: String?; let audioBase64: String?; let audioMime: String?
}

struct VjepaHealthInfo: Codable { let device: String?; let loaded: Bool?; let model: String? }

struct VjepaStatusResponse: Codable {
    let enabled: Bool; let reachable: Bool; let health: VjepaHealthInfo?; let predictionsServed: UInt64?
}

struct WorkspaceFileContent: Codable, Equatable {
    let path: String
    let name: String
    let isMarkdown: Bool
    let content: String

}
