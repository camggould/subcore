import Foundation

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
        case timestamp, source
        case hrBpm = "hr_bpm"
        case hrvMs = "hrv_ms"
        case hrv7dBaselineMs = "hrv_7d_baseline_ms"
        case stressScore = "stress_score"
        case sleepScore = "sleep_score"
        case sleepHours = "sleep_hours"
        case recoveryPct = "recovery_pct"
        case trainingLoad = "training_load"
        case lastWorkoutId = "last_workout_id"
        case lastWorkoutSummary = "last_workout_summary"
        case wizPowerOn = "wiz_power_on"
        case wizBrightness = "wiz_brightness"
        case wizColorTemp = "wiz_color_temp"
        case macIdleSec = "mac_idle_sec"
        case macAppCategory = "mac_app_category"
        case focusStreakMin = "focus_streak_min"
    }
}

struct StateVector: Codable {
    let timestamp: String
    let familiarity: Double
    let energy: Double
    let surprise: Double
    let friction: Double
    let plasticityLocked: Bool

    enum CodingKeys: String, CodingKey {
        case timestamp, familiarity, energy, surprise, friction
        case plasticityLocked = "plasticity_locked"
    }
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
        case mode, effort, tone, rationale, directives, vibes
        case maxSentences = "max_sentences"
        case hrvDeltaPct = "hrv_delta_pct"
        case focusStreakMin = "focus_streak_min"
        case contextSwitches10m = "context_switches_10m"
        case learnedHours = "learned_hours"
    }
}

struct EpisodicEvent: Codable, Identifiable {
    let id: Int?
    let timestamp: String
    let eventType: String
    let payloadJson: String
    let processedInSleep: Bool

    var stableId: String {
        if let id { return "\(id)" }
        return "\(timestamp)-\(eventType)"
    }

    enum CodingKeys: String, CodingKey {
        case id, timestamp
        case eventType = "event_type"
        case payloadJson = "payload_json"
        case processedInSleep = "processed_in_sleep"
    }
}

struct ReplyPreview: Codable, Equatable {
    let id: Int
    let sender: String
    let snippet: String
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

    enum CodingKeys: String, CodingKey {
        case id, timestamp, role, content, mode, proactive, reactions
        case replyToId = "reply_to_id"
        case replyPreview = "reply_preview"
    }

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

    enum CodingKeys: String, CodingKey {
        case id, label, kind, prompt, enabled
        case triggerKey = "trigger_key"
        case cooldownMin = "cooldown_min"
        case lastFiredAt = "last_fired_at"
    }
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

    enum CodingKeys: String, CodingKey {
        case locationContext = "location_context"
        case etaHomeMin = "eta_home_min"
        case focusMode = "focus_mode"
        case carplayConnected = "carplay_connected"
        case isCharging = "is_charging"
        case batteryPct = "battery_pct"
        case stepsToday = "steps_today"
        case activeEnergyKcal = "active_energy_kcal"
        case mindfulMinutes = "mindful_minutes"
        case lastEventType = "last_event_type"
        case updatedAt = "updated_at"
    }
}

struct SalienceDelta: Codable, Identifiable {
    var id: String { "\(channel)-\(label)" }
    let channel: String
    let label: String
    let zScore: Double
    let direction: String
    let detail: String

    enum CodingKeys: String, CodingKey {
        case channel, label, direction, detail
        case zScore = "z_score"
    }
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

    enum CodingKeys: String, CodingKey {
        case fusedHr = "fused_hr"
        case fusedHrv = "fused_hrv"
        case fusedStress = "fused_stress"
        case fusedSleep = "fused_sleep"
        case fusedRecovery = "fused_recovery"
        case fusedEnergy = "fused_energy"
        case fusedStrain = "fused_strain"
        case solarElevationDeg = "solar_elevation_deg"
        case solarPhase = "solar_phase"
        case topSalience = "top_salience"
        case iosState = "ios_state"
        case fusionCount = "fusion_count"
        case lastFusionAt = "last_fusion_at"
    }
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

    enum CodingKeys: String, CodingKey {
        case id, timestamp, actuator, tier, summary, status, reversible
        case payloadJson = "payload_json"
    }
}

struct StylePolicySnapshot: Codable {
    let targetWords: Int
    let directness: Double
    let casualRegister: Double
    let questionRate: Double
    let allowQuestion: Bool
    let turnsObserved: Int
    let turnRegister: String?

    enum CodingKeys: String, CodingKey {
        case directness
        case targetWords = "target_words"
        case casualRegister = "casual_register"
        case questionRate = "question_rate"
        case allowQuestion = "allow_question"
        case turnsObserved = "turns_observed"
        case turnRegister = "turn_register"
    }
}

struct SocialRhythmSnapshot: Codable {
    let totalChatsObserved: Int
    let daysObserved: Int
    let peakHours: [Int]
    let currentHourExpectation: Double
    let lastInstinctSummary: String?

    enum CodingKeys: String, CodingKey {
        case totalChatsObserved = "total_chats_observed"
        case daysObserved = "days_observed"
        case peakHours = "peak_hours"
        case currentHourExpectation = "current_hour_expectation"
        case lastInstinctSummary = "last_instinct_summary"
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

    enum CodingKeys: String, CodingKey {
        case filename, bytes
        case previewUrl = "preview_url"
        case isPlayable = "is_playable"
    }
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

    enum CodingKeys: String, CodingKey {
        case id, source, mode, title, url, excerpt, reflection, shareability
        case createdAt = "created_at"
        case topicSlug = "topic_slug"
        case imageUrl = "image_url"
        case sharedAt = "shared_at"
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

    enum CodingKeys: String, CodingKey {
        case curiosityPressure = "curiosity_pressure"
        case foragesToday = "forages_today"
        case dailyCap = "daily_cap"
        case unsharedFinds = "unshared_finds"
        case topInterests = "top_interests"
        case recentExperiences = "recent_experiences"
        case lastForageTopic = "last_forage_topic"
        case impulseChecksTotal = "impulse_checks_total"
        case quietDecisionsTotal = "quiet_decisions_total"
        case notebookEntries = "notebook_entries"
        case sandboxArtifacts = "sandbox_artifacts"
    }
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

    enum CodingKeys: String, CodingKey {
        case name, room, state, kind, path, on, brightness, hue, saturation, capabilities
        case displayName = "display_name"
        case colorTempKelvin = "color_temp_kelvin"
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

    enum CodingKeys: String, CodingKey {
        case installed, running, version, devices, scenes, detail
        case hubUrl = "hub_url"
        case deviceCount = "device_count"
        case roomCount = "room_count"
        case integrationsRunning = "integrations_running"
        case approvalsWaiting = "approvals_waiting"
    }
}

struct AgentIdentity: Codable, Equatable {
    let name: String
    let tagline: String?
    let avatarUrl: String?

    enum CodingKeys: String, CodingKey {
        case name, tagline
        case avatarUrl = "avatar_url"
    }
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

    enum CodingKeys: String, CodingKey {
        case active, title, phase, progress, goal, step, effort, artifacts
        case maxSteps = "max_steps"
        case lastNote = "last_note"
        case startedAt = "started_at"
        case recentSteps = "recent_steps"
    }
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

    enum CodingKeys: String, CodingKey {
        case id, title, artist, album, note
        case trackId = "track_id"
        case addedAt = "added_at"
        case syncedToIos = "synced_to_ios"
    }
}

struct AgentPlaylistSnapshot: Codable {
    let name: String
    let description: String?
    let tracks: [AgentPlaylistTrack]
    let unsyncedTrackIds: [String]

    enum CodingKeys: String, CodingKey {
        case name, description, tracks
        case unsyncedTrackIds = "unsynced_track_ids"
    }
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

    enum CodingKeys: String, CodingKey {
        case drive, strain, bonding, quiet, agitation, valence, arousal, dominance
        case emotionLabel = "emotion_label"
        case driveSensitivity = "drive_sensitivity"
        case strainSensitivity = "strain_sensitivity"
        case tideLabel = "tide_label"
        case plasticityGain = "plasticity_gain"
        case inwardDmnGain = "inward_dmn_gain"
        case outwardActionBias = "outward_action_bias"
    }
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

    enum CodingKeys: String, CodingKey {
        case energy, boredom, stamina, endocrine
        case energyState = "energy_state"
        case energySpentToday = "energy_spent_today"
        case comfortWarmth = "comfort_warmth"
        case muscleStrengths = "muscle_strengths"
        case preferredAction = "preferred_action"
        case policyUpdates = "policy_updates"
        case creativeItch = "creative_itch"
        case curiosityDebt = "curiosity_debt"
        case socialSaturation = "social_saturation"
        case boredomAnnoyance = "boredom_annoyance"
        case studioUrge = "studio_urge"
        case impulsePaceMultiplier = "impulse_pace_multiplier"
        case dominantDrive = "dominant_drive"
        case feltTexture = "felt_texture"
    }
}

struct MemoryVitalitySnapshot: Codable {
    let totalTraces: Int
    let vividCount: Int
    let blurredCount: Int
    let fadedCount: Int
    let avgEmotionalWeight: Double
    let reconsolidationsTotal: Int

    enum CodingKeys: String, CodingKey {
        case totalTraces = "total_traces"
        case vividCount = "vivid_count"
        case blurredCount = "blurred_count"
        case fadedCount = "faded_count"
        case avgEmotionalWeight = "avg_emotional_weight"
        case reconsolidationsTotal = "reconsolidations_total"
    }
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

    enum CodingKeys: String, CodingKey {
        case slug, thesis, status, conviction
        case emotionalCharge = "emotional_charge"
        case revisionCount = "revision_count"
        case stanceHistory = "stance_history"
        case createdAt = "created_at"
        case updatedAt = "updated_at"
    }
}

struct DmnSnapshot: Codable {
    let totalWanderings: Int
    let mindChangesTotal: Int
    let lastWanderAt: String?
    let lastSynthesis: String?
    let activeThreads: [DmnThread]
    let evolvedThreads: [DmnThread]

    enum CodingKeys: String, CodingKey {
        case totalWanderings = "total_wanderings"
        case mindChangesTotal = "mind_changes_total"
        case lastWanderAt = "last_wander_at"
        case lastSynthesis = "last_synthesis"
        case activeThreads = "active_threads"
        case evolvedThreads = "evolved_threads"
    }
}

struct WorkingThread: Codable, Identifiable {
    let source: String
    let gist: String
    let salience: Double
    let updatedAt: String

    var id: String { "\(source)-\(gist.prefix(24))" }

    enum CodingKeys: String, CodingKey {
        case source, gist, salience
        case updatedAt = "updated_at"
    }
}

struct WorkingMemorySnapshot: Codable {
    let activeTopic: String?
    let activeSpeakers: [String]
    let openThreads: [WorkingThread]
    let emotionalClimate: String
    let turnCountInSession: Int

    enum CodingKeys: String, CodingKey {
        case activeTopic = "active_topic"
        case activeSpeakers = "active_speakers"
        case openThreads = "open_threads"
        case emotionalClimate = "emotional_climate"
        case turnCountInSession = "turn_count_in_session"
    }
}

struct AssociativePrototype: Codable, Identifiable {
    let key: String
    let kind: String
    let label: String
    let familiarityCount: Int
    let valence: Double
    let arousal: Double
    let trust: Double

    var id: String { key }

    enum CodingKeys: String, CodingKey {
        case key, kind, label, valence, arousal, trust
        case familiarityCount = "familiarity_count"
    }
}

struct AssociativeSnapshot: Codable {
    let totalEngrams: Int
    let graduatedCoreMemories: Int
    let knownSpeakers: [AssociativePrototype]
    let sourceTrust: [AssociativePrototype]

    enum CodingKeys: String, CodingKey {
        case totalEngrams = "total_engrams"
        case graduatedCoreMemories = "graduated_core_memories"
        case knownSpeakers = "known_speakers"
        case sourceTrust = "source_trust"
    }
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

    enum CodingKeys: String, CodingKey {
        case id, timestamp, kind, content
        case driveContext = "drive_context"
        case impulseAction = "impulse_action"
        case actedOn = "acted_on"
    }
}

struct MonologueSnapshot: Codable {
    let totalEntries: Int
    let lastThoughtAt: String?
    let recentEntries: [MonologueEntry]

    enum CodingKeys: String, CodingKey {
        case totalEntries = "total_entries"
        case lastThoughtAt = "last_thought_at"
        case recentEntries = "recent_entries"
    }
}

struct BrainActivationEvent: Codable, Identifiable, Equatable {
    let timestamp: String
    let organ: String
    let intensity: Double
    let valence: Double
    let label: String
    let detail: String

    var id: String { "\(timestamp)-\(organ)-\(label.prefix(16))" }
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

    enum CodingKeys: String, CodingKey {
        case key, label, similarity, valence, arousal, trust
        case isNovel = "is_novel"
        case familiarityCount = "familiarity_count"
    }
}

struct VoiceTurnResponse: Codable {
    let replyText: String
    let audioBase64: String?
    let audioMime: String?
    let voiceName: String
    let speechRateWpm: Int
    let speaker: SpeakerMatchResult?
    let activations: [BrainActivationEvent]

    enum CodingKeys: String, CodingKey {
        case speaker, activations
        case replyText = "reply_text"
        case audioBase64 = "audio_base64"
        case audioMime = "audio_mime"
        case voiceName = "voice_name"
        case speechRateWpm = "speech_rate_wpm"
    }
}

struct VoiceStreamFrame: Codable {
    let type: String
    let index: Int?
    let text: String?
    let audioBase64: String?
    let replyText: String?
    let error: String?
    let activations: [BrainActivationEvent]?

    enum CodingKeys: String, CodingKey {
        case type, index, text, error, activations
        case audioBase64 = "audio_base64"
        case replyText = "reply_text"
    }
}

struct VoicePreviewResponse: Codable {
    let audioBase64: String
    let audioMime: String
    let voiceName: String

    enum CodingKeys: String, CodingKey {
        case audioBase64 = "audio_base64"
        case audioMime = "audio_mime"
        case voiceName = "voice_name"
    }
}

struct VoiceCatalogResponse: Codable {
    let agentId: String?
    let selectedVoice: String
    let kokoroReachable: Bool
    let voices: [KokoroVoiceOption]

    enum CodingKeys: String, CodingKey {
        case voices
        case agentId = "agent_id"
        case selectedVoice = "selected_voice"
        case kokoroReachable = "kokoro_reachable"
    }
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

    enum CodingKeys: String, CodingKey {
        case id, kind, caption, title, source, url, reaction, replied
        case createdAt = "created_at"
        case expiresAt = "expires_at"
        case mediaPath = "media_path"
        case moodColor = "mood_color"
        case viewedAt = "viewed_at"
    }
}

struct StoriesSnapshot: Codable, Equatable {
    let activeStories: [AgentStory]
    let unseenCount: Int
    let totalPosted: Int

    enum CodingKeys: String, CodingKey {
        case activeStories = "active_stories"
        case unseenCount = "unseen_count"
        case totalPosted = "total_posted"
    }
}

struct LiveSnapshot: Codable {
    let state: StateVector
    let policy: ModulationPolicy
    let latestTick: TelemetryTick?
    let recentEvents: [EpisodicEvent]
    let chatHistory: [ChatMessage]
    let corosStatus: String
    let thalamus: ThalamusSnapshot
    let recentActions: [ActuatorActionLog]
    let style: StylePolicySnapshot?
    let vibeCorrections: Int?
    let socialRhythm: SocialRhythmSnapshot?
    let curiosity: CuriositySnapshot?
    let identity: AgentIdentity?
    let studio: StudioLoopStatus?
    let playlist: AgentPlaylistSnapshot?
    let insula: InsulaSnapshot?
    let memoryVitality: MemoryVitalitySnapshot?
    let dmn: DmnSnapshot?
    let workingMemory: WorkingMemorySnapshot?
    let associative: AssociativeSnapshot?
    let monologue: MonologueSnapshot?
    let stories: StoriesSnapshot?
    let chatInFlight: Bool?

    enum CodingKeys: String, CodingKey {
        case state, policy, thalamus, style, curiosity, identity, studio, playlist, insula, dmn, associative, monologue, stories
        case chatInFlight = "chat_in_flight"
        case workingMemory = "working_memory"
        case memoryVitality = "memory_vitality"
        case latestTick = "latest_tick"
        case recentEvents = "recent_events"
        case chatHistory = "chat_history"
        case corosStatus = "coros_status"
        case recentActions = "recent_actions"
        case vibeCorrections = "vibe_corrections"
        case socialRhythm = "social_rhythm"
    }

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

    enum CodingKeys: String, CodingKey {
        case text, bubbles, state, policy
        case silentClosure = "silent_closure"
    }
}

struct SleepCycleSummary: Codable {
    let timestamp: String
    let eventsProcessed: Int
    let dreamsPath: String
    let plasticityLocked: Bool
    let preview: String

    enum CodingKeys: String, CodingKey {
        case timestamp, preview
        case eventsProcessed = "events_processed"
        case dreamsPath = "dreams_path"
        case plasticityLocked = "plasticity_locked"
    }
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

    enum CodingKeys: String, CodingKey {
        case eventType = "event_type"
        case locationContext = "location_context"
        case etaHomeMin = "eta_home_min"
        case focusMode = "focus_mode"
        case carplayConnected = "carplay_connected"
        case isCharging = "is_charging"
        case batteryPct = "battery_pct"
        case stepsToday = "steps_today"
        case activeEnergyKcal = "active_energy_kcal"
        case mindfulMinutes = "mindful_minutes"
        case moodNote = "mood_note"
    }
}

struct IosIngestResponse: Codable {
    let status: String
    let plasticityAutoLocked: Bool
    let thalamus: ThalamusSnapshot
    let state: StateVector
    let policy: ModulationPolicy
    let triggeredActions: [ActuatorActionLog]

    enum CodingKeys: String, CodingKey {
        case status, thalamus, state, policy
        case plasticityAutoLocked = "plasticity_auto_locked"
        case triggeredActions = "triggered_actions"
    }
}

struct BskyPostCardPayload: Codable, Identifiable {
    var id: String { "\(url ?? handle)-\(text.prefix(24))" }
    let handle: String
    let authorName: String?
    let text: String
    let url: String?
    let createdAt: String?
    let isSelf: Bool?

    enum CodingKeys: String, CodingKey {
        case handle, text, url
        case authorName = "author_name"
        case createdAt = "created_at"
        case isSelf = "is_self"
    }
}

struct BskyRecentPost: Codable, Identifiable {
    let uri: String
    let cid: String?
    let text: String
    let replyToHandle: String?
    let createdAt: String

    var id: String { uri }

    enum CodingKeys: String, CodingKey {
        case uri, cid, text
        case replyToHandle = "reply_to_handle"
        case createdAt = "created_at"
    }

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

    enum CodingKeys: String, CodingKey {
        case configured, enabled, handle, did
        case profileUrl = "profile_url"
        case postsTotal = "posts_total"
        case repliesTotal = "replies_total"
        case likesGivenTotal = "likes_given_total"
        case repostsGivenTotal = "reposts_given_total"
        case followsTotal = "follows_total"
        case unfollowsTotal = "unfollows_total"
        case engagementReceivedTotal = "engagement_received_total"
        case hijackAttemptsBlocked = "hijack_attempts_blocked"
        case recentPosts = "recent_posts"
    }
}

struct AutonomicSnapshot: Codable {
    let enabled: Bool
    let reflexesFiredTotal: Int
    let overridesLearned: Int
    let confirmationsLearned: Int
    let policyUpdates: Int
    let lastReflexSummary: String?

    enum CodingKeys: String, CodingKey {
        case enabled
        case reflexesFiredTotal = "reflexes_fired_total"
        case overridesLearned = "overrides_learned"
        case confirmationsLearned = "confirmations_learned"
        case policyUpdates = "policy_updates"
        case lastReflexSummary = "last_reflex_summary"
    }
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

    enum CodingKeys: String, CodingKey {
        case enabled
        case allowLlmGlances = "allow_llm_glances"
        case intervalSec = "interval_sec"
        case deviceIndex = "device_index"
        case lastGlanceAt = "last_glance_at"
        case lastLuma = "last_luma"
        case lastWarmth = "last_warmth"
        case lastMotion = "last_motion"
        case lastSceneCue = "last_scene_cue"
        case lastError = "last_error"
    }
}

struct ActionCardPayload: Codable, Identifiable {
    let kind: String
    let title: String
    let subtitle: String?
    let url: String?

    var id: String { "\(kind)-\(title)-\(subtitle ?? "")-\(url ?? "")" }

    init(kind: String = "action", title: String, subtitle: String? = nil, url: String? = nil) {
        self.kind = kind
        self.title = title
        self.subtitle = subtitle
        self.url = url
    }

    enum CodingKeys: String, CodingKey {
        case kind, title, subtitle, url
    }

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
        let rawSub = (try container.decodeIfPresent(String.self, forKey: .subtitle))?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let rawUrl = (try container.decodeIfPresent(String.self, forKey: .url))?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        self.kind = rawKind.isEmpty ? "action" : rawKind
        self.title = rawTitle
        self.subtitle = (rawSub?.isEmpty == false) ? rawSub : nil
        self.url = (rawUrl?.isEmpty == false) ? rawUrl : nil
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

    enum CodingKeys: String, CodingKey {
        case id, label, minutes, actions, color
        case sharePct = "share_pct"
    }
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

    enum CodingKeys: String, CodingKey {
        case index, label, minutes, events, slices
        case shortLabel = "short_label"
        case capacityMinutes = "capacity_minutes"
        case topCategory = "top_category"
        case isFuture = "is_future"
    }
}

struct ScreenTimeHourBucket: Codable, Identifiable {
    let hour: Int
    let minutes: Double
    let events: Int
    let topCategory: String

    var id: Int { hour }

    enum CodingKeys: String, CodingKey {
        case hour, minutes, events
        case topCategory = "top_category"
    }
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

    enum CodingKeys: String, CodingKey {
        case range, categories, buckets, hourly
        case rangeLabel = "range_label"
        case bucketUnit = "bucket_unit"
        case windowHours = "window_hours"
        case totalActiveMinutes = "total_active_minutes"
        case dailyAverageMinutes = "daily_average_minutes"
        case previousPeriodMinutes = "previous_period_minutes"
        case deltaPct = "delta_pct"
        case totalActions = "total_actions"
        case topCategory = "top_category"
        case axisLabels = "axis_labels"
        case recentActivity = "recent_activity"
    }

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

    enum CodingKeys: String, CodingKey {
        case messages
        case hasMore = "has_more"
        case oldestId = "oldest_id"
    }
}

struct MonologuePage: Codable {
    let entries: [MonologueEntry]
    let hasMore: Bool
    let oldestId: Int?

    enum CodingKeys: String, CodingKey {
        case entries
        case hasMore = "has_more"
        case oldestId = "oldest_id"
    }
}

struct ActionsPage: Codable {
    let actions: [ActuatorActionLog]
    let hasMore: Bool
    let oldestId: Int?

    enum CodingKeys: String, CodingKey {
        case actions
        case hasMore = "has_more"
        case oldestId = "oldest_id"
    }
}

struct ExperiencesPage: Codable {
    let items: [AgentExperience]
    let hasMore: Bool

    var experiences: [AgentExperience] { items }

    enum CodingKeys: String, CodingKey {
        case items
        case hasMore = "has_more"
    }
}

struct ChatImageUploadResponse: Codable {
    let imageUrl: String
    let reply: ChatReply

    enum CodingKeys: String, CodingKey {
        case reply
        case imageUrl = "image_url"
    }
}

struct FabricMotorBinding: Codable {
    let kind: String
    let target: String
    let payload: String
    let armed: Bool
    let firesCount: Int

    enum CodingKeys: String, CodingKey {
        case kind, target, payload, armed
        case firesCount = "fires_count"
    }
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

    enum CodingKeys: String, CodingKey {
        case id, kind, label, key, layer, x, y, activation, vitality, adaptation, myelination, valence, tension, motor, neighbors
        case fireCount = "fire_count"
        case distinctDays = "distinct_days"
        case ageLabel = "age_label"
    }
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

    enum CodingKeys: String, CodingKey {
        case insight
        case cellId = "cell_id"
        case parentALabel = "parent_a_label"
        case parentBLabel = "parent_b_label"
        case createdAt = "created_at"
    }
}

struct DayHorizonBeat: Codable, Identifiable {
    let window: String
    let action: String
    let label: String
    let energyEst: Double

    var id: String { "\(window)-\(action)" }

    enum CodingKeys: String, CodingKey {
        case window, action, label
        case energyEst = "energy_est"
    }
}

struct DayHorizonProjection: Codable {
    let generatedAt: String
    let anchorCellId: Int?
    let anchorLabel: String?
    let anchorTension: Double
    let summary: String
    let beats: [DayHorizonBeat]
    let trajectoryValue: Double

    enum CodingKeys: String, CodingKey {
        case summary, beats
        case generatedAt = "generated_at"
        case anchorCellId = "anchor_cell_id"
        case anchorLabel = "anchor_label"
        case anchorTension = "anchor_tension"
        case trajectoryValue = "trajectory_value"
    }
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

    enum CodingKeys: String, CodingKey {
        case capacity, energy, endocrine, cells, edges
        case cellCount = "cell_count"
        case edgeCount = "edge_count"
        case memoryKb = "memory_kb"
        case feltLine = "felt_line"
        case armedIntentions = "armed_intentions"
        case myelinatedSkills = "myelinated_skills"
        case peopleClusters = "people_clusters"
        case tastePull = "taste_pull"
        case tasteSatiated = "taste_satiated"
        case openTensions = "open_tensions"
        case dayHorizon = "day_horizon"
        case remBridges = "rem_bridges"
    }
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

    static func string(from iso: String?) -> String {
        guard let raw = iso?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else {
            return ""
        }
        guard let date = isoFractional.date(from: raw) ?? isoPlain.date(from: raw) else {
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

struct SandboxBenchCheck: Codable, Identifiable, Equatable {
    var id: String { name }
    let name: String
    let pass: Bool
    let detail: String?
}

struct SandboxBenchSnapshot: Codable, Equatable {
    let passed: Bool
    let checks: [SandboxBenchCheck]?
    let timestamp: String?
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
    let lastBench: SandboxBenchSnapshot?
    let sharedAgents: [BackchannelParticipant]?
    let isShared: Bool?

    var resolvedApps: [SandboxAppEntry] {
        if let apps, !apps.isEmpty { return apps }
        return [SandboxAppEntry(label: "Main App", url: entryUrl, kind: "primary")]
    }

    enum CodingKeys: String, CodingKey {
        case id, name, description, repo, dir, instructions, installed, apps
        case entryUrl = "entry_url"
        case benchCmd = "bench_cmd"
        case tickCmd = "tick_cmd"
        case fileCount = "file_count"
        case lastModified = "last_modified"
        case lastBench = "last_bench"
        case sharedAgents = "shared_agents"
        case isShared = "is_shared"
    }
}

struct SandboxesListResponse: Codable {
    let sandboxes: [RegisteredSandbox]
    let livePorts: [Int]?

    enum CodingKeys: String, CodingKey {
        case sandboxes
        case livePorts = "live_ports"
    }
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

    enum CodingKeys: String, CodingKey {
        case id, name, tagline, accent, active
        case avatarUrl = "avatar_url"
        case ttsVoice = "tts_voice"
        case isPrimary = "is_primary"
    }
}

struct AgentsListResponse: Codable {
    let activeId: String?
    let agents: [AgentProfileItem]

    enum CodingKeys: String, CodingKey {
        case agents
        case activeId = "active_id"
    }
}

struct BackchannelParticipant: Codable, Identifiable, Equatable {
    let id: String
    let name: String
    let accent: String?
    let avatarUrl: String?
    let studio: StudioLoopStatus?

    enum CodingKeys: String, CodingKey {
        case id, name, accent, studio
        case avatarUrl = "avatar_url"
    }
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

    enum CodingKeys: String, CodingKey {
        case name, accent, kind, label
        case agentId = "agent_id"
        case avatarUrl = "avatar_url"
        case startedAtMs = "started_at_ms"
        case updatedAtMs = "updated_at_ms"
    }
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

    enum CodingKeys: String, CodingKey {
        case id, content, timestamp, reactions
        case senderId = "sender_id"
        case senderName = "sender_name"
        case senderAccent = "sender_accent"
        case senderAvatarUrl = "sender_avatar_url"
        case replyTo = "reply_to"
        case replyPreview = "reply_preview"
    }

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
    enum CodingKeys: String, CodingKey {
        case state
        case agentId = "agent_id", studioTitle = "studio_title", startedAt = "started_at", endedAt = "ended_at"
    }
}

struct BackchannelLiveWork: Codable, Equatable {
    let agentId: String
    let agentName, title, phase, startedAt, updatedAt: String?
    let step, maxSteps, linkedTaskId: Int?
    enum CodingKeys: String, CodingKey {
        case title, phase, step
        case agentId = "agent_id", agentName = "agent_name", maxSteps = "max_steps"
        case linkedTaskId = "linked_task_id", startedAt = "started_at", updatedAt = "updated_at"
    }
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

    enum CodingKeys: String, CodingKey {
        case id, title, status, priority, note, execution
        case assigneeId = "assignee_id", assigneeName = "assignee_name", roomId = "room_id", prUrl = "pr_url"
        case executionState = "execution_state", isStaleClaim = "is_stale_claim", staleMinutes = "stale_minutes", studioLive = "studio_live"
        case liveWork = "live_work"
    }
}

struct BackchannelTasksResponse: Codable { let ok: Bool?; let tasks: [BackchannelTaskItem]? }

struct BackchannelStateResponse: Codable {
    let room: RoomMetaItem?
    let autoReply: Bool?
    let messages: [BackchannelMessageItem]
    let participants: [BackchannelParticipant]?
    let activeAgents: [BackchannelAgentActivity]?
    let tasks: [BackchannelTaskItem]?

    enum CodingKeys: String, CodingKey {
        case room, messages, participants, tasks
        case autoReply = "auto_reply"
        case activeAgents = "active_agents"
    }
}

struct PeerDmMetadata: Codable, Equatable {
    let direction: String?
    let peerId: String?
    let peerName: String?
    let peerAccent: String?
    let peerAvatarUrl: String?

    enum CodingKeys: String, CodingKey {
        case direction
        case peerId = "peer_id"
        case peerName = "peer_name"
        case peerAccent = "peer_accent"
        case peerAvatarUrl = "peer_avatar_url"
    }
}

struct ConnectionRuleState: Codable {
    let enabled: Bool
    let permission: String?
}

struct ConnectionsSnapshot: Codable {
    let agentId: String?
    let connections: [String: ConnectionRuleState]

    enum CodingKeys: String, CodingKey {
        case connections
        case agentId = "agent_id"
    }
}

struct LiveVisionFrameResponse: Codable {
    let ok: Bool
    let bufferedFrames: Int
    let surpriseZ: Float
    let triggered: Bool
    let cooldownRemainingMs: UInt64
    let replyText: String?
    let audioBase64: String?
    let audioMime: String?

    enum CodingKeys: String, CodingKey {
        case ok
        case bufferedFrames = "buffered_frames"
        case surpriseZ = "surprise_z"
        case triggered
        case cooldownRemainingMs = "cooldown_remaining_ms"
        case replyText = "reply_text"
        case audioBase64 = "audio_base64"
        case audioMime = "audio_mime"
    }
}

struct WorkspaceFileContent: Codable, Equatable {
    let path: String
    let name: String
    let isMarkdown: Bool
    let content: String

    enum CodingKeys: String, CodingKey {
        case path, name, content
        case isMarkdown = "is_markdown"
    }
}
