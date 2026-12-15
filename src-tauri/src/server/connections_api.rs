use std::sync::Arc;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;

use crate::actuators::music::load_playlist_snapshot;
use crate::actuators::totem::read_totem_snapshot;
use crate::config::{AutonomyPermission, ConnectionPolicy, ConnectionsConfig, HubWidgetPlacement};
use crate::AppState;

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct ConnectionsUpdatePayload {
    connections: Option<ConnectionsConfig>,
    hub_widgets: Option<Vec<String>>,
    hub_layout: Option<Vec<HubWidgetPlacement>>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct ConnectionConfigurePayload {
    enabled: Option<bool>,
    permission: Option<AutonomyPermission>,
    // Bluesky fields
    bsky_handle: Option<String>,
    bsky_app_password: Option<String>,
    bsky_pds_url: Option<String>,
    // Room lights (Totem / WiZ) fields
    totem_url: Option<String>,
    totem_token: Option<String>,
    totem_arrival_scene: Option<String>,
    wiz_bulb_ips: Option<String>,
    // Vision fields
    device_index: Option<String>,
    interval_sec: Option<u64>,
    allow_llm_glances: Option<bool>,
}

fn test_result(ok: bool, status: &str, detail: impl Into<String>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": ok, "status": status, "detail": detail.into() }))
}

#[allow(clippy::too_many_arguments)]
fn connection_item(
    id: &str,
    name: &str,
    category: &str,
    summary: &str,
    status: &str,
    status_detail: impl Into<String>,
    configured: bool,
    policy: &ConnectionPolicy,
    supports_autonomous: bool,
    fields: serde_json::Value,
) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "name": name,
        "category": category,
        "summary": summary,
        "status": status,
        "status_detail": status_detail.into(),
        "configured": configured,
        "enabled": policy.enabled,
        "permission": policy.permission,
        "supports_autonomous": supports_autonomous,
        "fields": fields,
    })
}

async fn sync_room_lights_daemon(state: &AppState, can_read: bool) {
    if can_read {
        let eff_after = state.settings.effective();
        tokio::spawn(async move {
            let _ = crate::actuators::totem::ensure_totemd_running(&eff_after, false).await;
        });
    } else {
        crate::actuators::totem::stop_managed_totemd().await;
    }
}

fn assign_trimmed_opt(dst: &mut Option<String>, src: Option<String>) {
    if let Some(val) = src {
        let clean = val.trim().to_string();
        *dst = if clean.is_empty() { None } else { Some(clean) };
    }
}

fn assign_nonempty_opt(dst: &mut Option<String>, src: Option<String>) {
    if let Some(val) = src {
        let clean = val.trim().to_string();
        if !clean.is_empty() {
            *dst = Some(clean);
        }
    }
}

fn has_text(opt: &Option<String>) -> bool {
    opt.as_deref().is_some_and(|s| !s.trim().is_empty())
}

fn basic_status(enabled: bool, configured: bool) -> &'static str {
    if !enabled {
        "off"
    } else if configured {
        "connected"
    } else {
        "unconfigured"
    }
}

fn media_sensor_status(enabled: bool, ffmpeg_ok: bool, hw_enabled: bool) -> &'static str {
    if !enabled {
        "off"
    } else if !ffmpeg_ok {
        "unconfigured"
    } else if hw_enabled {
        "connected"
    } else {
        "offline"
    }
}

async fn build_connections_payload(state: &AppState) -> serde_json::Value {
    let eff = state.settings.effective();
    let conns = &eff.connections;

    let bsky_has_pass = has_text(&eff.bsky_app_password);
    let bsky_configured = has_text(&eff.bsky_handle) && bsky_has_pass;
    let bsky_status = basic_status(conns.bluesky.enabled, bsky_configured);
    let bsky_detail = if !bsky_configured {
        "Add handle & app password".to_string()
    } else {
        format!("@{}", eff.bsky_handle.as_deref().unwrap_or("").trim_start_matches('@'))
    };

    let pl_count = load_playlist_snapshot(&state.db).tracks.len();
    let music_configured = cfg!(target_os = "macos") || pl_count > 0;
    let music_status = basic_status(conns.apple_music.enabled, music_configured);
    let music_detail = if pl_count > 0 {
        format!("{pl_count} tracks curated")
    } else if cfg!(target_os = "macos") {
        "macOS Apple Music ready".to_string()
    } else {
        "macOS Music app not detected".to_string()
    };

    let coros_status_str = state.coros_status.lock().await.clone();
    let has_coros_tick = state.last_coros_tick.lock().await.is_some();
    let phys_status = if !conns.physiology.enabled {
        "off"
    } else if has_coros_tick {
        "connected"
    } else if coros_status_str.contains("error") || coros_status_str.contains("offline") {
        "offline"
    } else {
        "unconfigured"
    };
    let phys_detail = if has_coros_tick {
        if state.settings.is_primary_agent {
            "Receiving host biometrics"
        } else {
            "Mirroring host biometrics"
        }
    } else if !conns.physiology.enabled {
        "Detached from host biometrics"
    } else {
        "Awaiting host biometric sync"
    };

    let has_wiz = !eff.wiz_bulb_ips.is_empty();
    let totem_snap = if conns.room_lights.enabled {
        Some(read_totem_snapshot(&eff).await)
    } else {
        None
    };
    let totem_installed = crate::actuators::totem::resolve_totem_binary(&eff.totem_bin).is_some();
    let lights_configured =
        has_wiz || totem_snap.as_ref().is_some_and(|s| s.running) || has_text(&eff.totem_url);
    let lights_status = if !conns.room_lights.enabled {
        "off"
    } else if totem_snap.as_ref().is_some_and(|s| s.running) || has_wiz {
        "connected"
    } else if totem_installed {
        "offline"
    } else {
        "unconfigured"
    };
    let wiz_or_setup_detail = || {
        if has_wiz {
            format!("{} WiZ bulbs configured", eff.wiz_bulb_ips.len())
        } else {
            "Add Totem URL or WiZ bulb IPs".to_string()
        }
    };
    let lights_detail = if !conns.room_lights.enabled {
        "Disabled — enable to connect smart lights".to_string()
    } else if let Some(ref ts) = totem_snap {
        if ts.running {
            if ts.device_count > 0 {
                format!("Totem online ({} devices)", ts.device_count)
            } else {
                "Totem online (0 devices paired)".to_string()
            }
        } else if has_wiz {
            wiz_or_setup_detail()
        } else if ts.installed {
            "Totem hub offline — press Test or Restart".to_string()
        } else {
            "Add Totem URL or WiZ bulb IPs".to_string()
        }
    } else {
        wiz_or_setup_detail()
    };

    let (vis_enabled_hw, vis_dev, vis_iv, vis_llm, vis_cue) = {
        let v = state.vision.lock().await;
        (
            v.state.enabled,
            v.state.device_index.clone(),
            v.state.interval_sec,
            v.state.allow_llm_glances,
            v.state.last_scene_cue.clone(),
        )
    };
    let ffmpeg_ok = which::which("ffmpeg").is_ok();
    let vis_status = media_sensor_status(conns.ambient_vision.enabled, ffmpeg_ok, vis_enabled_hw);
    let vis_detail = if !ffmpeg_ok {
        "Requires ffmpeg on host".to_string()
    } else if vis_enabled_hw {
        vis_cue.unwrap_or_else(|| format!("Camera #{vis_dev} active"))
    } else {
        "Camera paused (enable in setup)".to_string()
    };

    let (ss_enabled_hw, ss_cue) = {
        let s = state.soundscape.lock().await;
        (s.state.enabled, s.state.texture_cue.clone())
    };
    let ss_status = media_sensor_status(conns.ambient_soundscape.enabled, ffmpeg_ok, ss_enabled_hw);
    let ss_detail = if !ffmpeg_ok {
        "Requires ffmpeg on host".to_string()
    } else if ss_enabled_hw {
        if ss_cue.trim().is_empty() {
            "Listening to room acoustics".to_string()
        } else {
            ss_cue
        }
    } else {
        "Microphone paused (enable in setup)".to_string()
    };

    let items = vec![
        connection_item(
            "bluesky",
            "Bluesky",
            "agent",
            "Social feed browsing, replies, and posting",
            bsky_status,
            bsky_detail,
            bsky_configured,
            &conns.bluesky,
            true,
            serde_json::json!({
                "bsky_handle": eff.bsky_handle.clone().unwrap_or_default(),
                "bsky_pds_url": eff.bsky_pds_url.clone(),
                "has_app_password": bsky_has_pass
            }),
        ),
        connection_item(
            "apple_music",
            "Apple Music",
            "agent",
            "Curated rotation playlist & macOS playback",
            music_status,
            music_detail,
            music_configured,
            &conns.apple_music,
            true,
            serde_json::json!({}),
        ),
        connection_item(
            "web_discovery",
            "Web Discovery",
            "agent",
            "Autonomous reading, research, and article notes",
            if conns.web_discovery.enabled { "connected" } else { "off" },
            if conns.web_discovery.enabled { "Active web foraging" } else { "Disabled for this agent" },
            true,
            &conns.web_discovery,
            true,
            serde_json::json!({}),
        ),
        connection_item(
            "creative_builds",
            "Creative Builds",
            "agent",
            "Autonomous impulse demos outside explicit chats",
            if conns.creative_builds.enabled { "connected" } else { "off" },
            if conns.creative_builds.enabled {
                "Autonomous builds allowed"
            } else {
                "Paused (chat requests still work)"
            },
            true,
            &conns.creative_builds,
            true,
            serde_json::json!({}),
        ),
        connection_item(
            "physiology",
            "Live Physiology",
            "host",
            "Shared wearable heart rate, HRV, sleep, and recovery",
            phys_status,
            phys_detail,
            has_coros_tick,
            &conns.physiology,
            false,
            serde_json::json!({}),
        ),
        connection_item(
            "room_lights",
            "Room Lights",
            "host",
            "Smart home bridge (Totem daemon or WiZ UDP bulbs)",
            lights_status,
            lights_detail,
            lights_configured,
            &conns.room_lights,
            true,
            serde_json::json!({
                "totem_url": eff.totem_url.clone().unwrap_or_default(),
                "totem_arrival_scene": eff.totem_arrival_scene.clone().unwrap_or_default(),
                "wiz_bulb_ips": eff.wiz_bulb_ips.join(", "),
                "has_totem_token": has_text(&eff.totem_token)
            }),
        ),
        connection_item(
            "ambient_vision",
            "Ambient Vision",
            "host",
            "Host camera room light, warmth, and on-demand glances",
            vis_status,
            vis_detail,
            ffmpeg_ok && vis_enabled_hw,
            &conns.ambient_vision,
            false,
            serde_json::json!({
                "camera_enabled": vis_enabled_hw,
                "device_index": vis_dev,
                "interval_sec": vis_iv,
                "allow_llm_glances": vis_llm
            }),
        ),
        connection_item(
            "ambient_soundscape",
            "Ambient Soundscape",
            "host",
            "Local host microphone acoustic band sensing",
            ss_status,
            ss_detail,
            ffmpeg_ok && ss_enabled_hw,
            &conns.ambient_soundscape,
            false,
            serde_json::json!({ "mic_enabled": ss_enabled_hw }),
        ),
    ];

    serde_json::json!({
        "agent_id": state.settings.agent_id,
        "connections": eff.connections,
        "hub_widgets": eff.hub_widgets,
        "hub_layout": eff.hub_layout,
        "items": items,
    })
}

pub(super) async fn api_get_connections(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    Json(build_connections_payload(&state).await)
}

pub(super) async fn api_set_connections(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ConnectionsUpdatePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let mut file_cfg = crate::config::load_file_config(&state.settings.config_path);
    if let Some(conns) = body.connections {
        file_cfg.connections = conns;
    }
    if let Some(layout) = body.hub_layout {
        let mut seen = std::collections::HashSet::new();
        let valid: Vec<HubWidgetPlacement> = layout
            .into_iter()
            .filter(|p| crate::config::is_known_hub_widget(&p.id) && seen.insert(p.id.clone()))
            .map(|p| {
                let (def_w, def_h) = crate::config::default_widget_dims(&p.id);
                let w = if p.w >= 4 && p.w <= 12 { p.w } else { def_w };
                let h = if p.h >= 3 && p.h <= 16 { p.h } else { def_h };
                let x = p.x.min(12u16.saturating_sub(w));
                HubWidgetPlacement { id: p.id, x, y: p.y.min(64), w, h, size: None }
            })
            .collect();
        if !valid.is_empty() {
            file_cfg.hub_widgets = valid.iter().map(|p| p.id.clone()).collect();
            file_cfg.hub_layout = valid;
        }
    } else if let Some(widgets) = body.hub_widgets {
        let mut seen = std::collections::HashSet::new();
        let valid: Vec<String> = widgets
            .into_iter()
            .filter(|w| crate::config::is_known_hub_widget(w) && seen.insert(w.clone()))
            .collect();
        if !valid.is_empty() {
            let next_layout: Vec<HubWidgetPlacement> = valid
                .iter()
                .map(|id| {
                    file_cfg
                        .hub_layout
                        .iter()
                        .find(|p| &p.id == id)
                        .cloned()
                        .unwrap_or_else(|| {
                            let (w, h) = crate::config::default_widget_dims(id);
                            HubWidgetPlacement { id: id.clone(), x: 0, y: 0, w, h, size: None }
                        })
                })
                .collect();
            file_cfg.hub_layout = crate::config::normalize_hub_layout(next_layout);
            file_cfg.hub_widgets = valid;
        }
    }
    crate::config::save_file_config(&state.settings.config_path, &file_cfg)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    sync_room_lights_daemon(&state, file_cfg.connections.room_lights.can_read()).await;
    Ok(Json(build_connections_payload(&state).await))
}

pub(super) async fn api_configure_connection(
    State(state): State<Arc<AppState>>,
    AxumPath(conn_id): AxumPath<String>,
    Json(body): Json<ConnectionConfigurePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let mut file_cfg = crate::config::load_file_config(&state.settings.config_path);
    let apply_policy = |pol: &mut ConnectionPolicy| {
        if let Some(en) = body.enabled {
            pol.enabled = en;
        }
        if let Some(perm) = body.permission {
            pol.permission = perm;
            if matches!(perm, AutonomyPermission::Off) {
                pol.enabled = false;
            } else if body.enabled.is_none() {
                pol.enabled = true;
            }
        }
    };

    match conn_id.as_str() {
        "bluesky" => {
            apply_policy(&mut file_cfg.connections.bluesky);
            if let Some(h) = body.bsky_handle {
                let clean = h.trim().trim_start_matches('@').to_string();
                file_cfg.bsky_handle = if clean.is_empty() { None } else { Some(clean) };
            }
            assign_nonempty_opt(&mut file_cfg.bsky_app_password, body.bsky_app_password);
            assign_nonempty_opt(&mut file_cfg.bsky_pds_url, body.bsky_pds_url);
            file_cfg.bsky_enabled = Some(file_cfg.connections.bluesky.enabled);
        }
        "apple_music" => apply_policy(&mut file_cfg.connections.apple_music),
        "web_discovery" => apply_policy(&mut file_cfg.connections.web_discovery),
        "creative_builds" => apply_policy(&mut file_cfg.connections.creative_builds),
        "physiology" => apply_policy(&mut file_cfg.connections.physiology),
        "room_lights" => {
            apply_policy(&mut file_cfg.connections.room_lights);
            assign_trimmed_opt(&mut file_cfg.totem_url, body.totem_url);
            assign_nonempty_opt(&mut file_cfg.totem_token, body.totem_token);
            assign_trimmed_opt(&mut file_cfg.totem_arrival_scene, body.totem_arrival_scene);
            if let Some(ips_raw) = body.wiz_bulb_ips {
                let list: Vec<String> = ips_raw
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                file_cfg.wiz_bulb_ips = Some(list);
            }
        }
        "ambient_vision" => {
            apply_policy(&mut file_cfg.connections.ambient_vision);
            let mut vis = state.vision.lock().await;
            if let Some(en) = body.enabled {
                vis.state.enabled = en;
            }
            if let Some(dev) = body.device_index.filter(|s| !s.trim().is_empty()) {
                vis.state.device_index = dev.trim().to_string();
            }
            if let Some(iv) = body.interval_sec {
                vis.state.interval_sec = iv;
            }
            if let Some(llm) = body.allow_llm_glances {
                vis.state.allow_llm_glances = llm;
            }
            vis.save(&state.db);
        }
        "ambient_soundscape" => {
            apply_policy(&mut file_cfg.connections.ambient_soundscape);
            let mut ss = state.soundscape.lock().await;
            if let Some(en) = body.enabled {
                ss.state.enabled = en;
            }
            ss.save(&state.db);
        }
        _ => return Err((StatusCode::NOT_FOUND, format!("Unknown connection '{conn_id}'"))),
    }

    crate::config::save_file_config(&state.settings.config_path, &file_cfg)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    if conn_id == "room_lights" {
        sync_room_lights_daemon(&state, file_cfg.connections.room_lights.can_read()).await;
    }

    Ok(Json(build_connections_payload(&state).await))
}

pub(super) async fn api_test_connection(
    State(state): State<Arc<AppState>>,
    AxumPath(conn_id): AxumPath<String>,
) -> Json<serde_json::Value> {
    let eff = state.settings.effective();
    match conn_id.as_str() {
        "bluesky" => {
            if !(has_text(&eff.bsky_handle) && has_text(&eff.bsky_app_password)) {
                return test_result(false, "unconfigured", "Enter a Bluesky handle and app password first.");
            }
            let mut client = state.bluesky.lock().await;
            match client.refresh_inbox_cache(&state.settings, &state.db).await {
                Ok((notifs, _)) => test_result(
                    true,
                    "connected",
                    format!(
                        "Verified @{} ({} recent notifications)",
                        eff.bsky_handle.as_deref().unwrap_or(""),
                        notifs.len()
                    ),
                ),
                Err(err) => {
                    let clean = err.lines().next().unwrap_or("Authentication failed");
                    test_result(false, "error", clean.chars().take(140).collect::<String>())
                }
            }
        }
        "room_lights" => {
            let snap = read_totem_snapshot(&eff).await;
            if snap.running {
                test_result(true, "connected", format!("Bridge online — {} devices", snap.device_count))
            } else if !eff.wiz_bulb_ips.is_empty() {
                test_result(true, "connected", format!("{} WiZ bulbs configured", eff.wiz_bulb_ips.len()))
            } else {
                test_result(false, "offline", "Smart home bridge offline — start totemd or add WiZ IPs")
            }
        }
        "apple_music" => {
            let count = load_playlist_snapshot(&state.db).tracks.len();
            let mac = cfg!(target_os = "macos");
            let detail = if mac {
                format!("Apple Music ready ({count} curated tracks)")
            } else {
                "macOS Apple Music not available on this host".to_string()
            };
            test_result(mac, if mac { "connected" } else { "unconfigured" }, detail)
        }
        "physiology" => {
            let has_tick = state.last_coros_tick.lock().await.is_some();
            test_result(
                has_tick,
                if has_tick { "connected" } else { "offline" },
                if has_tick {
                    "Live host biometrics active"
                } else {
                    "No wearable reading cached yet — click Sync COROS on Vibe"
                },
            )
        }
        "ambient_vision" | "ambient_soundscape" => {
            let ok = which::which("ffmpeg").is_ok();
            let (ready_msg, missing_msg) = if conn_id == "ambient_vision" {
                ("Camera pipeline ready (ffmpeg detected)", "Install ffmpeg to enable camera glances")
            } else {
                ("Audio pipeline ready (ffmpeg detected)", "Install ffmpeg to enable soundscape")
            };
            test_result(ok, if ok { "connected" } else { "unconfigured" }, if ok { ready_msg } else { missing_msg })
        }
        "web_discovery" | "creative_builds" => test_result(true, "connected", "Built-in agent ability ready"),
        _ => test_result(false, "error", "Unknown connection"),
    }
}
