use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::process::Command;
use tokio::time::timeout;

use crate::actuators::push_apns::try_send_apns_music_hijack;
use crate::config::Settings;
use crate::db::EpisodicDb;
use crate::schemas::{ActuatorActionLog, NowPlayingState};

pub const MUSIC_NOW_PLAYING_KV_KEY: &str = "music_now_playing_v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedAppleMusicTrack {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicTakeoverResult {
    pub status: String,
    pub detail: String,
    pub track: Option<ResolvedAppleMusicTrack>,
}

pub fn load_now_playing(db: &EpisodicDb) -> Option<NowPlayingState> {
    db.get_kv(MUSIC_NOW_PLAYING_KV_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<NowPlayingState>(&raw).ok())
}

pub fn save_now_playing(db: &EpisodicDb, state: &NowPlayingState) -> Result<(), String> {
    let serialized = serde_json::to_string(state).map_err(|e| e.to_string())?;
    db.set_kv(MUSIC_NOW_PLAYING_KV_KEY, &serialized)
}

/// Returns true only when the user is actively listening right now (and telemetry is fresh <= 30m).
pub fn is_actively_listening(state: &NowPlayingState) -> bool {
    if !state.is_playing {
        return false;
    }
    (Utc::now() - state.updated_at).num_minutes() <= 30
}

/// Reads local macOS Apple Music playback state if Music.app is open and playing (zero cost, 0 tokens).
pub async fn read_mac_apple_music() -> Option<NowPlayingState> {
    let script = r#"
        if application "Music" is running then
            tell application "Music"
                if player state is playing then
                    set tName to name of current track
                    set tArtist to artist of current track
                    set tAlbum to album of current track
                    return "PLAYING||" & tName & "||" & tArtist & "||" & tAlbum
                else
                    return "PAUSED"
                end if
            end tell
        else
            return "STOPPED"
        end if
    "#;
    let out = timeout(
        Duration::from_secs(2),
        Command::new("osascript").args(["-e", script]).output(),
    )
    .await
    .ok()
    .and_then(|r| r.ok())?;

    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if let Some(rest) = text.strip_prefix("PLAYING||") {
        let parts: Vec<&str> = rest.split("||").collect();
        let title = parts.first().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let artist = parts.get(1).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let album = parts.get(2).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        return Some(NowPlayingState {
            is_playing: true,
            title,
            artist,
            album,
            source: "mac".to_string(),
            aux_mode: None,
            updated_at: Utc::now(),
        });
    }
    None
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            other => {
                out.push_str(&format!("%{other:02X}"));
            }
        }
    }
    out
}

/// Resolves a free-text song query ("Artist - Song") to an exact Apple Music catalog trackId
/// via Apple's public iTunes Search API (zero developer tokens or OAuth required).
pub async fn resolve_apple_music_track(query: &str) -> Result<ResolvedAppleMusicTrack, String> {
    let clean = query.trim();
    if clean.is_empty() {
        return Err("Empty track query".to_string());
    }
    let encoded = percent_encode_query(clean);
    let url = format!(
        "https://itunes.apple.com/search?term={encoded}&media=music&entity=song&limit=5"
    );

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("iTunes Search failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("iTunes Search HTTP {}", resp.status().as_u16()));
    }

    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid iTunes Search JSON: {e}"))?;

    let results = body
        .get("results")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "No results array in iTunes response".to_string())?;

    let first = results
        .iter()
        .find(|item| item.get("trackId").and_then(|v| v.as_i64()).is_some())
        .ok_or_else(|| format!("No Apple Music track found for '{clean}'"))?;

    let track_id = first["trackId"]
        .as_i64()
        .map(|id| id.to_string())
        .ok_or_else(|| "Missing trackId".to_string())?;
    let title = first["trackName"]
        .as_str()
        .unwrap_or(clean)
        .trim()
        .to_string();
    let artist = first["artistName"]
        .as_str()
        .unwrap_or("Unknown Artist")
        .trim()
        .to_string();
    let album = first["collectionName"]
        .as_str()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Ok(ResolvedAppleMusicTrack {
        track_id,
        title,
        artist,
        album,
    })
}

/// Dispatches an Apple Music queue/swap takeover to Cameron's iPhone via APNs.
/// Strictly honors:
/// 1. User's `aux_mode` toggle (`off` blocks all takeovers).
/// 2. Active-listening guardrail (`require_active_listening`: skips if not currently playing).
/// 3. On-device iPhone `playbackState == .playing` check as final safety gate.
pub async fn dispatch_music_takeover(
    settings: &Settings,
    db: &EpisodicDb,
    query: &str,
    requested_mode: &str,
    note: Option<&str>,
    require_active_listening: bool,
) -> MusicTakeoverResult {
    let now_playing = load_now_playing(db);
    let aux_mode = now_playing
        .as_ref()
        .and_then(|np| np.aux_mode.as_deref())
        .unwrap_or("queue_next");

    if aux_mode.eq_ignore_ascii_case("off") {
        let res = MusicTakeoverResult {
            status: "skipped".to_string(),
            detail: "Aux Access toggle is Off on iPhone".to_string(),
            track: None,
        };
        record_music_audit(db, query, requested_mode, &res);
        return res;
    }

    if require_active_listening {
        let actively_playing = now_playing.as_ref().is_some_and(is_actively_listening);
        if !actively_playing {
            let res = MusicTakeoverResult {
                status: "skipped".to_string(),
                detail: "Skipped: not actively listening on Apple Music right now".to_string(),
                track: None,
            };
            record_music_audit(db, query, requested_mode, &res);
            return res;
        }
    }

    let track = if settings.mock_hardware {
        ResolvedAppleMusicTrack {
            track_id: "1440857781".to_string(),
            title: query.trim().to_string(),
            artist: "Mock Artist".to_string(),
            album: None,
        }
    } else {
        match resolve_apple_music_track(query).await {
            Ok(t) => t,
            Err(err) => {
                let res = MusicTakeoverResult {
                    status: "error".to_string(),
                    detail: err,
                    track: None,
                };
                record_music_audit(db, query, requested_mode, &res);
                return res;
            }
        }
    };

    let mode_norm = if requested_mode.eq_ignore_ascii_case("play_now")
        || requested_mode.eq_ignore_ascii_case("direct_hijack")
    {
        "play_now"
    } else {
        "queue_next"
    };

    let agent_name = crate::load_agent_identity(db).name;
    let push_res = try_send_apns_music_hijack(
        settings,
        db,
        &agent_name,
        &track.track_id,
        &track.title,
        &track.artist,
        mode_norm,
        note,
    )
    .await;

    let res = match push_res {
        Some(r) => MusicTakeoverResult {
            status: r.status,
            detail: r.detail,
            track: Some(track),
        },
        None => MusicTakeoverResult {
            status: "skipped".to_string(),
            detail: "No iPhone APNs device registered for Apple Music takeover".to_string(),
            track: Some(track),
        },
    };

    record_music_audit(db, query, mode_norm, &res);
    res
}

fn record_music_audit(
    db: &EpisodicDb,
    query: &str,
    mode: &str,
    res: &MusicTakeoverResult,
) {
    let summary = match &res.track {
        Some(t) => format!("Apple Music ({mode}): \"{}\" — {}", t.title, t.artist),
        None => format!("Apple Music ({mode}): {query}"),
    };
    let log = ActuatorActionLog {
        id: None,
        timestamp: Utc::now(),
        actuator: "apple_music".to_string(),
        tier: "tier1_device".to_string(),
        summary,
        status: res.status.clone(),
        payload_json: json!({
            "query": query,
            "mode": mode,
            "detail": res.detail,
            "track": res.track,
        })
        .to_string(),
        reversible: true,
    };
    let _ = db.insert_actuator_action(&log);
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;

    #[test]
    fn active_listening_guard_rejects_paused_or_stale() {
        let active = NowPlayingState {
            is_playing: true,
            title: Some("Weird Fishes".to_string()),
            artist: Some("Radiohead".to_string()),
            album: None,
            source: "ios".to_string(),
            aux_mode: Some("queue_next".to_string()),
            updated_at: Utc::now(),
        };
        assert!(is_actively_listening(&active));

        let paused = NowPlayingState {
            is_playing: false,
            ..active.clone()
        };
        assert!(!is_actively_listening(&paused));

        let stale = NowPlayingState {
            updated_at: Utc::now() - ChronoDuration::minutes(45),
            ..active
        };
        assert!(!is_actively_listening(&stale));
    }

    #[test]
    fn percent_encodes_track_queries_safely() {
        assert_eq!(
            percent_encode_query("Radiohead - Weird Fishes/Arpeggi"),
            "Radiohead+-+Weird+Fishes%2FArpeggi"
        );
    }
}
