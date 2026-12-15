use std::fs;
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{DateTime, Utc};
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::DecodePrivateKey;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::actuators::push_ntfy::PushDeliveryResult;
use crate::config::Settings;
use crate::db::EpisodicDb;

pub const APNS_DEVICES_KV_KEY: &str = "apns_devices_v1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApnsDeviceRecord {
    pub device_token: String,
    /// "sandbox" (Xcode direct install / debug) or "production" (TestFlight / App Store).
    pub environment: String,
    #[serde(default)]
    pub device_name: Option<String>,
    pub updated_at: DateTime<Utc>,
}

pub fn is_apns_configured(settings: &Settings) -> bool {
    settings.apns_key_path.is_some()
        && settings.apns_key_id.is_some()
        && settings.apns_team_id.is_some()
        && !settings.apns_bundle_id.trim().is_empty()
}

pub fn load_apns_devices(db: &EpisodicDb) -> Vec<ApnsDeviceRecord> {
    db.get_kv(APNS_DEVICES_KV_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<ApnsDeviceRecord>>(&raw).ok())
        .unwrap_or_default()
}

fn save_apns_devices(db: &EpisodicDb, devices: &[ApnsDeviceRecord]) -> Result<(), String> {
    let serialized = serde_json::to_string(devices).map_err(|e| e.to_string())?;
    db.set_kv(APNS_DEVICES_KV_KEY, &serialized)
}

pub fn register_apns_device(
    db: &EpisodicDb,
    raw_token: &str,
    environment: Option<&str>,
    device_name: Option<&str>,
) -> Result<Vec<ApnsDeviceRecord>, String> {
    let clean_token: String = raw_token
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_lowercase();

    if clean_token.len() < 32 {
        return Err("Invalid APNs device token (expected hex string >= 32 chars)".to_string());
    }

    let env_norm = match environment.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("production") | Some("prod") => "production".to_string(),
        _ => "sandbox".to_string(),
    };

    let clean_name = device_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(64).collect::<String>());

    let mut devices = load_apns_devices(db);
    devices.retain(|d| d.device_token != clean_token);
    devices.insert(
        0,
        ApnsDeviceRecord {
            device_token: clean_token,
            environment: env_norm,
            device_name: clean_name,
            updated_at: Utc::now(),
        },
    );
    devices.truncate(8);
    save_apns_devices(db, &devices)?;
    Ok(devices)
}

pub fn build_apns_jwt_from_pem(
    pem: &str,
    key_id: &str,
    team_id: &str,
    issued_at_unix: i64,
) -> Result<String, String> {
    let signing_key = SigningKey::from_pkcs8_pem(pem)
        .map_err(|e| format!("Failed to parse APNs .p8 PKCS#8 private key: {e}"))?;

    let header = json!({
        "alg": "ES256",
        "kid": key_id,
    });
    let claims = json!({
        "iss": team_id,
        "iat": issued_at_unix,
    });

    let header_b64 = URL_SAFE_NO_PAD.encode(header.to_string().as_bytes());
    let claims_b64 = URL_SAFE_NO_PAD.encode(claims.to_string().as_bytes());
    let signing_input = format!("{header_b64}.{claims_b64}");

    let signature: Signature = signing_key.sign(signing_input.as_bytes());
    let sig_b64 = URL_SAFE_NO_PAD.encode(signature.to_bytes());
    Ok(format!("{signing_input}.{sig_b64}"))
}

fn apns_host(environment: &str) -> &'static str {
    if environment.eq_ignore_ascii_case("production") {
        "https://api.push.apple.com"
    } else {
        "https://api.sandbox.push.apple.com"
    }
}

fn opposite_env(environment: &str) -> &'static str {
    if environment.eq_ignore_ascii_case("production") {
        "sandbox"
    } else {
        "production"
    }
}

async fn post_apns_once(
    client: &reqwest::Client,
    environment: &str,
    device_token: &str,
    jwt: &str,
    bundle_id: &str,
    push_type: &str,
    priority: &str,
    payload: &serde_json::Value,
) -> Result<(u16, String), String> {
    let url = format!("{}/3/device/{device_token}", apns_host(environment));
    let resp = client
        .post(&url)
        .header("authorization", format!("bearer {jwt}"))
        .header("apns-topic", bundle_id)
        .header("apns-push-type", push_type)
        .header("apns-priority", priority)
        .json(payload)
        .send()
        .await
        .map_err(|e| format!("APNs HTTP/2 request failed: {e}"))?;

    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    Ok((status, body))
}

/// Low-level APNs sender for custom payloads (alert pushes, interactive music hijack pushes,
/// or silent `content-available: 1` background polls).
pub async fn try_send_apns_custom_payload(
    settings: &Settings,
    db: &EpisodicDb,
    push_type: &str,
    priority: &str,
    payload: serde_json::Value,
    summary_label: &str,
) -> Option<PushDeliveryResult> {
    if !is_apns_configured(settings) {
        return None;
    }

    let mut devices = load_apns_devices(db);
    if devices.is_empty() {
        return None;
    }

    if settings.mock_hardware {
        return Some(PushDeliveryResult {
            status: "simulated".to_string(),
            detail: format!(
                "Simulated native iOS APNs ({push_type}) to {} device(s): {summary_label}",
                devices.len()
            ),
        });
    }

    let key_path = settings.apns_key_path.as_ref()?;
    let key_id = settings.apns_key_id.as_deref()?;
    let team_id = settings.apns_team_id.as_deref()?;

    let pem = match fs::read_to_string(key_path) {
        Ok(p) => p,
        Err(err) => {
            return Some(PushDeliveryResult {
                status: "error".to_string(),
                detail: format!("Could not read APNs key at {}: {err}", key_path.display()),
            });
        }
    };

    let jwt = match build_apns_jwt_from_pem(&pem, key_id, team_id, Utc::now().timestamp()) {
        Ok(tok) => tok,
        Err(err) => {
            return Some(PushDeliveryResult {
                status: "error".to_string(),
                detail: err,
            });
        }
    };

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            return Some(PushDeliveryResult {
                status: "error".to_string(),
                detail: format!("APNs client build failed: {err}"),
            });
        }
    };

    let mut delivered = 0usize;
    let mut last_error: Option<String> = None;
    let mut mutated_devices = false;
    let mut dead_tokens: Vec<String> = Vec::new();

    for device in &mut devices {
        match post_apns_once(
            &client,
            &device.environment,
            &device.device_token,
            &jwt,
            &settings.apns_bundle_id,
            push_type,
            priority,
            &payload,
        )
        .await
        {
            Ok((200..=299, _)) => {
                delivered += 1;
            }
            Ok((status, ref text))
                if (status == 400 || status == 403)
                    && (text.contains("BadDeviceToken")
                        || text.contains("BadEnvironmentKeyInToken")) =>
            {
                let alt_env = opposite_env(&device.environment);
                match post_apns_once(
                    &client,
                    alt_env,
                    &device.device_token,
                    &jwt,
                    &settings.apns_bundle_id,
                    push_type,
                    priority,
                    &payload,
                )
                .await
                {
                    Ok((200..=299, _)) => {
                        delivered += 1;
                        device.environment = alt_env.to_string();
                        device.updated_at = Utc::now();
                        mutated_devices = true;
                    }
                    Ok((status, alt_text)) => {
                        last_error = Some(format!(
                            "APNs HTTP {status} ({alt_env}): {}",
                            alt_text.trim()
                        ));
                    }
                    Err(e) => last_error = Some(e),
                }
            }
            Ok((410, _)) => {
                dead_tokens.push(device.device_token.clone());
                mutated_devices = true;
                last_error = Some("APNs token unregistered (410) — pruned".to_string());
            }
            Ok((status, text)) => {
                last_error = Some(format!(
                    "APNs HTTP {status} ({}): {}",
                    device.environment,
                    text.trim()
                ));
            }
            Err(e) => {
                last_error = Some(e);
            }
        }
    }

    if mutated_devices {
        if !dead_tokens.is_empty() {
            devices.retain(|d| !dead_tokens.contains(&d.device_token));
        }
        let _ = save_apns_devices(db, &devices);
    }

    if delivered > 0 {
        Some(PushDeliveryResult {
            status: "executed".to_string(),
            detail: format!("Delivered native iOS APNs ({push_type}) to {delivered} device(s): {summary_label}"),
        })
    } else {
        Some(PushDeliveryResult {
            status: "error".to_string(),
            detail: last_error.unwrap_or_else(|| "APNs delivery failed".to_string()),
        })
    }
}

/// Sends a silent background APNs wakeup asking the iPhone to report its live Apple Music track.
pub async fn try_send_apns_silent_music_poll(
    settings: &Settings,
    db: &EpisodicDb,
) -> Option<PushDeliveryResult> {
    let payload = json!({
        "aps": {
            "content-available": 1
        },
        "subcore_kind": "music_poll"
    });
    try_send_apns_custom_payload(settings, db, "background", "5", payload, "music_poll").await
}

/// Sends a silent background APNs ping telling the iPhone to append new tracks to the agent's Apple Music playlist.
pub async fn try_send_apns_playlist_sync(
    settings: &Settings,
    db: &EpisodicDb,
    playlist_name: &str,
    track_ids: &[String],
) -> Option<PushDeliveryResult> {
    if track_ids.is_empty() {
        return None;
    }
    let payload = json!({
        "aps": {
            "content-available": 1
        },
        "subcore_kind": "playlist_sync",
        "playlist_name": playlist_name,
        "track_ids": track_ids,
    });
    try_send_apns_custom_payload(
        settings,
        db,
        "background",
        "5",
        payload,
        &format!("playlist_sync ({} track(s))", track_ids.len()),
    )
    .await
}

/// Sends an interactive + background-capable Apple Music takeover push to the iPhone.
#[allow(clippy::too_many_arguments)]
pub async fn try_send_apns_music_hijack(
    settings: &Settings,
    db: &EpisodicDb,
    agent_name: &str,
    track_id: &str,
    track_title: &str,
    track_artist: &str,
    requested_mode: &str,
    note: Option<&str>,
) -> Option<PushDeliveryResult> {
    let title = format!("{agent_name} · Aux");
    let verb = if requested_mode == "play_now" {
        "Swapping to"
    } else {
        "Up next:"
    };
    let body = match note.map(str::trim).filter(|s| !s.is_empty()) {
        Some(n) => format!("{verb} \"{track_title}\" by {track_artist} — {n}"),
        None => format!("{verb} \"{track_title}\" by {track_artist}"),
    };
    let payload = json!({
        "aps": {
            "alert": {
                "title": title,
                "body": body,
            },
            "sound": "default",
            "category": "SUBCORE_MUSIC_HIJACK",
            "content-available": 1,
            "interruption-level": "active",
        },
        "subcore_kind": "music_hijack",
        "track_id": track_id,
        "track_title": track_title,
        "track_artist": track_artist,
        "requested_mode": requested_mode,
    });
    try_send_apns_custom_payload(
        settings,
        db,
        "alert",
        "10",
        payload,
        &format!("{track_title} — {track_artist}"),
    )
    .await
}

/// Sends a native iOS push notification directly via Apple Push Notification service (APNs).
/// Returns `None` if APNs is not configured or no iOS device has registered a token yet,
/// allowing callers to gracefully fall back to `ntfy` if desired.
pub async fn try_send_apns_push(
    settings: &Settings,
    db: &EpisodicDb,
    title: &str,
    body: &str,
) -> Option<PushDeliveryResult> {
    try_send_apns_push_with_kind(settings, db, title, body, None).await
}

/// Build an APNs alert payload with optional `subcore_kind`, `agent_id`, and `room_id` routing metadata.
pub fn build_apns_alert_payload(
    title: &str, body: &str, kind: Option<&str>, agent_id: Option<&str>, room_id: Option<&str>,
) -> serde_json::Value {
    let mut payload = json!({
        "aps": {
            "alert": { "title": title, "body": body },
            "sound": "default",
            "interruption-level": "active",
        }
    });
    for (key, val) in [("subcore_kind", kind), ("agent_id", agent_id), ("room_id", room_id)] {
        if let Some(clean) = val.map(str::trim).filter(|s| !s.is_empty()) {
            payload[key] = json!(clean);
        }
    }
    payload
}

/// Sends an APNs alert notification with explicit `agent_id` / `room_id` routing fields.
pub async fn try_send_apns_push_routed(
    settings: &Settings, db: &EpisodicDb, title: &str, body: &str,
    kind: Option<&str>, agent_id: Option<&str>, room_id: Option<&str>,
) -> Option<PushDeliveryResult> {
    let payload = build_apns_alert_payload(title, body, kind, agent_id, room_id);
    try_send_apns_custom_payload(settings, db, "alert", "10", payload, title).await
}

/// Sends an APNs alert with optional `subcore_kind` and auto-attached `settings.agent_id`.
pub async fn try_send_apns_push_with_kind(
    settings: &Settings, db: &EpisodicDb, title: &str, body: &str, kind: Option<&str>,
) -> Option<PushDeliveryResult> {
    let agent_id = (!settings.agent_id.trim().is_empty()).then_some(settings.agent_id.as_str());
    try_send_apns_push_routed(settings, db, title, body, kind, agent_id, None).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::pkcs8::EncodePrivateKey;

    #[test]
    fn builds_valid_es256_apns_jwt() {
        let sk = SigningKey::from_bytes((&[7u8; 32]).into()).expect("test signing key");
        let pem = sk
            .to_pkcs8_pem(p256::pkcs8::LineEnding::LF)
            .expect("pkcs8 pem");
        let jwt = build_apns_jwt_from_pem(pem.as_str(), "TESTKEY123", "TEAMID1234", 1_700_000_000)
            .expect("jwt build");
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);

        let hdr: serde_json::Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).unwrap()).unwrap();
        let clm: serde_json::Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
        let sig = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();

        assert_eq!(hdr["alg"], "ES256");
        assert_eq!(hdr["kid"], "TESTKEY123");
        assert_eq!(clm["iss"], "TEAMID1234");
        assert_eq!(clm["iat"], 1_700_000_000);
        assert_eq!(sig.len(), 64);
    }

    #[test]
    fn registers_and_dedupes_apns_device_tokens() {
        let dir = std::env::temp_dir().join(format!("subcore_apns_test_{}", Utc::now().timestamp_nanos_opt().unwrap_or(0)));
        let db = EpisodicDb::open(&dir.join("test.db")).unwrap();

        let tok = "AABBCCDD00112233445566778899AABBCCDD00112233445566778899AABBCCDD";
        let list = register_apns_device(&db, tok, Some("sandbox"), Some("Test iPhone")).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].device_token, tok.to_ascii_lowercase());
        assert_eq!(list[0].environment, "sandbox");

        let list2 = register_apns_device(&db, tok, Some("production"), Some("Test iPhone")).unwrap();
        assert_eq!(list2.len(), 1);
        assert_eq!(list2[0].environment, "production");

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn apns_alert_payload_includes_agent_and_room_routing_metadata() {
        let dm = build_apns_alert_payload("Alpha", "hi", Some("chat_reply"), Some("alpha"), None);
        assert_eq!((&dm["subcore_kind"], &dm["agent_id"], dm.get("room_id")), (&json!("chat_reply"), &json!("alpha"), None));

        let room = build_apns_alert_payload("Design", "ready", Some("room_message"), Some("alpha"), Some("design-critique"));
        assert_eq!((&room["subcore_kind"], &room["agent_id"], &room["room_id"]), (&json!("room_message"), &json!("alpha"), &json!("design-critique")));

        let bare = build_apns_alert_payload("Note", "ping", None, Some("  "), Some(""));
        assert!(bare.get("subcore_kind").is_none() && bare.get("agent_id").is_none() && bare.get("room_id").is_none());
    }
}
