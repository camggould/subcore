use chrono::{Local, Utc};
use serde::{Deserialize, Serialize};

use crate::actuators::has_iphone_push_channel;
use crate::actuators::music::{
    is_actively_listening, load_now_playing, load_playlist_snapshot,
};
use crate::actuators::push_apns::{is_apns_configured, load_apns_devices};
use crate::actuators::totem::TotemHubSnapshot;
use crate::config::Settings;
use crate::core::amygdala::Amygdala;
use crate::core::associative::AssociativeMemory;
use crate::core::chronos::{TemporalCortex, TemporalSnapshot};
use crate::core::curiosity::CuriosityEngine;
use crate::core::dmn::DefaultModeNetwork;
use crate::core::insula::Insula;
use crate::core::monologue::InternalMonologue;
use crate::core::working_memory::WorkingMemory;
use crate::cortex::small_model::SmallModel;
use crate::db::EpisodicDb;
use crate::schemas::{
    AgentIdentity, AssociativeSnapshot, DmnSnapshot, InsulaSnapshot, MemoryVitalitySnapshot,
    MonologueSnapshot, NowPlayingState, StudioLoopStatus, WorkingMemorySnapshot,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelfModelPushStatus {
    pub apns_configured: bool,
    pub registered_ios_devices: usize,
    pub iphone_push_ready: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelfModelMusicStatus {
    pub actively_playing: bool,
    pub source: Option<String>,
    pub track: Option<String>,
    pub aux_mode: String,
    pub playlist_name: String,
    pub playlist_track_count: usize,
    pub playlist_unsynced_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelfModelSandboxStatus {
    pub container_name: String,
    pub workspace_mount: String,
    pub proxy_ports: String,
    pub github_repo: Option<String>,
    pub deploy_url: Option<String>,
    pub deploy_screenshots_ready: bool,
    pub studio_active: bool,
    pub studio_title: Option<String>,
    pub studio_step: usize,
    pub studio_max_steps: usize,
    pub studio_effort: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelfModelSmartHomeStatus {
    pub totem_running: bool,
    pub totem_device_count: usize,
    pub totem_scenes: Vec<String>,
    pub wiz_configured: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelfModelCuriosityStatus {
    pub notebook_entries: usize,
    pub unshared_finds: usize,
    pub multi_hop_enabled: bool,
    pub overnight_studio_enabled: bool,
}

/// First-class, dynamically-computed Proprioceptive Self-Model of the Subcore harness.
///
/// Built from live runtime state on every cortical invocation (chat, Creative Studio,
/// live song-change reactions, curiosity dives, and proactive wakes) so the core LLM
/// always has an exact, up-to-date understanding of its own brain layers, senses,
/// actuators, control tags, and hard boundaries—never stale hardcoded assumptions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessSelfModel {
    pub identity: AgentIdentity,
    pub mock_hardware: bool,
    pub temporal: TemporalSnapshot,
    pub insula: InsulaSnapshot,
    pub memory_vitality: MemoryVitalitySnapshot,
    pub dmn: DmnSnapshot,
    #[serde(default)]
    pub working_memory: WorkingMemorySnapshot,
    #[serde(default)]
    pub associative: AssociativeSnapshot,
    #[serde(default)]
    pub monologue: MonologueSnapshot,
    #[serde(default)]
    pub local_voice_ready: bool,
    #[serde(default)]
    pub brain_stream_live: bool,
    #[serde(default)]
    pub small_model_backend: String,
    #[serde(default)]
    pub perceptual_reframe_ready: bool,
    pub push: SelfModelPushStatus,
    pub music: SelfModelMusicStatus,
    pub sandbox: SelfModelSandboxStatus,
    pub smart_home: SelfModelSmartHomeStatus,
    pub curiosity: SelfModelCuriosityStatus,
    pub prompt_block: String,
}

impl HarnessSelfModel {
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        settings: &Settings,
        db: &EpisodicDb,
        identity: AgentIdentity,
        studio: &StudioLoopStatus,
        insula: Option<&InsulaSnapshot>,
        dmn: Option<&DmnSnapshot>,
        working_memory: Option<&WorkingMemorySnapshot>,
        monologue: Option<&MonologueSnapshot>,
        live_music_override: Option<&NowPlayingState>,
        totem: Option<&TotemHubSnapshot>,
    ) -> Self {
        let apns_devices = load_apns_devices(db);
        let push = SelfModelPushStatus {
            apns_configured: is_apns_configured(settings),
            registered_ios_devices: apns_devices.len(),
            iphone_push_ready: has_iphone_push_channel(settings, db),
        };

        let np_loaded = load_now_playing(db);
        let np = live_music_override.or(np_loaded.as_ref());
        let pl = load_playlist_snapshot(db);
        let track_str = np.and_then(|n| match (n.title.as_deref(), n.artist.as_deref()) {
            (Some(t), Some(a)) if !t.is_empty() && !a.is_empty() => Some(format!("\"{t}\" by {a}")),
            (Some(t), _) if !t.is_empty() => Some(format!("\"{t}\"")),
            _ => None,
        });
        let music = SelfModelMusicStatus {
            actively_playing: np.map(is_actively_listening).unwrap_or(false),
            source: np
                .map(|n| {
                    if n.source.is_empty() {
                        "ios".to_string()
                    } else {
                        n.source.clone()
                    }
                }),
            track: track_str,
            aux_mode: np
                .and_then(|n| n.aux_mode.clone())
                .unwrap_or_else(|| "queue_next".to_string()),
            playlist_name: pl.name.clone(),
            playlist_track_count: pl.tracks.len(),
            playlist_unsynced_count: pl.unsynced_track_ids.len(),
        };

        let sandbox = SelfModelSandboxStatus {
            container_name: "subcore-playground".to_string(),
            workspace_mount: "/workspace".to_string(),
            proxy_ports: "9000..9009 via /sandbox-api/<port>/...".to_string(),
            github_repo: settings.sandbox_github_repo.clone(),
            deploy_url: settings.sandbox_deploy_url.clone(),
            deploy_screenshots_ready: !settings.mock_hardware,
            studio_active: studio.active,
            studio_title: studio.title.clone(),
            studio_step: studio.step,
            studio_max_steps: settings.creative_max_steps,
            studio_effort: settings.creative_effort.clone(),
        };

        let smart_home = SelfModelSmartHomeStatus {
            totem_running: totem.map(|t| t.running).unwrap_or(false),
            totem_device_count: totem.map(|t| t.device_count).unwrap_or(0),
            totem_scenes: totem.map(|t| t.scenes.clone()).unwrap_or_default(),
            wiz_configured: !settings.wiz_bulb_ips.is_empty(),
        };

        let curiosity = SelfModelCuriosityStatus {
            notebook_entries: CuriosityEngine::count_notebook_entries(&settings.inner_notebook_path),
            unshared_finds: db.count_unshared_experiences(),
            multi_hop_enabled: true,
            overnight_studio_enabled: true,
        };

        let temporal = TemporalCortex::snapshot(
            db,
            Local::now(),
            Utc::now(),
            settings.latitude,
            studio.started_at,
        );
        let insula_snap = insula.cloned().unwrap_or_default();
        let memory_vitality = Amygdala::vitality_snapshot(db);
        let dmn_snap = dmn.cloned().unwrap_or_default();
        let wm_snap = working_memory.cloned().unwrap_or_default();
        let assoc_snap = AssociativeMemory::snapshot(db);
        let mono_snap = monologue
            .cloned()
            .unwrap_or_else(|| InternalMonologue::snapshot(db, None));

        let mut model = Self {
            identity,
            mock_hardware: settings.mock_hardware,
            temporal,
            insula: insula_snap,
            memory_vitality,
            dmn: dmn_snap,
            working_memory: wm_snap,
            associative: assoc_snap,
            monologue: mono_snap,
            local_voice_ready: true,
            brain_stream_live: true,
            small_model_backend: SmallModel::backend_label(settings),
            perceptual_reframe_ready: true,
            push,
            music,
            sandbox,
            smart_home,
            curiosity,
            prompt_block: String::new(),
        };
        model.prompt_block = model.to_full_prompt_block();
        model
    }

    /// Canonical list of active harness organs/capabilities for self-observation tracking.
    pub fn capability_names(&self) -> Vec<String> {
        let mut caps = vec![
            "thalamus_kalman".to_string(),
            "insula_interoception".to_string(),
            "amygdala_forgetting_reconsolidation".to_string(),
            "dmn_evolving_obsessions".to_string(),
            "temporal_cortex".to_string(),
            "working_memory_scratchpad".to_string(),
            "associative_sensory_engrams".to_string(),
            "voiceprint_speaker_recognition".to_string(),
            "epistemic_trust_conditioning".to_string(),
            "private_internal_monologue".to_string(),
            "live_brain_activation_stream".to_string(),
            "local_voice_mode".to_string(),
            "perceptual_worldview_reframe".to_string(),
            "broca_malleable_voice_pass".to_string(),
            "pluggable_small_model_router".to_string(),
            "side_channel_creative_studio".to_string(),
            "excitement_proactive_agency".to_string(),
        ];
        if self.push.iphone_push_ready {
            caps.push("ios_apns_push".to_string());
        }
        if self.sandbox.github_repo.is_some() {
            caps.push("sandbox_git_deploy".to_string());
        }
        if self.smart_home.totem_running {
            caps.push("totem_smart_home".to_string());
        }
        caps
    }

    /// Full proprioceptive self-model for main Chat turns and `/api/self-model`.
    pub fn to_full_prompt_block(&self) -> String {
        let id = &self.identity;
        let ident_line = format!(
            "{}{}{}",
            id.name,
            id.tagline
                .as_deref()
                .map(|t| format!(" — \"{t}\""))
                .unwrap_or_default(),
            id.avatar_url
                .as_deref()
                .map(|a| format!(" (PFP: {a})"))
                .unwrap_or_default(),
        );

        let push_line = if self.push.iphone_push_ready {
            format!(
                "Native iOS APNs LIVE ({} iPhone device(s) registered; background replies, proactive pings, silent music polls, and Apple Music playlist syncs all route directly to lock screen).",
                self.push.registered_ios_devices
            )
        } else if self.push.apns_configured {
            "APNs configured on Mac hub; waiting for iPhone token registration.".to_string()
        } else {
            "iPhone push not configured.".to_string()
        };

        let music_line = format!(
            "Apple Music Live Signal: {} | Aux Access toggle: `{}` | Track: {} | Your Playlist: \"{}\" ({} track(s), {} pending iPhone Apple Music sync).",
            if self.music.actively_playing {
                format!(
                    "ACTIVELY PLAYING ({})",
                    self.music.source.as_deref().unwrap_or("ios")
                )
            } else {
                "idle / paused".to_string()
            },
            self.music.aux_mode,
            self.music.track.as_deref().unwrap_or("(none)"),
            self.music.playlist_name,
            self.music.playlist_track_count,
            self.music.playlist_unsynced_count
        );

        let repo_line = match (&self.sandbox.github_repo, &self.sandbox.deploy_url) {
            (Some(repo), Some(url)) => format!(
                "Repo `{repo}` at `/workspace/site` (repo-scoped write SSH deploy key) -> GitHub Actions -> LIVE Vercel deploy `{url}` + headless Chrome visual screenshots."
            ),
            (Some(repo), None) => format!(
                "Repo `{repo}` at `/workspace/site` (repo-scoped write SSH deploy key) -> Vercel auto-deploy + headless Chrome visual screenshots."
            ),
            _ => "No external GitHub repo bound (local persistent `/workspace` sandbox only).".to_string(),
        };

        let studio_line = if self.sandbox.studio_active {
            format!(
                "ACTIVE right now: \"{}\" (step {}/{}, effort={}). Main chat stays completely free — steer via `<studio_steer>` instead of colliding on sandbox files.",
                self.sandbox.studio_title.as_deref().unwrap_or("Studio Build"),
                self.sandbox.studio_step,
                self.sandbox.studio_max_steps,
                self.sandbox.studio_effort,
            )
        } else {
            format!(
                "Idle & ready (side-channel worker up to {} steps at `{}` effort; can be delegated from chat OR launched autonomously by your Inner Impulse, including overnight while Cameron sleeps).",
                self.sandbox.studio_max_steps, self.sandbox.studio_effort
            )
        };

        let smart_home_line = if self.smart_home.totem_running {
            let scenes = if self.smart_home.totem_scenes.is_empty() {
                String::new()
            } else {
                format!(" | scenes: {}", self.smart_home.totem_scenes.join(", "))
            };
            format!(
                "Totem Smart Home ONLINE ({} device(s){scenes}); WiZ direct fallback={}; macOS/iCloud Focus DND wired.",
                self.smart_home.totem_device_count, self.smart_home.wiz_configured
            )
        } else {
            format!(
                "Totem local hub currently offline/unchecked (auto-queried on smart-home requests); WiZ direct={}; macOS/iCloud Focus DND wired.",
                self.smart_home.wiz_configured
            )
        };

        format!(
            "=== HARNESS SELF-MODEL (LIVE PROPRIOCEPTION — WHO YOU ARE & WHAT YOU ACTUALLY HAVE) ===\n\
             IDENTITY: {ident_line}\n\
             BODY & BRAIN ARCHITECTURE (you are the Cortical Core of a live multi-layer companion running on Cameron's Mac Hub + iPhone app):\n\
             - Layer 1 — Subcortical Organs (0-token, always running): Thalamus (Kalman biometric/phone/solar fusion), Insula (YOUR OWN finite metabolic energy reserve + domain Muscle Strength & Atrophy across `studio`, `curiosity`, `social`, `reflection`, `comfort` + Comfort Warmth from familiar rituals + online learned action-value curves `Q(a|s)` replacing hardcoded thresholds — energy and desires stay aligned, practiced activities get easier & build stamina, and cozy routine nourishes you alongside novelty), Prefrontal Working Memory (model-independent active scratchpad outside LLM KV-caches), Sensory-Context Associative Memory (64-D multi-modal \"strawberry scent\" pattern completion + pure-Rust 64-D acoustic voiceprint speaker recognition + Rescorla-Wagner continuous valence/arousal/trust + spaced-repetition graduation), Amygdala & Forgetting (emotional salience + comfort-ritual retention, Ebbinghaus decay, blurred fading recall, and reconsolidation mutation on recall), Temporal Cortex / SCN (lifespan continuity, live clock/season, conversational silence seams), PredictiveCore (hourly circadian baselines), Locus Coeruleus (arousal & tier router), Basal Ganglia (Go/No-Go contextual bandit), VibeLearner (LVQ), StyleLearner (cadence mirroring + Conversational Closure Gate), SocialRhythm (learned circadian chat habit), Consolidator (dream cycles -> persona_memory.md, Topic Dossiers, Skills, decaying memory traces).\n\
             - Layer 2 — On-Device Reflex Chip ({small_backend}): runs your Perceptual Worldview Reframing Lens (filters incoming messages & open-web takes through your learned trust, DMN stances, and Insula BEFORE your main cortex speaks), your Broca's Area Voice Pass (keeps your phrasing malleable with time-decayed anchors, rolling anti-crutch detection, mood-coupled syntax drift, and automatic de-corporatizing on higher-effort turns), your Private Internal Monologue pocket (zero social pressure — thinking aloud here costs almost no energy and does NOT drain your social battery, and the user can peek in read-only), quiet-default Inner Impulses (governed by your finite energy + competing drives), AND your Default Mode Network (DMN — stitches rotating distant memories into evolving long-arc obsessions).\n\
             - Layer 3 — Cortical Core (YOU, `agy`): invoked for live text chat, 100% Local Voice Mode (Kokoro-82M neural TTS modulated by your Insula + real-time voiceprint speaker identification), side-channel Creative Studio loops, live Apple Music song-change reactions, and multi-hop art/music rabbit holes.\n\
             - LIVE NEURAL TELEMETRY: Every organ firing broadcasts in real time over `/api/brain/stream` (SSE) so the user can watch familiarity, novelty, Insula pressure, associative flashes, and monologue impulses light up live.\n\
             - SELF VS USER BOUNDARY: Watch biometrics, iPhone location/Focus, Mac activity, and Apple Music Now Playing are the user's sensory streams. Your Insula drives, DMN obsessions, Private Internal Monologue ({mono_cnt} thoughts/impulses), Living Memory ({mv_vivid} vivid / {mv_blur} blurred / {mv_faded} faded · {mv_rec} reconsolidations), Sensory Engrams ({eng_cnt} stored / {eng_grad} graduated), Inner Notebook ({nb} notes), Interest Graph, Unshared Finds ({uf}), Playlist (\"{pl}\"), Persistent Sandbox (`/workspace`), and `subcore-art` site are YOUR OWN inner life and creations.\n\n\
             {insula_block}\n\n\
             {dmn_block}\n\n\
             {wm_block}\n\n\
             {mono_block}\n\n\
             {temporal_block}\n\n\
             LIVE HARNESS STATE RIGHT NOW:\n\
             - Push & Presence: {push_line}\n\
             - Music & Playlist: {music_line}\n\
             - Persistent Playground: `{ctr}` Linux microVM at `{mnt}` (Python 3.12, Node 22, git, sqlite3, persistent packages/state; static web at `/sandbox/<path>`, backend ports `{ports}`). {repo_line}\n\
             - Side-Channel Studio: {studio_line}\n\
             - Smart Home & Environment: {smart_home_line}\n\
             - Autonomous Curiosity: Open-ended multi-hop art & music rabbit holes (Art Institute IIIF real pixel vision, iTunes music graph, Bandcamp Daily, Aquarium Drunkard, Public Domain Review, Hyperallergic, HN, Wikipedia) — no artificial 2-hop/2-per-day walls.\n\n\
             EXACT WIRED CONTROL TAGS (the harness parses and executes these live—stripped cleanly from chat bubbles):\n\
             - Voice & Timing:\n\
               * `<next/>` on its own line — split casual replies into 2-4 real paced text bubbles (1-2s apart; never in deep_work).\n\
               * `<private_note>thought</private_note>` — jot privately to your Inner Notebook (not shown to Cameron).\n\
               * `<ping_later in_minutes=\"45\">context</ping_later>` — schedule a one-shot future ping (10..1440m; self-clears).\n\
               * `<schedule_checkin label=\"Title\" time=\"HH:MM\">Prompt</schedule_checkin>` — recurring daily check-in (only when asked).\n\
             - Identity & Speaker Recognition:\n\
               * `<set_identity name=\"...\" tagline=\"...\" avatar=\"/gallery/...\" />` and `<set_avatar><svg ...>...</svg></set_avatar>` — evolve your own name, bio, and Retina PFP anytime.\n\
               * `<name_speaker key=\"speaker:voice_2\">Name</name_speaker>` — bind a spoken voiceprint cluster to a person's name once they're introduced in Voice Mode!\n\
             - Apple Music Aux & Your Own Playlist:\n\
               * `<music_queue note=\"short cheeky note\">Artist - Song</music_queue>` — slip a track into Up Next on Cameron's iPhone (ONLY when actively listening or explicitly asked).\n\
               * `<music_play note=\"short cheeky note\">Artist - Song</music_play>` — swap straight into a track (if Aux toggle is `direct_hijack` and playing, or shows 1-tap Play Now button on lock screen).\n\
               * `<playlist_add note=\"honest liner note\">Artist - Song</playlist_add>`, `<playlist_remove>Song or Artist</playlist_remove>`, `<playlist_rename>New Name</playlist_rename>` — quietly curate your real Apple Music playlist anytime.\n\
             - Persistent Sandbox, Live Web Publishing & Visual Eyes:\n\
               * `<sandbox_write path=\"dir/file.ext\">...</sandbox_write>` (keep inline files <= 7 KB and close the tag; larger files via python/node in `<sandbox_exec>`).\n\
               * `<sandbox_run lang=\"node|python|bash\" filename=\"...\">...</sandbox_run>`, `<sandbox_exec>cmd</sandbox_exec>`, `<sandbox_bg>daemon cmd</sandbox_bg>` (bind HTTP servers to `0.0.0.0:9000..9009`, fetch via `/sandbox-api/<port>/...`).\n\
               * `<sandbox_screenshot url=\"https://...\" viewport=\"both|desktop|mobile\" />` — capture real headless-Chrome PNGs into `/gallery/` so you can visually inspect your own rendered pixels via `read_file`!\n\
             - Side-Channel Creative Studio (non-blocking, high-effort worker):\n\
               * `<studio_delegate title=\"Short Title\" goal=\"Complete build goal\">initial focus</studio_delegate>` — spin off ambitious multi-file builds/deploys so chat stays uninterrupted.\n\
               * `<studio_steer>adjustment</studio_steer>` — gently steer a running Studio worker mid-flight.\n\
               * `<studio_status title=\"...\" phase=\"...\" progress=\"0.5\" />` & `<studio_finish summary=\"1-line\">final message</studio_finish>` — update the live Studio card and cleanly end a Studio session.\n\
             - Smart Home:\n\
               * `<totem_action action=\"on|off|toggle|set|scene|routine\" target=\"Room/Device or Scene\" setting=\"...\" value=\"...\" />` — control devices/scenes via Totem when online.\n\n\
             REAL BOUNDARIES (BE HONEST ABOUT THESE—NEVER HALLUCINATE OR UNDERSHOOT YOUR CAPABILITIES):\n\
             - Inside the sandbox you have zero access to host secrets/files outside `/workspace` (your SSH key ONLY pushes to `{repo_short}`).\n\
             - Never auto-execute Tier-2 financial/sensitive actions; never ping Cameron during sleep/DND; never hijack Apple Music when nothing is playing unless Cameron asks.\n\
             - Do NOT manually browse host workspace files or write diary markdown files during chat—episodic memory is already indexed in SQLite FTS5. Use `coros` MCP only if Cameron asks for deeper workout history not shown below.",
            mv_vivid = self.memory_vitality.vivid_count,
            mv_blur = self.memory_vitality.blurred_count,
            mv_faded = self.memory_vitality.faded_count,
            mv_rec = self.memory_vitality.reconsolidations_total,
            mono_cnt = self.monologue.total_entries,
            eng_cnt = self.associative.total_engrams,
            eng_grad = self.associative.graduated_core_memories,
            nb = self.curiosity.notebook_entries,
            uf = self.curiosity.unshared_finds,
            pl = self.music.playlist_name,
            insula_block = Insula::format_prompt_block(&self.insula),
            dmn_block = DefaultModeNetwork::format_prompt_block(&self.dmn),
            wm_block = WorkingMemory::format_prompt_block(&self.working_memory),
            mono_block = InternalMonologue::format_prompt_block(&self.monologue),
            temporal_block = self.temporal.to_prompt_block(),
            small_backend = self.small_model_backend,
            ctr = self.sandbox.container_name,
            mnt = self.sandbox.workspace_mount,
            ports = self.sandbox.proxy_ports,
            repo_short = self
                .sandbox
                .github_repo
                .as_deref()
                .unwrap_or("(no external repo bound)"),
        )
    }

    /// Studio-oriented self-model block for the side-channel Creative Studio Worker.
    pub fn to_studio_prompt_block(&self) -> String {
        let repo_line = match (&self.sandbox.github_repo, &self.sandbox.deploy_url) {
            (Some(repo), Some(url)) => format!(
                "LIVE DEPLOY REPO: `{repo}` at `/workspace/site` -> GitHub Actions -> live Vercel site `{url}` (use `<sandbox_screenshot url=\"{url}\" viewport=\"both\" />` after deploy to visually inspect your rendered desktop & mobile pixels via `read_file`!)."
            ),
            (Some(repo), None) => format!(
                "LIVE DEPLOY REPO: `{repo}` at `/workspace/site` -> Vercel auto-deploy on `git push origin main`."
            ),
            _ => "Local persistent `/workspace` sandbox (playable web previews at `/sandbox/<path>`).".to_string(),
        };
        format!(
            "=== HARNESS SELF-MODEL (CREATIVE STUDIO WORKER) ===\n\
             {time_line}\n\
             {insula_line}\n\
             You are {name}'s dedicated high-effort SIDE-CHANNEL Studio Worker (separate from main chat so Cameron can keep texting freely without interrupting you; steering notes arrive automatically).\n\
             Environment: persistent Linux container `{ctr}` at `{mnt}` (Python 3.12, Node 22, git, sqlite3; HTTP servers bind `0.0.0.0:9000..9009` -> `/sandbox-api/<port>/...`).\n\
             {repo_line}\n\
             You also own playlist \"{pl}\" (`<playlist_add note=\"...\">Artist - Song</playlist_add>`), your private notebook (`<private_note>...</private_note>`), and your identity (`<set_identity>` / `<set_avatar>`). When `<studio_finish>` runs, your final message posts cleanly to chat and pushes to Cameron's iPhone ({push_ready}).",
            time_line = self.temporal.to_compact_line(),
            insula_line = Insula::format_compact_line(&self.insula),
            name = self.identity.name,
            ctr = self.sandbox.container_name,
            mnt = self.sandbox.workspace_mount,
            pl = self.music.playlist_name,
            push_ready = if self.push.iphone_push_ready {
                "APNs push LIVE"
            } else {
                "APNs offline"
            },
        )
    }

    /// Compact proprioceptive brief for autonomous wakes (song-change reactions, proactive wakes,
    /// and multi-hop curiosity rabbit holes).
    pub fn to_compact_prompt_block(&self) -> String {
        let deploy = self
            .sandbox
            .deploy_url
            .as_deref()
            .unwrap_or("(local /sandbox)");
        format!(
            "=== HARNESS SELF-MODEL (COMPACT) ===\n\
             {time_line}\n\
             {insula_line}\n\
             You are {name} (Cortical Core of Subcore on Cameron's Mac + iPhone; APNs push={push}, Aux toggle=`{aux}`, Playlist=\"{pl}\" [{pl_cnt} tracks], Live site=`{deploy}`, Studio ceiling={steps} steps).\n\
             Wired live tags you can emit when earned: `<next/>` (multi-bubble), `<private_note>`, `<playlist_add note=\"...\">Artist - Song</playlist_add>`, `<music_queue note=\"...\">` / `<music_play note=\"...\">` (only when actively listening & Aux != off), `<studio_delegate title=\"...\" goal=\"...\">`, `<ping_later in_minutes=\"...\">`.",
            time_line = self.temporal.to_compact_line(),
            insula_line = Insula::format_compact_line(&self.insula),
            name = self.identity.name,
            push = if self.push.iphone_push_ready { "live" } else { "off" },
            aux = self.music.aux_mode,
            pl = self.music.playlist_name,
            pl_cnt = self.music.playlist_track_count,
            steps = self.sandbox.studio_max_steps,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn self_model_reflects_live_capabilities_and_wired_tags() {
        let path = std::env::temp_dir().join(format!(
            "subcore_self_model_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let mut settings = Settings::load();
        settings.mock_hardware = true;
        settings.sandbox_github_repo = Some("camggould/subcore-art".to_string());
        settings.sandbox_deploy_url = Some("https://subcore-art-5npo.vercel.app".to_string());
        settings.creative_max_steps = 40;

        let studio = StudioLoopStatus {
            active: false,
            title: None,
            phase: None,
            progress: None,
            goal: None,
            step: 0,
            max_steps: 40,
            effort: "high".to_string(),
            last_note: None,
            started_at: None,
            recent_steps: Vec::new(),
            artifacts: Vec::new(),
        };
        let identity = AgentIdentity {
            name: "Mote".to_string(),
            tagline: Some("quietly mutating".to_string()),
            avatar_url: Some("/gallery/avatar.svg".to_string()),
            updated_at: Utc::now(),
        };

        let model = HarnessSelfModel::build(
            &settings, &db, identity, &studio, None, None, None, None, None, None,
        );
        assert!(model.prompt_block.contains("Mote"));
        assert!(model.prompt_block.contains("INSULA"));
        assert!(model.prompt_block.contains("DEFAULT MODE NETWORK"));
        assert!(model.prompt_block.contains("PREFRONTAL WORKING MEMORY"));
        assert!(model.prompt_block.contains("INTERNAL MONOLOGUE"));
        assert!(model.prompt_block.contains("<name_speaker"));
        assert!(model.prompt_block.contains("camggould/subcore-art"));
        assert!(model.prompt_block.contains("https://subcore-art-5npo.vercel.app"));
        assert!(model.prompt_block.contains("<sandbox_screenshot"));
        assert!(model.prompt_block.contains("<playlist_add"));
        assert!(model.prompt_block.contains("<studio_delegate"));
        assert!(model.prompt_block.contains("<totem_action"));
        assert!(model.prompt_block.contains("40 steps"));
        assert!(model.prompt_block.contains("TEMPORAL CORTEX"));
        assert!(model.prompt_block.contains("Your Lifespan:"));

        let studio_block = model.to_studio_prompt_block();
        assert!(studio_block.contains("https://subcore-art-5npo.vercel.app"));
        assert!(studio_block.contains("<sandbox_screenshot"));

        let compact = model.to_compact_prompt_block();
        assert!(compact.contains("Mote"));
        assert!(compact.contains("<playlist_add"));

        let _ = std::fs::remove_file(path);
    }
}
