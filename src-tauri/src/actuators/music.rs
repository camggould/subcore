use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::process::Command;
use tokio::time::timeout;

static MAC_MUSIC_OSASCRIPT_BACKOFF_UNTIL: AtomicI64 = AtomicI64::new(0);

use crate::actuators::push_apns::{try_send_apns_music_hijack, try_send_apns_playlist_sync};
use crate::config::Settings;
use crate::db::EpisodicDb;
use crate::schemas::{
    ActuatorActionLog, AgentPlaylistSnapshot, AgentPlaylistTrack, NowPlayingState,
};

pub const MUSIC_NOW_PLAYING_KV_KEY: &str = "music_now_playing_v1";
pub const AGENT_PLAYLIST_META_KV_KEY: &str = "agent_playlist_meta_v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PlaylistMeta {
    name: String,
    #[serde(default)]
    description: Option<String>,
}

pub fn load_playlist_snapshot(db: &EpisodicDb) -> AgentPlaylistSnapshot {
    let meta: PlaylistMeta = db
        .get_kv(AGENT_PLAYLIST_META_KV_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_else(|| {
            let agent = crate::load_agent_identity(db).name;
            PlaylistMeta {
                name: format!("{agent}'s Rotation"),
                description: Some("Tracks collected and edited autonomously over time.".to_string()),
            }
        });
    let tracks = db.list_playlist_tracks(100).unwrap_or_default();
    let unsynced_track_ids = tracks
        .iter()
        .filter(|t| !t.synced_to_ios)
        .map(|t| t.track_id.clone())
        .collect();
    AgentPlaylistSnapshot {
        name: meta.name,
        description: meta.description,
        tracks,
        unsynced_track_ids,
    }
}

pub fn set_playlist_meta(
    db: &EpisodicDb,
    name: &str,
    description: Option<&str>,
) -> Result<(), String> {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err("Playlist name cannot be empty".to_string());
    }
    let cur = load_playlist_snapshot(db);
    let meta = PlaylistMeta {
        name: clean_name.chars().take(60).collect(),
        description: description
            .map(|s| s.trim().chars().take(180).collect())
            .or(cur.description),
    };
    let json = serde_json::to_string(&meta).map_err(|e| e.to_string())?;
    db.set_kv(AGENT_PLAYLIST_META_KV_KEY, &json)
}

/// Resolves a track query via Apple's iTunes Search API, adds it to the agent's canonical SQLite
/// playlist, and quietly fires a silent APNs `playlist_sync` ping so the iPhone appends it to
/// The agent's real Apple Music playlist.
pub async fn add_track_to_agent_playlist(
    settings: &Settings,
    db: &EpisodicDb,
    query: &str,
    note: Option<&str>,
) -> Result<AgentPlaylistTrack, String> {
    let resolved = if settings.mock_hardware {
        ResolvedAppleMusicTrack {
            track_id: format!("mock_{}", query.len()),
            title: query.trim().to_string(),
            artist: "Mock Artist".to_string(),
            album: None,
        }
    } else {
        resolve_apple_music_track(query).await?
    };

    let existing_tracks = db.list_playlist_tracks(250).unwrap_or_default();
    if let Some(existing) = existing_tracks.into_iter().find(|t| {
        t.track_id == resolved.track_id
            || (t.title.eq_ignore_ascii_case(&resolved.title)
                && t.artist.eq_ignore_ascii_case(&resolved.artist))
    }) {
        return Ok(existing);
    }

    let clean_note = note
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(200).collect::<String>());
    let saved = db.upsert_playlist_track(
        &resolved.track_id,
        &resolved.title,
        &resolved.artist,
        resolved.album.as_deref(),
        clean_note.as_deref(),
    )?;

    let snap = load_playlist_snapshot(db);
    if !snap.unsynced_track_ids.is_empty() {
        let _ = try_send_apns_playlist_sync(
            settings,
            db,
            &snap.name,
            &snap.unsynced_track_ids,
        )
        .await;
    }

    let log = ActuatorActionLog {
        id: None,
        timestamp: Utc::now(),
        actuator: "agent_playlist".to_string(),
        tier: "tier0_reflex".to_string(),
        summary: format!(
            "Added \"{}\" — {} to {}",
            saved.title, saved.artist, snap.name
        ),
        status: "executed".to_string(),
        payload_json: json!({
            "playlist": snap.name,
            "track_id": saved.track_id,
            "title": saved.title,
            "artist": saved.artist,
            "note": saved.note,
        })
        .to_string(),
        reversible: true,
    };
    let _ = db.insert_actuator_action(&log);
    Ok(saved)
}

pub fn remove_track_from_agent_playlist(db: &EpisodicDb, query: &str) -> Result<usize, String> {
    db.remove_playlist_track_matching(query)
}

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
    let mut merged = state.clone();
    if merged.aux_mode.is_none() {
        merged.aux_mode = load_now_playing(db).and_then(|p| p.aux_mode);
    }
    let serialized = serde_json::to_string(&merged).map_err(|e| e.to_string())?;
    db.set_kv(MUSIC_NOW_PLAYING_KV_KEY, &serialized)
}

/// Resolve the true live playback state across Mac and iPhone:
/// 1. Check local Mac Apple Music first (live real-time ground truth, ~25ms, 0 tokens).
///    If Music.app is actively playing on this Mac, it wins immediately (preserving `aux_mode`).
/// 2. Otherwise fall back to the latest iPhone/cached `now_playing` state in SQLite.
pub async fn resolve_live_now_playing(db: &EpisodicDb) -> Option<NowPlayingState> {
    let cached = load_now_playing(db);
    if let Some(mut mac_np) = read_mac_apple_music().await {
        mac_np.aux_mode = cached.as_ref().and_then(|c| c.aux_mode.clone());
        let _ = save_now_playing(db, &mac_np);
        return Some(mac_np);
    }
    cached
}

/// Returns true only when the user is actively listening right now (and telemetry is fresh <= 30m).
pub fn is_actively_listening(state: &NowPlayingState) -> bool {
    if !state.is_playing {
        return false;
    }
    (Utc::now() - state.updated_at).num_minutes() <= 30
}

/// Play a track or curated playlist on macOS Apple Music.
/// 1. Resolves the Apple Music catalog `track_id` if missing.
/// 2. Tries opening the native `music://` deep link in `Music.app` (never running heavy blocking library scans).
/// 3. If macOS LaunchServices returns `-1712` (Music.app modal/timeout), falls back cleanly to `https://music.apple.com/...`.
pub async fn play_on_mac_apple_music(
    track_id: Option<&str>,
    title: Option<&str>,
    artist: Option<&str>,
    playlist_name: Option<&str>,
) -> Result<String, String> {
    let clean_title = title.map(str::trim).filter(|s| !s.is_empty());
    let clean_artist = artist.map(str::trim).filter(|s| !s.is_empty());
    let clean_playlist = playlist_name.map(str::trim).filter(|s| !s.is_empty());
    let clean_id = track_id
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()));

    let escape_as = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");

    // 1. Playlist mode (no single track specified): play the playlist directly inside Music.app
    //    in one AppleScript call — never loop-spawning per-track URLs!
    if clean_title.is_none() && clean_id.is_none() {
        if let Some(pl) = clean_playlist {
            let pl_esc = escape_as(pl);
            let script = format!(
                r#"tell application "Music"
    activate
    if exists user playlist "{pl_esc}" then
        play user playlist "{pl_esc}"
        return "PLAYING_PLAYLIST"
    else
        return "NO_PLAYLIST"
    end if
end tell"#
            );
            let mut osa = Command::new("osascript");
            osa.args(["-e", &script]).kill_on_drop(true);
            if let Ok(Ok(out)) = timeout(Duration::from_secs(6), osa.output()).await {
                let res_txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if out.status.success() && res_txt == "PLAYING_PLAYLIST" {
                    return Ok(format!("Playing playlist \"{pl}\" in Apple Music"));
                }
            }
            return Err(format!(
                "Playlist \"{pl}\" isn't in your Mac Apple Music library yet — sync it from the iPhone app first."
            ));
        }
        return Err("No track or playlist specified to play".to_string());
    }

    // 2. Single-track mode: first try playing a matching track directly in local Music.app library
    //    (actually starts playback instead of just opening a silent song detail page).
    if let Some(t) = clean_title {
        let t_esc = escape_as(t);
        let a_esc = clean_artist.map(escape_as).unwrap_or_default();
        let script = if !a_esc.is_empty() {
            format!(
                r#"tell application "Music"
    set matches to (every track of library playlist 1 whose name contains "{t_esc}" and artist contains "{a_esc}")
    if (count of matches) > 0 then
        play item 1 of matches
        return "PLAYING_TRACK"
    end if
    return "NOT_IN_LIBRARY"
end tell"#
            )
        } else {
            format!(
                r#"tell application "Music"
    set matches to (every track of library playlist 1 whose name contains "{t_esc}")
    if (count of matches) > 0 then
        play item 1 of matches
        return "PLAYING_TRACK"
    end if
    return "NOT_IN_LIBRARY"
end tell"#
            )
        };
        let mut osa = Command::new("osascript");
        osa.args(["-e", &script]).kill_on_drop(true);
        if let Ok(Ok(out)) = timeout(Duration::from_secs(4), osa.output()).await {
            let res_txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if out.status.success() && res_txt == "PLAYING_TRACK" {
                return Ok(match clean_artist {
                    Some(a) => format!("Playing \"{t}\" — {a} in Apple Music"),
                    None => format!("Playing \"{t}\" in Apple Music"),
                });
            }
        }
    }

    let resolved_id: Option<String> = match clean_id {
        Some(id) => Some(id.to_string()),
        None => {
            let query = match (clean_title, clean_artist) {
                (Some(t), Some(a)) => format!("{a} - {t}"),
                (Some(t), None) => t.to_string(),
                _ => String::new(),
            };
            if !query.is_empty() {
                resolve_apple_music_track(&query).await.ok().map(|r| r.track_id)
            } else {
                None
            }
        }
    };

    let native_url = if let Some(id) = resolved_id {
        format!("music://music.apple.com/us/song/{id}")
    } else if let Some(t) = clean_title {
        let q = match clean_artist {
            Some(a) => format!("{a} {t}"),
            None => t.to_string(),
        };
        let enc = percent_encode_query(&q);
        format!("music://music.apple.com/us/search?term={enc}")
    } else {
        return Err("No track specified to play".to_string());
    };

    let mut native_cmd = Command::new("open");
    native_cmd
        .args(["-b", "com.apple.Music", &native_url])
        .kill_on_drop(true);
    let native_res = timeout(Duration::from_secs(6), native_cmd.output())
        .await
        .map_err(|_| "Timed out opening Apple Music app".to_string())?
        .map_err(|e| format!("Failed to launch Apple Music app: {e}"))?;

    if !native_res.status.success() {
        return Err(format!(
            "Apple Music app could not open track: {}",
            String::from_utf8_lossy(&native_res.stderr).trim()
        ));
    }

    Ok(match (clean_title, clean_artist) {
        (Some(t), Some(a)) => format!("Opened \"{t}\" — {a} in Apple Music"),
        (Some(t), None) => format!("Opened \"{t}\" in Apple Music"),
        _ => "Opened in Apple Music".to_string(),
    })
}

/// Reads local macOS Apple Music playback state if Music.app is open and playing (zero cost, 0 tokens).
/// Uses `kill_on_drop(true)` and an automatic backoff if Music.app blocks AppleEvents, preventing zombie processes.
pub async fn read_mac_apple_music() -> Option<NowPlayingState> {
    let now_ts = Utc::now().timestamp();
    if now_ts < MAC_MUSIC_OSASCRIPT_BACKOFF_UNTIL.load(Ordering::Relaxed) {
        return None;
    }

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
    let mut cmd = Command::new("osascript");
    cmd.args(["-e", script]).kill_on_drop(true);
    let out = match timeout(Duration::from_secs(2), cmd.output()).await {
        Ok(Ok(o)) if o.status.success() => o,
        _ => {
            // Music.app is hung or waiting on macOS Automation permission — back off 15 minutes
            MAC_MUSIC_OSASCRIPT_BACKOFF_UNTIL.store(now_ts + 900, Ordering::Relaxed);
            return None;
        }
    };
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

/// Dispatches an Apple Music queue/swap takeover to the user's iPhone via APNs.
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

    #[tokio::test]
    async fn agent_playlist_persists_tracks_and_tracks_ios_sync_state() {
        let path = std::env::temp_dir().join(format!(
            "subcore_playlist_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let mut settings = Settings::load();
        settings.mock_hardware = true;

        set_playlist_meta(&db, "Late Night Ink", Some("Quiet midnight finds.")).unwrap();
        let added = add_track_to_agent_playlist(
            &settings,
            &db,
            "Boards of Canada - Dayvan Cowboy",
            Some("warm analog haze"),
        )
        .await
        .unwrap();
        assert!(!added.synced_to_ios);

        // Adding the exact same track again should be a no-op (no duplicate actuator spam)
        let dup = add_track_to_agent_playlist(
            &settings,
            &db,
            "Boards of Canada - Dayvan Cowboy",
            Some("duplicate note"),
        )
        .await
        .unwrap();
        assert_eq!(dup.track_id, added.track_id);
        let actions = db.get_recent_actuator_actions(10).unwrap_or_default();
        assert_eq!(actions.len(), 1, "duplicate playlist add must not log duplicate actuator action");

        let snap = load_playlist_snapshot(&db);
        assert_eq!(snap.name, "Late Night Ink");
        assert_eq!(snap.tracks.len(), 1);
        assert_eq!(snap.unsynced_track_ids, vec![added.track_id.clone()]);

        let marked = db.mark_playlist_tracks_synced(&[added.track_id.clone()]).unwrap();
        assert_eq!(marked, 1);
        assert!(load_playlist_snapshot(&db).unsynced_track_ids.is_empty());

        let removed = remove_track_from_agent_playlist(&db, "Dayvan Cowboy").unwrap();
        assert_eq!(removed, 1);
        assert!(load_playlist_snapshot(&db).tracks.is_empty());

        let _ = std::fs::remove_file(path);
    }
}
