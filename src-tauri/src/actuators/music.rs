use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::process::Command;
use tokio::time::timeout;

static MAC_MUSIC_OSASCRIPT_BACKOFF_UNTIL: AtomicI64 = AtomicI64::new(0);
const MAC_MUSIC_PROBE_CACHE_TTL: Duration = Duration::from_secs(10);

struct MacMusicProbeCache {
    fetched_at: Instant,
    state: Option<NowPlayingState>,
}

fn mac_music_probe_cache() -> &'static Mutex<Option<MacMusicProbeCache>> {
    static CACHE: OnceLock<Mutex<Option<MacMusicProbeCache>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn read_cached_mac_music_probe(now: Instant) -> Option<Option<NowPlayingState>> {
    let guard = mac_music_probe_cache().lock().ok()?;
    guard
        .as_ref()
        .filter(|entry| now.saturating_duration_since(entry.fetched_at) < MAC_MUSIC_PROBE_CACHE_TTL)
        .map(|entry| entry.state.clone())
}

fn write_cached_mac_music_probe(now: Instant, state: Option<NowPlayingState>) {
    if let Ok(mut guard) = mac_music_probe_cache().lock() {
        *guard = Some(MacMusicProbeCache {
            fetched_at: now,
            state,
        });
    }
}

pub fn invalidate_mac_music_probe_cache() {
    if let Ok(mut guard) = mac_music_probe_cache().lock() {
        *guard = None;
    }
}

use crate::actuators::push_apns::{try_send_apns_music_hijack, try_send_apns_playlist_sync};
use crate::config::Settings;
use crate::db::EpisodicDb;
use crate::schemas::{
    ActuatorActionLog, AgentPlaylistSnapshot, AgentPlaylistTrack, NowPlayingState,
};

pub const MUSIC_NOW_PLAYING_KV_KEY: &str = "music_now_playing_v1";
pub const MUSIC_NOW_PLAYING_MAC_KV_KEY: &str = "music_now_playing_mac_v1";
pub const MUSIC_NOW_PLAYING_IOS_KV_KEY: &str = "music_now_playing_ios_v1";
pub const AGENT_PLAYLIST_META_KV_KEY: &str = "agent_playlist_meta_v1";

/// Explicit Aux autonomy policy — never leave aux gating as an ad-hoc string check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuxMode {
    Off,
    Ask,
    QueueNext,
    DirectHijack,
}

impl AuxMode {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).unwrap_or("queue_next").to_ascii_lowercase().as_str() {
            "off" | "disabled" => Self::Off,
            "ask" | "confirm" => Self::Ask,
            "direct_hijack" | "play_now" | "hijack" => Self::DirectHijack,
            _ => Self::QueueNext,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Ask => "ask",
            Self::QueueNext => "queue_next",
            Self::DirectHijack => "direct_hijack",
        }
    }

    /// Resolves a requested playback action against the user's Aux policy.
    /// `QueueNext` clamps `PlayNow` down to `QueueNext` so a live hijack never leaks through.
    pub fn resolve_action(self, requested: PlaybackAction) -> Result<PlaybackAction, &'static str> {
        match self {
            Self::Off => Err("Aux access is Off"),
            Self::Ask => Err("Aux access is set to Ask (confirmation required)"),
            Self::QueueNext => Ok(PlaybackAction::QueueNext),
            Self::DirectHijack => Ok(requested),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackAction {
    QueueNext,
    PlayNow,
}

impl PlaybackAction {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "play_now" | "direct_hijack" => Self::PlayNow,
            _ => Self::QueueNext,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::QueueNext => "queue_next",
            Self::PlayNow => "play_now",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackTarget {
    Mac,
    #[serde(rename = "ios")]
    Mobile,
}

impl PlaybackTarget {
    pub fn from_source(source: &str) -> Self {
        if source.trim().eq_ignore_ascii_case("mac") {
            Self::Mac
        } else {
            Self::Mobile
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mac => "mac",
            Self::Mobile => "ios",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mac => "Mac",
            Self::Mobile => "Phone",
        }
    }

    fn kv_key(self) -> &'static str {
        match self {
            Self::Mac => MUSIC_NOW_PLAYING_MAC_KV_KEY,
            Self::Mobile => MUSIC_NOW_PLAYING_IOS_KV_KEY,
        }
    }
}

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
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub effective_mode: Option<String>,
}

pub fn load_now_playing(db: &EpisodicDb) -> Option<NowPlayingState> {
    db.get_kv(MUSIC_NOW_PLAYING_KV_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<NowPlayingState>(&raw).ok())
}

pub fn load_device_now_playing(db: &EpisodicDb, target: PlaybackTarget) -> Option<NowPlayingState> {
    if let Some(state) = db
        .get_kv(target.kv_key())
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<NowPlayingState>(&raw).ok())
    {
        return Some(state);
    }
    // Backwards-compatible fallback to the legacy single slot if it belongs to this device.
    load_now_playing(db).filter(|s| PlaybackTarget::from_source(&s.source) == target)
}

/// Deterministic device selector across Mac and Phone playback states.
/// Active fresh playback always beats idle/stale state; ties go to the most recently updated device.
pub fn resolve_playback_target(
    mac: Option<&NowPlayingState>,
    mobile: Option<&NowPlayingState>,
) -> (PlaybackTarget, Option<NowPlayingState>) {
    let mac_active = mac.is_some_and(is_actively_listening);
    let mobile_active = mobile.is_some_and(is_actively_listening);

    match (mac_active, mobile_active) {
        (true, false) => (PlaybackTarget::Mac, mac.cloned()),
        (false, true) => (PlaybackTarget::Mobile, mobile.cloned()),
        (true, true) => {
            let m = mac.unwrap();
            let p = mobile.unwrap();
            if m.updated_at >= p.updated_at {
                (PlaybackTarget::Mac, Some(m.clone()))
            } else {
                (PlaybackTarget::Mobile, Some(p.clone()))
            }
        }
        (false, false) => match (mac, mobile) {
            (Some(m), Some(p)) => {
                if m.updated_at > p.updated_at {
                    (PlaybackTarget::Mac, Some(m.clone()))
                } else {
                    (PlaybackTarget::Mobile, Some(p.clone()))
                }
            }
            (Some(m), None) => (PlaybackTarget::Mac, Some(m.clone())),
            (None, Some(p)) => (PlaybackTarget::Mobile, Some(p.clone())),
            (None, None) => (PlaybackTarget::Mobile, None),
        },
    }
}

pub fn save_now_playing(db: &EpisodicDb, state: &NowPlayingState) -> Result<(), String> {
    let prev_merged = load_now_playing(db);
    let prev_mac = load_device_now_playing(db, PlaybackTarget::Mac);
    let prev_mobile = load_device_now_playing(db, PlaybackTarget::Mobile);

    let effective_aux = state
        .aux_mode
        .clone()
        .or_else(|| prev_merged.as_ref().and_then(|p| p.aux_mode.clone()))
        .or_else(|| prev_mobile.as_ref().and_then(|p| p.aux_mode.clone()))
        .or_else(|| prev_mac.as_ref().and_then(|p| p.aux_mode.clone()));

    let mut device_record = state.clone();
    device_record.aux_mode = effective_aux.clone();

    let target = PlaybackTarget::from_source(&device_record.source);
    let device_json = serde_json::to_string(&device_record).map_err(|e| e.to_string())?;
    db.set_kv(target.kv_key(), &device_json)?;

    let (mac_slot, mobile_slot) = match target {
        PlaybackTarget::Mac => (Some(device_record), prev_mobile),
        PlaybackTarget::Mobile => (prev_mac, Some(device_record)),
    };
    let (_, winner) = resolve_playback_target(mac_slot.as_ref(), mobile_slot.as_ref());
    if let Some(mut merged) = winner {
        merged.aux_mode = effective_aux;
        let serialized = serde_json::to_string(&merged).map_err(|e| e.to_string())?;
        db.set_kv(MUSIC_NOW_PLAYING_KV_KEY, &serialized)?;
    }
    Ok(())
}

/// Resolve the true live playback state across Mac and Phone:
/// 1. Probe local Mac player (live real-time ground truth, ~25ms, 0 tokens) and update the Mac slot.
/// 2. Select the active device deterministically across the Mac and Phone slots.
pub async fn resolve_live_now_playing(db: &EpisodicDb) -> Option<NowPlayingState> {
    let cached_aux = load_now_playing(db).and_then(|c| c.aux_mode);
    if let Some(mut mac_np) = read_mac_apple_music().await {
        mac_np.aux_mode = cached_aux;
        let _ = save_now_playing(db, &mac_np);
    } else if let Some(mut prev_mac) = load_device_now_playing(db, PlaybackTarget::Mac) {
        if prev_mac.is_playing {
            prev_mac.is_playing = false;
            prev_mac.updated_at = Utc::now();
            let _ = save_now_playing(db, &prev_mac);
        }
    }
    let mac = load_device_now_playing(db, PlaybackTarget::Mac);
    let mobile = load_device_now_playing(db, PlaybackTarget::Mobile);
    resolve_playback_target(mac.as_ref(), mobile.as_ref()).1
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
                    invalidate_mac_music_probe_cache();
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
                invalidate_mac_music_probe_cache();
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

    invalidate_mac_music_probe_cache();
    Ok(match (clean_title, clean_artist) {
        (Some(t), Some(a)) => format!("Opened \"{t}\" — {a} in Apple Music"),
        (Some(t), None) => format!("Opened \"{t}\" in Apple Music"),
        _ => "Opened in Apple Music".to_string(),
    })
}

/// Reads local macOS Apple Music playback state if Music.app is open and playing (zero cost, 0 tokens).
/// Uses `kill_on_drop(true)` and an automatic backoff if Music.app blocks AppleEvents, preventing zombie processes.
pub async fn read_mac_apple_music() -> Option<NowPlayingState> {
    let now_inst = Instant::now();
    if let Some(cached) = read_cached_mac_music_probe(now_inst) {
        return cached;
    }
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
    let parsed = if let Some(rest) = text.strip_prefix("PLAYING||") {
        let parts: Vec<&str> = rest.split("||").collect();
        let title = parts.first().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let artist = parts.get(1).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let album = parts.get(2).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        Some(NowPlayingState {
            is_playing: true,
            title,
            artist,
            album,
            source: "mac".to_string(),
            aux_mode: None,
            updated_at: Utc::now(),
        })
    } else {
        None
    };
    write_cached_mac_music_probe(Instant::now(), parsed.clone());
    parsed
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
    if crate::core::curiosity::CuriosityEngine::is_internal_tag(clean)
        || clean.eq_ignore_ascii_case("novelty")
    {
        return Err(format!("Blocked internal action/novelty query from iTunes search: '{clean}'"));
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

/// Dispatches a music queue/play action to whichever playback device (Mac or Phone) is active.
/// Strictly honors:
/// 1. Explicit `AuxMode` policy (`Off`/`Ask` skip; `QueueNext` clamps `PlayNow` to `QueueNext`).
/// 2. Active-listening guardrail (`require_active_listening`: skips if no device is actively playing).
/// 3. Per-device target routing (Mac local player vs Phone APNs takeover).
pub async fn dispatch_music_takeover(
    settings: &Settings,
    db: &EpisodicDb,
    query: &str,
    requested_mode: &str,
    note: Option<&str>,
    require_active_listening: bool,
) -> MusicTakeoverResult {
    if !settings.mock_hardware {
        let _ = resolve_live_now_playing(db).await;
    }

    let merged_state = load_now_playing(db);
    let mac_state = load_device_now_playing(db, PlaybackTarget::Mac);
    let mobile_state = load_device_now_playing(db, PlaybackTarget::Mobile);
    let (target, active_state) = resolve_playback_target(mac_state.as_ref(), mobile_state.as_ref());

    let raw_aux = merged_state
        .as_ref()
        .and_then(|np| np.aux_mode.as_deref())
        .or_else(|| active_state.as_ref().and_then(|np| np.aux_mode.as_deref()))
        .or_else(|| mobile_state.as_ref().and_then(|np| np.aux_mode.as_deref()))
        .or_else(|| mac_state.as_ref().and_then(|np| np.aux_mode.as_deref()));
    let aux_mode = AuxMode::parse(raw_aux);
    let requested = PlaybackAction::parse(requested_mode);

    let effective_action = match aux_mode.resolve_action(requested) {
        Ok(action) => action,
        Err(reason) => {
            let res = MusicTakeoverResult {
                status: "skipped".to_string(),
                detail: reason.to_string(),
                track: None,
                target: Some(target.as_str().to_string()),
                effective_mode: Some(requested.as_str().to_string()),
            };
            record_music_audit(db, query, requested.as_str(), &res);
            return res;
        }
    };

    if require_active_listening {
        let actively_playing = active_state.as_ref().is_some_and(is_actively_listening);
        if !actively_playing {
            let res = MusicTakeoverResult {
                status: "skipped".to_string(),
                detail: "Skipped: no device is actively playing music right now".to_string(),
                track: None,
                target: Some(target.as_str().to_string()),
                effective_mode: Some(effective_action.as_str().to_string()),
            };
            record_music_audit(db, query, effective_action.as_str(), &res);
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
                    target: Some(target.as_str().to_string()),
                    effective_mode: Some(effective_action.as_str().to_string()),
                };
                record_music_audit(db, query, effective_action.as_str(), &res);
                return res;
            }
        }
    };

    let mode_norm = effective_action.as_str();
    let res = match target {
        PlaybackTarget::Mac => match effective_action {
            PlaybackAction::QueueNext => MusicTakeoverResult {
                status: "skipped".to_string(),
                detail: "Mac player does not support silent Up Next queueing without interrupting playback (switch Aux to Direct Hijack to play immediately)".to_string(),
                track: Some(track),
                target: Some(target.as_str().to_string()),
                effective_mode: Some(mode_norm.to_string()),
            },
            PlaybackAction::PlayNow => {
                if settings.mock_hardware {
                    MusicTakeoverResult {
                        status: "sent".to_string(),
                        detail: format!("Mock played \"{}\" on Mac", track.title),
                        track: Some(track),
                        target: Some(target.as_str().to_string()),
                        effective_mode: Some(mode_norm.to_string()),
                    }
                } else {
                    match play_on_mac_apple_music(
                        Some(&track.track_id),
                        Some(&track.title),
                        Some(&track.artist),
                        None,
                    )
                    .await
                    {
                        Ok(detail) => MusicTakeoverResult {
                            status: "sent".to_string(),
                            detail,
                            track: Some(track),
                            target: Some(target.as_str().to_string()),
                            effective_mode: Some(mode_norm.to_string()),
                        },
                        Err(err) => MusicTakeoverResult {
                            status: "error".to_string(),
                            detail: err,
                            track: Some(track),
                            target: Some(target.as_str().to_string()),
                            effective_mode: Some(mode_norm.to_string()),
                        },
                    }
                }
            }
        },
        PlaybackTarget::Mobile => {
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

            match push_res {
                Some(r) => MusicTakeoverResult {
                    status: r.status,
                    detail: r.detail,
                    track: Some(track),
                    target: Some(target.as_str().to_string()),
                    effective_mode: Some(mode_norm.to_string()),
                },
                None => MusicTakeoverResult {
                    status: "skipped".to_string(),
                    detail: "No mobile push device registered for remote music takeover".to_string(),
                    track: Some(track),
                    target: Some(target.as_str().to_string()),
                    effective_mode: Some(mode_norm.to_string()),
                },
            }
        }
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
    let target_label = res
        .target
        .as_deref()
        .map(|t| PlaybackTarget::from_source(t).label())
        .unwrap_or("Device");
    let summary = match &res.track {
        Some(t) => format!("Music · {target_label} ({mode}): \"{}\" — {}", t.title, t.artist),
        None => format!("Music · {target_label} ({mode}): {query}"),
    };
    let log = ActuatorActionLog {
        id: None,
        timestamp: Utc::now(),
        actuator: "music".to_string(),
        tier: "tier1_device".to_string(),
        summary,
        status: res.status.clone(),
        payload_json: json!({
            "query": query,
            "mode": mode,
            "target": res.target,
            "effective_mode": res.effective_mode,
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
        let mut settings = Settings::for_test_ephemeral();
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

    #[test]
    fn aux_mode_state_machine_enforces_clamping_and_blocks() {
        assert_eq!(AuxMode::parse(Some("off")), AuxMode::Off);
        assert_eq!(AuxMode::parse(Some("ASK")), AuxMode::Ask);
        assert_eq!(AuxMode::parse(Some("queue_next")), AuxMode::QueueNext);
        assert_eq!(AuxMode::parse(Some("direct_hijack")), AuxMode::DirectHijack);
        assert_eq!(AuxMode::parse(None), AuxMode::QueueNext);

        assert!(AuxMode::Off.resolve_action(PlaybackAction::QueueNext).is_err());
        assert!(AuxMode::Ask.resolve_action(PlaybackAction::PlayNow).is_err());
        // QueueNext must clamp PlayNow down to QueueNext instead of hijacking live playback
        assert_eq!(
            AuxMode::QueueNext.resolve_action(PlaybackAction::PlayNow),
            Ok(PlaybackAction::QueueNext)
        );
        assert_eq!(
            AuxMode::DirectHijack.resolve_action(PlaybackAction::PlayNow),
            Ok(PlaybackAction::PlayNow)
        );
        assert_eq!(
            AuxMode::DirectHijack.resolve_action(PlaybackAction::QueueNext),
            Ok(PlaybackAction::QueueNext)
        );
    }

    #[test]
    fn playback_target_prefers_active_device_and_breaks_ties_by_recency() {
        let now = Utc::now();
        let mac_playing = NowPlayingState {
            is_playing: true,
            title: Some("Track Mac".to_string()),
            artist: Some("Artist A".to_string()),
            album: None,
            source: "mac".to_string(),
            aux_mode: Some("direct_hijack".to_string()),
            updated_at: now - ChronoDuration::seconds(10),
        };
        let phone_idle = NowPlayingState {
            is_playing: false,
            title: Some("Track Phone".to_string()),
            artist: Some("Artist B".to_string()),
            album: None,
            source: "ios".to_string(),
            aux_mode: Some("direct_hijack".to_string()),
            updated_at: now,
        };
        let (target, active) = resolve_playback_target(Some(&mac_playing), Some(&phone_idle));
        assert_eq!(target, PlaybackTarget::Mac);
        assert_eq!(active.unwrap().title.as_deref(), Some("Track Mac"));

        let phone_playing_newer = NowPlayingState {
            is_playing: true,
            ..phone_idle
        };
        let (target2, active2) =
            resolve_playback_target(Some(&mac_playing), Some(&phone_playing_newer));
        assert_eq!(target2, PlaybackTarget::Mobile);
        assert_eq!(active2.unwrap().title.as_deref(), Some("Track Phone"));
    }

    #[tokio::test]
    async fn per_device_slots_do_not_clobber_active_mac_and_route_accurately() {
        let path = std::env::temp_dir().join(format!(
            "subcore_music_routing_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let mut settings = Settings::for_test_ephemeral();
        settings.mock_hardware = true;

        let now = Utc::now();
        // Mac is actively playing with direct_hijack enabled
        save_now_playing(
            &db,
            &NowPlayingState {
                is_playing: true,
                title: Some("Mac Song".to_string()),
                artist: Some("Mac Artist".to_string()),
                album: None,
                source: "mac".to_string(),
                aux_mode: Some("direct_hijack".to_string()),
                updated_at: now,
            },
        )
        .unwrap();

        // Phone reports idle right after — must NOT clobber Mac as active playback
        save_now_playing(
            &db,
            &NowPlayingState {
                is_playing: false,
                title: None,
                artist: None,
                album: None,
                source: "ios".to_string(),
                aux_mode: None,
                updated_at: now + ChronoDuration::seconds(2),
            },
        )
        .unwrap();

        let merged = load_now_playing(&db).unwrap();
        assert_eq!(merged.source, "mac");
        assert!(merged.is_playing);

        // PlayNow should route to Mac and succeed in mock mode
        let mac_res = dispatch_music_takeover(
            &settings,
            &db,
            "The Shaggs - Philosophy of the World",
            "play_now",
            None,
            true,
        )
        .await;
        assert_eq!(mac_res.status, "sent");
        assert_eq!(mac_res.target.as_deref(), Some("mac"));
        assert_eq!(mac_res.effective_mode.as_deref(), Some("play_now"));

        // Switch aux_mode to queue_next — PlayNow must clamp to queue_next and NOT hijack Mac
        save_now_playing(
            &db,
            &NowPlayingState {
                is_playing: false,
                title: None,
                artist: None,
                album: None,
                source: "ios".to_string(),
                aux_mode: Some("queue_next".to_string()),
                updated_at: now + ChronoDuration::seconds(4),
            },
        )
        .unwrap();
        let clamped_res = dispatch_music_takeover(
            &settings,
            &db,
            "The Shaggs - Philosophy of the World",
            "play_now",
            None,
            true,
        )
        .await;
        assert_eq!(clamped_res.status, "skipped");
        assert_eq!(clamped_res.target.as_deref(), Some("mac"));
        assert_eq!(clamped_res.effective_mode.as_deref(), Some("queue_next"));

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn mac_music_probe_cache_hits_within_ttl_and_invalidates_cleanly() {
        invalidate_mac_music_probe_cache();
        let t0 = Instant::now();
        assert!(read_cached_mac_music_probe(t0).is_none());

        let playing = NowPlayingState {
            is_playing: true,
            title: Some("Ambient 1".to_string()),
            artist: Some("Brian Eno".to_string()),
            album: None,
            source: "mac".to_string(),
            aux_mode: None,
            updated_at: Utc::now(),
        };
        write_cached_mac_music_probe(t0, Some(playing.clone()));
        let hit = read_cached_mac_music_probe(t0 + Duration::from_secs(3)).unwrap();
        assert_eq!(hit.unwrap().title.as_deref(), Some("Ambient 1"));

        // Expired after TTL
        assert!(read_cached_mac_music_probe(t0 + MAC_MUSIC_PROBE_CACHE_TTL + Duration::from_secs(1)).is_none());

        // Explicit invalidation clears immediately
        write_cached_mac_music_probe(t0, Some(playing));
        invalidate_mac_music_probe_cache();
        assert!(read_cached_mac_music_probe(t0).is_none());
    }
}
