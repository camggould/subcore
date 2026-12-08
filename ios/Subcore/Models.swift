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

struct ChatMessage: Codable, Identifiable {
    let id: Int?
    let timestamp: String
    let role: String
    let content: String
    let mode: String?
    let proactive: Bool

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

struct ActuatorActionLog: Codable, Identifiable {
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

struct LiveSnapshot: Codable {
    let state: StateVector
    let policy: ModulationPolicy
    let latestTick: TelemetryTick?
    let recentEvents: [EpisodicEvent]
    let chatHistory: [ChatMessage]
    let corosStatus: String
    let thalamus: ThalamusSnapshot
    let recentActions: [ActuatorActionLog]

    enum CodingKeys: String, CodingKey {
        case state, policy, thalamus
        case latestTick = "latest_tick"
        case recentEvents = "recent_events"
        case chatHistory = "chat_history"
        case corosStatus = "coros_status"
        case recentActions = "recent_actions"
    }
}

struct ChatReply: Codable {
    let text: String
    let state: StateVector
    let policy: ModulationPolicy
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
