use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::net::UdpSocket;
use tokio::time::timeout;

use crate::config::Settings;
use crate::schemas::TelemetryTick;

const WIZ_UDP_PORT: u16 = 38899;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WizSceneResult {
    pub status: String,
    pub brightness: i64,
    pub colortemp: i64,
    pub updated_bulbs: Vec<String>,
    pub failed_bulbs: Vec<String>,
}

async fn send_udp_json(ip: &str, payload: &Value) -> Result<Value, String> {
    let socket = UdpSocket::bind("0.0.0.0:0")
        .await
        .map_err(|e| e.to_string())?;
    let addr = format!("{ip}:{WIZ_UDP_PORT}");
    let bytes = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    socket
        .send_to(&bytes, &addr)
        .await
        .map_err(|e| e.to_string())?;

    let mut buf = [0u8; 2048];
    let (len, _) = timeout(Duration::from_secs(2), socket.recv_from(&mut buf))
        .await
        .map_err(|_| "UDP timeout".to_string())?
        .map_err(|e| e.to_string())?;

    serde_json::from_slice(&buf[..len]).map_err(|e| e.to_string())
}

pub async fn read_wiz_state(settings: &Settings) -> TelemetryTick {
    let mut tick = TelemetryTick::empty("wiz");
    if settings.mock_hardware {
        tick.wiz_power_on = Some(true);
        tick.wiz_brightness = Some(180);
        tick.wiz_color_temp = Some(3200);
        return tick;
    }
    if settings.wiz_bulb_ips.is_empty() {
        return tick;
    }

    let req = json!({ "method": "getPilot", "params": {} });
    let mut any_on = false;
    let mut got_power = false;
    let mut brightness_vals: Vec<i64> = Vec::new();
    let mut temp_vals: Vec<i64> = Vec::new();

    for ip in &settings.wiz_bulb_ips {
        if let Ok(resp) = send_udp_json(ip, &req).await {
            if let Some(res) = resp.get("result") {
                if let Some(state) = res.get("state").and_then(|v| v.as_bool()) {
                    got_power = true;
                    if state {
                        any_on = true;
                    }
                }
                if let Some(dim) = res.get("dimming").and_then(|v| v.as_i64()) {
                    // WiZ dimming is 10..100, scale to 0..255
                    brightness_vals.push(((dim.clamp(10, 100) as f64) * 2.55).round() as i64);
                }
                if let Some(temp) = res.get("temp").and_then(|v| v.as_i64()) {
                    temp_vals.push(temp.clamp(2200, 6500));
                }
            }
        }
    }

    if got_power {
        tick.wiz_power_on = Some(any_on);
    }
    if !brightness_vals.is_empty() {
        let sum: i64 = brightness_vals.iter().sum();
        tick.wiz_brightness = Some(sum / (brightness_vals.len() as i64));
    }
    if !temp_vals.is_empty() {
        let sum: i64 = temp_vals.iter().sum();
        tick.wiz_color_temp = Some(sum / (temp_vals.len() as i64));
    }
    tick
}

pub async fn set_wiz_scene(
    settings: &Settings,
    brightness: i64,
    colortemp: i64,
) -> WizSceneResult {
    let br = brightness.clamp(10, 255);
    let ct = colortemp.clamp(2200, 6500);

    if settings.mock_hardware {
        return WizSceneResult {
            status: "ok".to_string(),
            brightness: br,
            colortemp: ct,
            updated_bulbs: vec!["mock-wiz".to_string()],
            failed_bulbs: vec![],
        };
    }

    if settings.wiz_bulb_ips.is_empty() {
        return WizSceneResult {
            status: "skipped_no_bulbs".to_string(),
            brightness: br,
            colortemp: ct,
            updated_bulbs: vec![],
            failed_bulbs: vec![],
        };
    }

    let dimming = ((br as f64 / 255.0) * 100.0).round().clamp(10.0, 100.0) as i64;
    let req = json!({
        "method": "setPilot",
        "params": {
            "state": true,
            "dimming": dimming,
            "temp": ct
        }
    });

    let mut updated = Vec::new();
    let mut failed = Vec::new();
    for ip in &settings.wiz_bulb_ips {
        match send_udp_json(ip, &req).await {
            Ok(_) => updated.push(ip.clone()),
            Err(_) => failed.push(ip.clone()),
        }
    }

    WizSceneResult {
        status: if !updated.is_empty() {
            "ok".to_string()
        } else {
            "unreachable".to_string()
        },
        brightness: br,
        colortemp: ct,
        updated_bulbs: updated,
        failed_bulbs: failed,
    }
}
