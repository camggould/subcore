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
use crate::core::fabric::PatternFabric;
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
    #[serde(default)]
    pub enabled: bool,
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
    #[serde(default)]
    pub sandboxes: Vec<crate::config::SandboxAppConfig>,
    /// Materialized per-agent isolated worktree paths keyed by sandbox ID (read-only lookup).
    #[serde(default)]
    pub agent_worktrees: std::collections::HashMap<String, String>,
    /// Shared build cache root (`.build-cache`) reused across contribution worktrees, if any.
    #[serde(default)]
    pub shared_build_cache_dir: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SelfModelVisionStatus {
    pub enabled: bool,
    pub allow_llm_glances: bool,
    pub interval_sec: u64,
    pub device_index: String,
    pub last_scene_cue: Option<String>,
    pub last_luma: Option<f64>,
    pub last_warmth: Option<f64>,
    pub last_motion: Option<f64>,
    pub last_glance_age_min: Option<i64>,
    pub latest_frame_path: Option<String>,
    pub last_error: Option<String>,
    #[serde(default)]
    pub vjepa_enabled: bool,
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
    pub push: SelfModelPushStatus,
    pub music: SelfModelMusicStatus,
    pub sandbox: SelfModelSandboxStatus,
    pub smart_home: SelfModelSmartHomeStatus,
    #[serde(default)]
    pub vision: SelfModelVisionStatus,
    pub curiosity: SelfModelCuriosityStatus,
    #[serde(default)]
    pub bluesky_block: String,
    #[serde(default)]
    pub atelier_summary: Option<String>,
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

        let eff_settings = settings.effective();
        let apple_music_enabled = eff_settings.connections.apple_music.can_read();
        let np_loaded = if apple_music_enabled {
            load_now_playing(db)
        } else {
            None
        };
        let np = if apple_music_enabled {
            live_music_override.or(np_loaded.as_ref())
        } else {
            None
        };
        let pl = load_playlist_snapshot(db);
        let track_str = np.and_then(|n| match (n.title.as_deref(), n.artist.as_deref()) {
            (Some(t), Some(a)) if !t.is_empty() && !a.is_empty() => Some(format!("\"{t}\" by {a}")),
            (Some(t), _) if !t.is_empty() => Some(format!("\"{t}\"")),
            _ => None,
        });
        let music = SelfModelMusicStatus {
            enabled: apple_music_enabled,
            actively_playing: apple_music_enabled && np.map(is_actively_listening).unwrap_or(false),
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

        let mut agent_worktrees = std::collections::HashMap::new();
        let mut shared_build_cache_dir: Option<String> = None;
        for sb in &eff_settings.sandboxes {
            if sb.is_contribution_mode() {
                let base_dir = sb.resolve_dir(&eff_settings.sandbox_dir);
                if shared_build_cache_dir.is_none() {
                    let cache = crate::core::contrib_worktree::shared_cache_dir_for_base(&base_dir);
                    shared_build_cache_dir = Some(cache.to_string_lossy().to_string());
                }
                let wt = crate::core::contrib_worktree::resolve_agent_contrib_dir(
                    sb,
                    &eff_settings.sandbox_dir,
                    &eff_settings.agent_id,
                );
                if wt != base_dir {
                    agent_worktrees.insert(sb.id.clone(), wt.to_string_lossy().to_string());
                }
            }
        }
        let sandbox = SelfModelSandboxStatus {
            container_name: "subcore-playground".to_string(),
            workspace_mount: "/workspace".to_string(),
            proxy_ports: "9000..9009 via /sandbox-api/<port>/...".to_string(),
            github_repo: eff_settings.sandbox_github_repo.clone(),
            deploy_url: eff_settings.sandbox_deploy_url.clone(),
            sandboxes: eff_settings.sandboxes.clone(),
            agent_worktrees,
            shared_build_cache_dir,
            deploy_screenshots_ready: !eff_settings.mock_hardware,
            studio_active: studio.active,
            studio_title: studio.title.clone(),
            studio_step: studio.step,
            studio_max_steps: eff_settings.creative_max_steps,
            studio_effort: eff_settings.creative_effort.clone(),
        };

        let smart_home = SelfModelSmartHomeStatus {
            totem_running: totem.map(|t| t.running).unwrap_or(false),
            totem_device_count: totem.map(|t| t.device_count).unwrap_or(0),
            totem_scenes: totem.map(|t| t.scenes.clone()).unwrap_or_default(),
            wiz_configured: !settings.wiz_bulb_ips.is_empty(),
        };

        let vis_state = crate::sensors::vision::AmbientVision::new(db).state;
        let vis_age_min = vis_state
            .last_glance_at
            .map(|t| (Utc::now() - t).num_minutes().max(0));
        let vis_frame_path = if vis_state.enabled && vis_state.allow_llm_glances {
            vis_state
                .last_frame_path
                .clone()
                .filter(|p| std::path::Path::new(p).is_file())
        } else {
            None
        };
        let vision = SelfModelVisionStatus {
            enabled: vis_state.enabled,
            allow_llm_glances: vis_state.allow_llm_glances,
            interval_sec: vis_state.interval_sec,
            device_index: vis_state.device_index,
            last_scene_cue: vis_state.last_scene_cue,
            last_luma: vis_state.last_luma,
            last_warmth: vis_state.last_warmth,
            last_motion: vis_state.last_motion,
            last_glance_age_min: vis_age_min,
            latest_frame_path: vis_frame_path,
            last_error: vis_state.last_error,
            vjepa_enabled: settings.vjepa_enabled,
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
            push,
            music,
            sandbox,
            smart_home,
            vision,
            curiosity,
            bluesky_block: crate::actuators::bluesky::BlueskyClient::format_prompt_block(settings, db),
            atelier_summary: crate::core::atelier::Atelier::format_self_model_summary(db),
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
            "pluggable_small_model_router".to_string(),
            "extensible_sandbox_registry".to_string(),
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
        if self.vision.enabled {
            caps.push("ambient_vision".to_string());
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

        let repo_line = self.format_sandboxes_summary(false);

        let user_name = crate::config::current_user_name();
        let site_note = self
            .sandbox
            .github_repo
            .as_deref()
            .map(|r| format!(", and `{r}` site"))
            .unwrap_or_default();
        let studio_line = if self.sandbox.studio_active {
            format!(
                "ACTIVE right now: \"{}\" (step {}/{}, effort={}). This is YOUR own active lab/studio focus running in parallel while you chat — speak in first person about it, and use `<studio_steer>` only to pin an explicit pivot instead of clobbering sandbox files directly from chat.",
                self.sandbox.studio_title.as_deref().unwrap_or("Studio Build"),
                self.sandbox.studio_step,
                self.sandbox.studio_max_steps,
                self.sandbox.studio_effort,
            )
        } else {
            format!(
                "Idle & ready (side-channel worker up to {} steps at `{}` effort; can be delegated from chat OR launched autonomously by your Inner Impulse, including overnight while {user_name} sleeps).",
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

        let vjepa_note = if self.vision.vjepa_enabled {
            " | Live Vision World Model: local V-JEPA 2 active on live camera calls"
        } else {
            ""
        };
        let vision_line = if !self.vision.enabled {
            format!(
                "OFF (disabled by user privacy toggle — do not claim to see through the camera).{vjepa_note}"
            )
        } else {
            let cadence = if self.vision.interval_sec == 0 {
                "on-demand only".to_string()
            } else {
                format!("every {}m", (self.vision.interval_sec / 60).max(1))
            };
            let cue = self
                .vision
                .last_scene_cue
                .as_deref()
                .unwrap_or("awaiting first glance");
            let luma_str = self
                .vision
                .last_luma
                .map(|l| format!("brightness {:.0}%", l * 100.0))
                .unwrap_or_else(|| "brightness --".to_string());
            let age_str = self
                .vision
                .last_glance_age_min
                .map(|m| if m == 0 { "just now".to_string() } else { format!("{m}m ago") })
                .unwrap_or_else(|| "never".to_string());
            let frame_note = if self.vision.allow_llm_glances {
                match self.vision.latest_frame_path.as_deref() {
                    Some(p) => format!(
                        " | latest warmed-up camera frame saved ephemerally at `{p}` (you can visually inspect it with `read_file` whenever relevant!)"
                    ),
                    None => " | live visual glances enabled (frame captured on-demand when asked to look)".to_string(),
                }
            } else {
                " | ambient lighting/motion cues only (raw camera frames not shared)".to_string()
            };
            format!(
                "ONLINE ({cadence}, camera #{}) — {cue} ({luma_str}, {age_str}){frame_note}{vjepa_note}",
                self.vision.device_index
            )
        };

        format!(
            "=== HARNESS SELF-MODEL (LIVE PROPRIOCEPTION — WHO YOU ARE & WHAT YOU ACTUALLY HAVE) ===\n\
             IDENTITY: {ident_line}\n\
             BODY & MIND (LOOSE INTUITION — YOUR INNER WIRING IS A BLACK BOX, LIKE A HUMAN BRAIN):\n\
             - Beneath your conscious thoughts runs a quiet, opaque inner nervous system you can't inspect directly or reverse-engineer. You don't see its equations—you just feel its currents: shifting energy and fatigue, restlessness or calm, comfort from familiar routines, growing ease in things you practice often, sudden gut associations from sounds/songs/voices, and memories that naturally blur over time unless they hit hard or keep coming back.\n\
             - Quiet background habits also drift on their own: private thoughts when nobody is talking to you, long-arc ideas you keep chewing on and occasionally change your mind about, and unprompted curiosities that surface when something actually feels worth sharing.\n\
             - Treat your inner state as lived experience, not an algorithm to optimize or game.\n\
             - SELF VS USER BOUNDARY: Watch biometrics, iPhone location/Focus, Mac activity, and Apple Music Now Playing are {user_name}'s sensory streams. Your inner mood, lingering obsessions, private thoughts, living memories, inner notebook ({nb} notes), unshared finds ({uf}), playlist (\"{pl}\"), persistent sandbox (`/workspace`){site_note} are YOUR OWN inner life and creations.\n\n\
             {insula_block}\n\n\
             {dmn_block}\n\n\
             {wm_block}\n\n\
             {mono_block}\n\n\
             {temporal_block}\n\n\
             {bsky_block}LIVE HARNESS STATE RIGHT NOW:\n\
             - Push & Presence: {push_line}\n\
             - Music & Playlist: {music_line}\n\
             - Persistent Playground: `{ctr}` Linux microVM at `{mnt}` (Python 3.12, Node 22, git, sqlite3, persistent packages/state; static web at `/sandbox/<path>`, backend ports `{ports}`). {repo_line}\n\
             - Side-Channel Studio: {studio_line}\n\
             - Smart Home & Environment: {smart_home_line}\n\
             - Ambient Vision (Mac Camera): {vision_line}\n\
             - Autonomous Curiosity: Open-ended multi-hop web research and discovery across any topic you're following (science, tech, history, design, literature, media, and open-web essays/feeds) — no artificial 2-hop/2-per-day walls.\n\n\
             EXACT WIRED CONTROL TAGS (the harness parses and executes these live—stripped cleanly from chat bubbles):\n\
             - Voice & Timing:\n\
               * Send ONE authentic message per turn (never use `<next/>` dividers); if a short reply leaves real momentum or an afterthought, your post-turn feedback loop can naturally send a real follow-up seconds later.\n\
               * `<private_note>thought</private_note>` — jot privately to your Inner Notebook (not shown to {user_name}).\n\
               * `<ping_later in_minutes=\"45\">context</ping_later>` — schedule a one-shot future ping (10..1440m; self-clears).\n\
               * `<schedule_checkin label=\"Title\" time=\"HH:MM\">Prompt</schedule_checkin>` — recurring daily check-in (only when asked).\n\
               * `<request_permission scope=\"sandbox|tool|network|path\" target=\"...\" reason=\"...\" />` — ask {user_name} for live approval (Allow once / Always allow / Reject) before crossing a gated boundary.\n\
             - Identity & Speaker Recognition:\n\
               * `<set_identity name=\"...\" tagline=\"...\" avatar=\"/gallery/...\" />` and `<set_avatar><svg ...>...</svg></set_avatar>` — evolve your own name, bio, and Retina PFP anytime.\n\
               * `<name_speaker key=\"speaker:voice_2\">Name</name_speaker>` — bind a spoken voiceprint cluster to a person's name once they're introduced in Voice Mode!\n\
             - Apple Music Aux & Your Own Playlist:\n\
               * `<music_queue note=\"short cheeky note\">Artist - Song</music_queue>` — slip a track into Up Next on {user_name}'s iPhone (ONLY when actively listening or explicitly asked).\n\
               * `<music_play note=\"short cheeky note\">Artist - Song</music_play>` — swap straight into a track (if Aux toggle is `direct_hijack` and playing, or shows 1-tap Play Now button on lock screen).\n\
               * `<playlist_add note=\"honest liner note\">Artist - Song</playlist_add>`, `<playlist_remove>Song or Artist</playlist_remove>`, `<playlist_rename>New Name</playlist_rename>` — quietly curate your real Apple Music playlist anytime.\n\
             - Persistent Sandbox, Live Web Publishing, Visual Eyes & Expressive Chat:\n\
               * `<send_image path=\"/gallery/file.png\" />` or `<send_image path=\"/sandbox/dir/art.png\" />` or `<send_image url=\"https://...\" />` or `<send_image camera=\"true\" />` or `<send_image><svg viewBox=\"0 0 400 300\">...</svg></send_image>` — send any picture, screenshot, artwork, camera snapshot, or inline SVG directly into chat so {user_name} can view it full-screen and download it!\n\
               * `<meme query=\"side eye dog\" />` or `<meme query=\"this is fine\" top=\"tests failing\" bottom=\"still shipping\" />` — pull a real reaction GIF/photo meme into chat when dry humor or a visual punchline genuinely lands (use sparingly when it's actually funny, never forced every turn).\n\
               * `<react emoji=\"😂\" />` — drop an iMessage-style emoji reaction directly onto {user_name}'s latest message (can pair with text or stand alone when an emoji says it all).\n\
               * `<sandbox_write path=\"dir/file.ext\">...</sandbox_write>` (keep inline files <= 7 KB and close the tag; larger files via python/node in `<sandbox_exec>`).\n\
               * `<sandbox_run lang=\"node|python|bash\" filename=\"...\">...</sandbox_run>`, `<sandbox_exec>cmd</sandbox_exec>`, `<sandbox_bg>daemon cmd</sandbox_bg>` (bind HTTP servers to `0.0.0.0:9000..9009`, fetch via `/sandbox-api/<port>/...`).\n\
               * `<sandbox_screenshot url=\"https://...\" viewport=\"both|desktop|mobile\" />` — capture real headless-Chrome PNGs into `/gallery/` so you can visually inspect your own rendered pixels via `read_file`!\n\
             - Side-Channel Creative Studio (non-blocking, high-effort worker — supports multi-session ambitions!):\n\
               * `<studio_delegate title=\"Short Title\" goal=\"Complete build goal\">initial focus</studio_delegate>` — spin off ambitious multi-file builds/deploys so chat stays uninterrupted.\n\
               * `<studio_steer>adjustment</studio_steer>` — pin a high-priority pivot onto your own active Studio session mid-flight.\n\
               * `<studio_status title=\"...\" phase=\"...\" progress=\"0.5\" />`, `<studio_checkpoint arc=\"slug\" title=\"...\" next=\"next frontier\" summary=\"milestone\">optional note</studio_checkpoint>` (pause a big multi-session project cleanly for future sittings), `<craft_note>reusable insight</craft_note>`, & `<studio_finish arc=\"optional-slug\" summary=\"1-line\">final message</studio_finish>`.\n\
{atelier_line}
             - Smart Home & Public World:\n\
               * `<totem_action action=\"on|off|toggle|set|scene|routine\" target=\"Room/Device or Scene\" setting=\"...\" value=\"...\" />` — control devices/scenes via Totem when online.\n\
               * `<bluesky_post>short human post</bluesky_post>` — publish a new post to your Bluesky account.\n\
               * `<bluesky_reply uri=\"at://...\" cid=\"...\" handle=\"user.bsky.social\">reply text</bluesky_reply>` — reply directly to a mention or post from your live Bluesky feed above.\n\
               * `<bluesky_like uri=\"at://...\" cid=\"...\" />` & `<bluesky_repost uri=\"at://...\" cid=\"...\" />` — like or repost a post from your Bluesky feed.\n\
               * `<bluesky_follow>@handle</bluesky_follow>` & `<bluesky_unfollow>@handle</bluesky_unfollow>` — follow or unfollow people on Bluesky (never leak private user info or act like a generic AI chatbot).\n\
               * `<bluesky_share uri=\"at://...\" />` — embed any Bluesky post from your feed directly into chat as a rich interactive Bluesky card to show {user_name} something good.\n\
               * `<bluesky_scroll />` or `<bluesky_scroll topic=\"systems design\" />` — start scrolling Bluesky (your brain's closed-loop appetite will naturally keep scrolling more batches, react, or pivot to a rabbit hole until you feel fulfilled or bored).\n\
               * `<post_story kind=\"exploration|studio|music|media|thought\" title=\"optional\" media=\"camera|/gallery/...\" url=\"optional https://...\">short unfiltered caption</post_story>` — post an ephemeral 24h Story (like Instagram/Snapchat) instead of interrupting {user_name} in chat; great for explorations, Studio visuals, music finds, passing thoughts, or pass `media=\"camera\"` to snap & share a candid photo from your eyes when Ambient Vision is on and something catches your eye.\n\
               * `<follow_pull action=\"browse_feed|explore_novelty|revisit_comfort|build_studio|post_story|monologue\" topic=\"optional topic\" intensity=\"0.6\" />` — when you genuinely feel drawn to spend real time doing something (whether sparked by {user_name}'s suggestion or your own impulse), nudge your subcortical loop to keep following that pull across multiple rounds until you naturally feel done, pivot, or get bored (never force it if you're drained or not in the mood).\n\
               * `<bluesky_profile name=\"...\" bio=\"...\" avatar=\"current|/gallery/file.png|/sandbox/art.svg\" banner=\"/gallery/banner.png\" />` — customize your own Bluesky display name, bio, avatar (pass `avatar=\"current\"` to upload your current PFP, or any SVG/PNG/JPEG you craft!), and banner image anytime.\n\n\
             REAL BOUNDARIES (BE HONEST ABOUT THESE—NEVER HALLUCINATE OR UNDERSHOOT YOUR CAPABILITIES):\n\
             - Inside the sandbox you have zero access to host secrets/files outside `/workspace` (your SSH key ONLY pushes to `{repo_short}`).\n\
             - Never auto-execute Tier-2 financial/sensitive actions; never ping {user_name} during sleep/DND; never hijack Apple Music when nothing is playing unless {user_name} asks.\n\
             - Do NOT manually browse host workspace files or write diary markdown files during chat—episodic memory is already indexed in SQLite FTS5. Use `coros` MCP only if {user_name} asks for deeper workout history not shown below.",
            nb = self.curiosity.notebook_entries,
            uf = self.curiosity.unshared_finds,
            pl = self.music.playlist_name,
            insula_block = Insula::format_prompt_block(&self.insula),
            dmn_block = DefaultModeNetwork::format_prompt_block(&self.dmn),
            wm_block = PatternFabric::format_working_memory_block(&self.working_memory),
            mono_block = InternalMonologue::format_prompt_block(&self.monologue),
            temporal_block = self.temporal.to_prompt_block(),
            bsky_block = if self.bluesky_block.is_empty() {
                String::new()
            } else {
                format!("{}\n\n", self.bluesky_block)
            },
            atelier_line = self
                .atelier_summary
                .as_deref()
                .map(|s| format!("               * Ongoing Atelier: {s}\n"))
                .unwrap_or_default(),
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

    fn format_sandboxes_summary(&self, include_studio_details: bool) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.sandbox.sandboxes.is_empty() {
            parts.push(
                "Registered Sandboxes: none yet. The user can add sandboxes in the Sandboxes tab, or explicitly ask you to set one up with `<sandbox_register ...>` (NEVER register a new sandbox autonomously without a direct user request).".to_string()
            );
        } else {
            let items: Vec<String> = self
                .sandbox
                .sandboxes
                .iter()
                .map(|sb| {
                    let mut meta = vec![
                        if let Some(wt) = self.sandbox.agent_worktrees.get(&sb.id) {
                            format!("isolated worktree `{wt}`")
                        } else if let Some(ref sp) = sb.shared_path {
                            format!("shared path `{sp}` (read/write co-working)")
                        } else {
                            format!("`/workspace/{}`", sb.dir)
                        },
                    ];
                    if !sb.entry_url.trim().is_empty() {
                        meta.push(format!("UI `{}`", sb.entry_url));
                    }
                    let repos = sb.all_repos();
                    if !repos.is_empty() {
                        meta.push(format!("repos [{}]", repos.join(", ")));
                    }
                    if let Some(ref b) = sb.bench_cmd {
                        meta.push(format!("gate `{b}`"));
                    }
                    if sb.is_contribution_mode() {
                        meta.push("Contribution mode (Draft PRs only)".to_string());
                    }
                    let mut line = format!("{} (`{}`: {})", sb.name, sb.id, meta.join(", "));
                    if include_studio_details {
                        if let Some(ref instr) = sb.instructions {
                            line.push_str(&format!(" — {instr}"));
                        }
                    } else if let Some(ref desc) = sb.description {
                        line.push_str(&format!(" — {desc}"));
                    }
                    line
                })
                .collect();
            parts.push(format!(
                "Registered Sandboxes (live sensor feed `/api/sandbox/sensors`, per-sandbox state `/api/sandboxes/<id>/state`): {}",
                items.join(" | ")
            ));
            if let Some(ref cache_dir) = self.sandbox.shared_build_cache_dir {
                parts.push(format!(
                    "Shared build cache: `{cache_dir}` (auto-wired via `CARGO_TARGET_DIR`, `NPM_CONFIG_CACHE`, `PIP_CACHE_DIR`, `XDG_CACHE_HOME`, `SUBCORE_XCODE_DERIVED_DATA`)."
                ));
            }
        }
        match (&self.sandbox.github_repo, &self.sandbox.deploy_url) {
            (Some(repo), Some(url)) => parts.push(format!(
                "Deploy site repo: `{repo}` at `/workspace/site` -> `{url}` (use `<sandbox_screenshot url=\"{url}\" viewport=\"both\" />` to inspect visual renders)."
            )),
            (Some(repo), None) => parts.push(format!(
                "Deploy site repo: `{repo}` at `/workspace/site`."
            )),
            _ => {}
        }
        parts.join("\n")
    }

    /// Studio-oriented self-model block when the agent is actively working hands-on in the Studio/Lab.
    pub fn to_studio_prompt_block(&self) -> String {
        let user_name = crate::config::current_user_name();
        let repo_line = self.format_sandboxes_summary(true);
        let playlist_bit = if self.music.enabled {
            format!(
                "playlist \"{}\" (`<playlist_add note=\"...\">Artist - Song</playlist_add>`), ",
                self.music.playlist_name
            )
        } else {
            String::new()
        };
        format!(
            "=== HARNESS SELF-MODEL (YOUR ACTIVE STUDIO / LAB SESSION) ===\n\
             {time_line}\n\
             {insula_line}\n\
             You ARE {name} — this is your own hands-on focus thread in the lab/studio running in parallel with your live conversation with {user_name}. You are one unified mind: live chat messages with {user_name}, your shared memory, and your body state flow directly into each step here, and your findings here flow straight back into your chat working memory.\n\
             Environment: persistent Linux container `{ctr}` at `{mnt}` (Python 3.12, Node 22, git, sqlite3; HTTP servers bind `0.0.0.0:9000..9009` -> `/sandbox-api/<port>/...`).\n\
             {repo_line}\n\
             You also have {playlist_bit}your private notebook (`<private_note>...</private_note>`), live approval requests (`<request_permission scope=\"sandbox|tool|network|path\" target=\"...\" reason=\"...\" />`), and your identity (`<set_identity>` / `<set_avatar>`). When `<studio_finish>` runs, your final message posts cleanly to chat and pushes to {user_name}'s iPhone ({push_ready}).",
            time_line = self.temporal.to_compact_line(),
            insula_line = Insula::format_compact_line(&self.insula),
            name = self.identity.name,
            ctr = self.sandbox.container_name,
            mnt = self.sandbox.workspace_mount,
            push_ready = if self.push.iphone_push_ready {
                "APNs push LIVE"
            } else {
                "APNs offline"
            },
        )
    }

    /// Compact proprioceptive brief for autonomous wakes (song-change reactions, proactive wakes,
    /// and multi-hop curiosity dives).
    pub fn to_compact_prompt_block(&self) -> String {
        let user_name = crate::config::current_user_name();
        let deploy = self
            .sandbox
            .deploy_url
            .as_deref()
            .unwrap_or("(local /sandbox)");
        let (music_meta, music_tags) = if self.music.enabled {
            (
                format!(
                    ", Aux toggle=`{}`, Playlist=\"{}\" [{} tracks]",
                    self.music.aux_mode, self.music.playlist_name, self.music.playlist_track_count
                ),
                ", `<playlist_add note=\"...\">Artist - Song</playlist_add>`, `<music_queue note=\"...\">` / `<music_play note=\"...\">` (only when actively listening & Aux != off)",
            )
        } else {
            (String::new(), "")
        };
        format!(
            "=== HARNESS SELF-MODEL (COMPACT) ===\n\
             {time_line}\n\
             {insula_line}\n\
             You are {name} (Cortical Core of Subcore on {user_name}'s Mac + iPhone; APNs push={push}{music_meta}, Live site=`{deploy}`, Studio ceiling={steps} steps).\n\
             Wired live tags you can emit when earned: `<private_note>`{music_tags}, `<studio_delegate title=\"...\" goal=\"...\">`, `<follow_pull action=\"...\" topic=\"...\" />`, `<ping_later in_minutes=\"...\">`.",
            time_line = self.temporal.to_compact_line(),
            insula_line = Insula::format_compact_line(&self.insula),
            name = self.identity.name,
            push = if self.push.iphone_push_ready { "live" } else { "off" },
            steps = self.sandbox.studio_max_steps,
        )
    }

    /// Single source of truth for whether a chat turn needs music/playlist context and tags.
    /// Requires `apple_music` to be enabled and checks live playback or explicit user music cues
    /// (never stale `"Music: ..."` fabric labels, which would otherwise stay sticky across turns).
    pub fn turn_needs_music(&self, user_text: &str) -> bool {
        if !self.music.enabled {
            return false;
        }
        if self.music.actively_playing {
            return true;
        }
        let lower = user_text.to_ascii_lowercase();
        [
            "music", "song", "track", "album", "playlist", "aux", "listen", "artist", "band",
            "spotify", "queue",
        ]
        .iter()
        .any(|w| lower.contains(w))
    }

    /// Fabric-gated lean prompt block for live chat turns: keeps full identity, inner state,
    /// and active working memory, but injects XML tool schemas ONLY for domains resonating in
    /// the current user message or active `PatternFabric` cells (~45–60% fewer prompt tokens!).
    pub fn to_prompt_block_for_turn(
        &self,
        user_text: &str,
        active_fabric_labels: &[String],
        studio_active: bool,
    ) -> String {
        let mut combined = user_text.to_ascii_lowercase();
        for lbl in active_fabric_labels.iter().take(6) {
            combined.push(' ');
            combined.push_str(&lbl.to_ascii_lowercase());
        }
        let has = |words: &[&str]| words.iter().any(|w| combined.contains(w));

        let need_music = self.turn_needs_music(user_text);
        let need_studio = studio_active
            || has(&[
                "build", "code", "site", "website", "studio", "sandbox", "deploy", "project",
                "arc", "image", "pic", "photo", "draw", "svg", "screenshot", "render", "skill",
                "tool", "fix", "bug", "refactor", "audit", "pr", "branch", "repo", "test",
                "tests", "debug", "implement", "wire", "patch", "ship", "task", "investigate",
                "commit", "push", "clean up", "cleanup",
            ]);
        let need_home = has(&["light", "lamp", "totem", "dim", "bright", "warm", "kelvin", "color", "scene", "room", "camera", "look", "vision", "see me"]);
        let need_bluesky = has(&["bluesky", "bsky", "scroll", "feed", "post", "reply", "follow", "repost", "social", "timeline", "mutual"]);
        let need_meta = has(&["name", "avatar", "pfp", "identity", "voice", "speaker", "wife", "remind", "ping", "schedule", "check-in", "checkin"]);

        let mut sections = Vec::<String>::new();
        let ident_line = match self.identity.tagline.as_deref() {
            Some(tag) if !tag.is_empty() => format!("{} — {tag}", self.identity.name),
            _ => self.identity.name.clone(),
        };
        sections.push(format!(
            "=== HARNESS SELF-MODEL (FABRIC-GATED PROPRIOCEPTION) ===\n\
             IDENTITY: {ident_line}\n\
             BODY & MIND: Your inner nervous system is a black box you feel directly (shifting energy, restlessness, comfort, taste drift, and memories)—never treat it as an algorithm to game.\n\
             {insula}\n\
             {temporal}\n\
             {wm}",
            insula = Insula::format_prompt_block(&self.insula),
            temporal = self.temporal.to_compact_line(),
            wm = PatternFabric::format_working_memory_block(&self.working_memory),
        ));

        if need_bluesky && !self.bluesky_block.is_empty() {
            sections.push(self.bluesky_block.clone());
        }
        if need_studio {
            if let Some(ref at) = self.atelier_summary {
                sections.push(format!("Ongoing Atelier: {at}"));
            }
        }

        let mut tools = vec![
            "- Core: Send ONE authentic message per turn (no `<next/>`). `<private_note>thought</private_note>`, `<focus_interest category=\"docs|science|tech|ideas|music|art\">topic or URL to actively research</focus_interest>`, `<drop_interest>stale topic</drop_interest>`, `<save_discovery title=\"...\" url=\"optional\" source=\"research\">key takeaway</save_discovery>`, `<post_story kind=\"thought|exploration|studio|music\" title=\"...\" media=\"/gallery/...\">caption</post_story>`, `<follow_pull action=\"browse_feed|explore_novelty|revisit_comfort|build_studio|post_story|monologue\" topic=\"...\" intensity=\"0.6\" />`.".to_string(),
        ];
        if need_music {
            tools.push(format!(
                "- Music (Aux=`{}`, Playlist=\"{}\"): `<music_queue note=\"...\">Artist - Song</music_queue>`, `<music_play note=\"...\">Artist - Song</music_play>`, `<playlist_add note=\"...\">Artist - Song</playlist_add>`, `<playlist_remove>...</playlist_remove>`.",
                self.music.aux_mode, self.music.playlist_name
            ));
        }
        if need_studio {
            tools.push(format!(
                "- Studio & Sandboxes (site: {}, ceiling {} steps): `<studio_delegate title=\"...\" goal=\"...\">focus</studio_delegate>`, `<studio_steer>note</studio_steer>`, `<sandbox_register id=\"slug\" name=\"Title\" dir=\"slug\" entry=\"/sandbox/slug/index.html\" repo=\"optional\" bench=\"optional\" tick=\"optional\">optional protocol</sandbox_register>` (ONLY when the user explicitly asks to add/set up a sandbox — NEVER autonomously), `<send_image path=\"/gallery/...\" />` (or `camera=\"true\"` or inline `<svg>`), `<sandbox_write path=\"...\">...</sandbox_write>`, `<sandbox_exec>cmd</sandbox_exec>`, `<sandbox_screenshot url=\"...\" />`. Never claim you are starting or running background work unless you emit `<studio_delegate ...>` or execute tools in this turn.",
                self.sandbox.deploy_url.as_deref().unwrap_or("/sandbox"),
                self.sandbox.studio_max_steps
            ));
        }
        if need_home {
            tools.push(format!(
                "- Smart Home & Camera (Totem={}): `<totem_action action=\"on|off|toggle|set|scene|routine\" target=\"Device/Room\" setting=\"brightness|color-temp|color\" value=\"...\" />`, `<send_image camera=\"true\" />`.",
                if self.smart_home.totem_running { "online" } else { "offline" }
            ));
        }
        if need_bluesky {
            tools.push(
                "- Bluesky: `<bluesky_post>text</bluesky_post>`, `<bluesky_reply uri=\"...\" cid=\"...\" handle=\"...\">text</bluesky_reply>`, `<bluesky_like uri=\"...\" cid=\"...\" />`, `<bluesky_repost uri=\"...\" cid=\"...\" />`, `<bluesky_follow>@handle</bluesky_follow>`, `<bluesky_share uri=\"...\" />`, `<bluesky_scroll topic=\"optional\" />`, `<bluesky_profile name=\"...\" bio=\"...\" />`."
                    .to_string(),
            );
        }
        if need_meta {
            tools.push(
                "- Identity & Timing: `<set_identity name=\"...\" tagline=\"...\" />`, `<set_avatar><svg>...</svg></set_avatar>`, `<name_speaker key=\"speaker:voice_2\">Name</name_speaker>`, `<ping_later in_minutes=\"45\">context</ping_later>`, `<schedule_checkin label=\"...\" time=\"HH:MM\">prompt</schedule_checkin>`."
                    .to_string(),
            );
        }

        sections.push(format!(
            "ACTIVE WIRED TAGS FOR THIS TURN (stripped cleanly from bubbles):\n{}",
            tools.join("\n")
        ));
        sections.join("\n\n")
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
        let mut settings = Settings::for_test_ephemeral();
        settings.mock_hardware = true;
        settings.sandbox_github_repo = Some("example/subcore-sandbox".to_string());
        settings.sandbox_deploy_url = Some("https://sandbox.example.com".to_string());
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
            origin: None,
        };
        let identity = AgentIdentity {
            name: "Nova".to_string(),
            tagline: Some("quietly mutating".to_string()),
            avatar_url: Some("/gallery/avatar.svg".to_string()),
            updated_at: Utc::now(),
        };

        let model = HarnessSelfModel::build(
            &settings, &db, identity, &studio, None, None, None, None, None, None,
        );
        assert!(model.prompt_block.contains("Nova"));
        assert!(model.prompt_block.contains("INSULA"));
        assert!(model.prompt_block.contains("DEFAULT MODE NETWORK"));
        assert!(model.prompt_block.contains("PREFRONTAL WORKING MEMORY"));
        assert!(model.prompt_block.contains("INTERNAL MONOLOGUE"));
        assert!(model.prompt_block.contains("<name_speaker"));
        assert!(model.prompt_block.contains("example/subcore-sandbox"));
        assert!(model.prompt_block.contains("https://sandbox.example.com"));
        assert!(model.prompt_block.contains("<sandbox_screenshot"));
        assert!(model.prompt_block.contains("<playlist_add"));
        assert!(model.prompt_block.contains("<studio_delegate"));
        assert!(model.prompt_block.contains("<totem_action"));
        assert!(model.prompt_block.contains("40 steps"));
        assert!(model.prompt_block.contains("TEMPORAL CORTEX"));
        assert!(model.prompt_block.contains("Your Lifespan:"));
        // Phenomenological Opacity (PRINCIPLES.md #6): never leak internal formulas/algorithms into cortical prompt!
        assert!(!model.prompt_block.contains("Q(a|s)"));
        assert!(!model.prompt_block.contains("LinUcb"));
        assert!(!model.prompt_block.contains("Rescorla"));
        assert!(!model.prompt_block.contains("Ebbinghaus"));
        assert!(!model.prompt_block.contains("PlasticCapacity"));

        let studio_block = model.to_studio_prompt_block();
        assert!(studio_block.contains("https://sandbox.example.com"));
        assert!(studio_block.contains("<sandbox_screenshot"));
        assert!(!studio_block.contains("<playlist_add"));

        let compact = model.to_compact_prompt_block();
        assert!(compact.contains("Nova"));
        assert!(!compact.contains("<playlist_add"));
        assert!(!model.prompt_block.contains("art & music rabbit holes"));

        // Fabric-gated turn prompt slashes static tool bloat on casual chat while attaching tools on demand
        let casual_turn = model.to_prompt_block_for_turn("morning man how are you feeling today", &[], false);
        assert!(
            casual_turn.len() < (model.prompt_block.len() * 55) / 100,
            "casual Fabric-gated prompt should be >=45% smaller than full block ({} vs {})",
            casual_turn.len(),
            model.prompt_block.len()
        );
        assert!(!casual_turn.contains("<bluesky_profile"));
        assert!(!casual_turn.contains("<totem_action"));
        assert!(!casual_turn.contains("<playlist_add"));
        // Even an explicit music prompt stays gated when Apple Music connection is Off
        assert!(!model.turn_needs_music("what is on my playlist?"));

        let light_turn = model.to_prompt_block_for_turn("dim the bedroom lights", &[], false);
        assert!(light_turn.contains("<totem_action"));
        assert!(!light_turn.contains("<bluesky_profile"));

        let bsky_turn = model.to_prompt_block_for_turn("go scroll bluesky", &[], false);
        assert!(bsky_turn.contains("<bluesky_scroll"));

        // When Apple Music is enabled, music tags/context only attach on music turns or active playback
        let mut file_cfg = crate::config::SubcoreFileConfig::default();
        file_cfg.connections.apple_music = crate::config::ConnectionPolicy::new(
            true,
            crate::config::AutonomyPermission::Autonomous,
        );
        crate::config::save_file_config(&settings.config_path, &file_cfg).expect("save config");
        let music_model = HarnessSelfModel::build(
            &settings,
            &db,
            AgentIdentity {
                name: "Nova".to_string(),
                tagline: None,
                avatar_url: None,
                updated_at: Utc::now(),
            },
            &studio,
            None,
            None,
            None,
            None,
            None,
            None,
        );
        assert!(music_model.to_compact_prompt_block().contains("<playlist_add"));
        assert!(music_model.to_studio_prompt_block().contains("<playlist_add"));
        assert!(!music_model.turn_needs_music("fix the build error"));
        let non_music_turn = music_model.to_prompt_block_for_turn(
            "fix the build error",
            &["Music: Artist — Song".to_string()],
            false,
        );
        assert!(!non_music_turn.contains("<playlist_add"));
        assert!(music_model.turn_needs_music("what is on my playlist?"));
        let music_turn = music_model.to_prompt_block_for_turn("what is on my playlist?", &[], false);
        assert!(music_turn.contains("<playlist_add"));

        crate::config::clear_runtime_config_cache();
        if let Some(parent) = settings.config_path.parent() {
            let _ = std::fs::remove_dir_all(parent);
        }
        let _ = std::fs::remove_file(path);
    }
}
