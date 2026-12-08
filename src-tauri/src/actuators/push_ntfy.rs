use std::time::Duration;

use crate::config::Settings;

pub struct PushDeliveryResult {
    pub status: String,
    pub detail: String,
}

/// Sends a real-time push notification to iPhone via ntfy (`NTFY_TOPIC_URL`).
/// Works with ntfy.sh or any self-hosted ntfy server over Tailscale.
pub async fn send_ntfy_push(
    settings: &Settings,
    title: &str,
    body: &str,
    priority: u8,
    tags: &[String],
) -> PushDeliveryResult {
    let Some(topic_url) = settings.ntfy_topic_url.as_deref() else {
        if settings.mock_hardware {
            return PushDeliveryResult {
                status: "simulated".to_string(),
                detail: format!("Simulated iPhone push: {title}"),
            };
        }
        return PushDeliveryResult {
            status: "skipped".to_string(),
            detail: "NTFY_TOPIC_URL not configured".to_string(),
        };
    };

    if settings.mock_hardware {
        return PushDeliveryResult {
            status: "simulated".to_string(),
            detail: format!("Simulated ntfy push to {topic_url}: {title}"),
        };
    }

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            return PushDeliveryResult {
                status: "error".to_string(),
                detail: format!("HTTP client build failed: {err}"),
            };
        }
    };

    let prio = priority.clamp(1, 5).to_string();
    let mut req = client
        .post(topic_url)
        .header("Title", title)
        .header("Priority", prio)
        .body(body.to_string());

    if !tags.is_empty() {
        req = req.header("Tags", tags.join(","));
    }
    if let Some(tok) = settings.ntfy_token.as_deref() {
        req = req.bearer_auth(tok);
    }

    match req.send().await {
        Ok(resp) if resp.status().is_success() => PushDeliveryResult {
            status: "executed".to_string(),
            detail: format!("Delivered iPhone push ({}): {title}", resp.status().as_u16()),
        },
        Ok(resp) => PushDeliveryResult {
            status: "error".to_string(),
            detail: format!("ntfy returned HTTP {}", resp.status().as_u16()),
        },
        Err(err) => PushDeliveryResult {
            status: "error".to_string(),
            detail: format!("ntfy push failed: {err}"),
        },
    }
}
