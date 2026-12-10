use std::time::Duration;

use serde_json::Value;

use crate::config::Settings;
use crate::cortex::apple_fm;

/// Pluggable **Local Small-Model Router** (macOS Apple ~3B FoundationModel OR Linux/Docker
/// OpenAI-compatible local server such as Ollama, `llama.cpp` server, or vLLM).
///
/// Keeps all Layer-2 subcortical reflex organs (Internal Monologue, Worldview Reframing Lens,
/// DMN wandering, and Quiet-Default Inner Impulses) 100% local and portable across macOS and
/// headless Linux containers by setting `SMALL_LLM_URL` + `SMALL_LLM_MODEL`.
pub struct SmallModel;

#[derive(Debug, Clone)]
pub struct WernickePerception {
    pub vec64: Vec<f32>,
    pub valence: f32,
    pub arousal: f32,
    pub critique_intensity: f32,
    pub warmth: f32,
}

impl SmallModel {
    /// Human-readable active small-model backend name for HarnessSelfModel & diagnostics.
    pub fn backend_label(settings: &Settings) -> String {
        let eff = settings.effective();
        if let Some(ref url) = eff.small_llm_url {
            format!("openai-compat ({} @ {})", eff.small_llm_model, url)
        } else if cfg!(target_os = "macos") {
            "apple-foundation-3b (on-device ANE)".to_string()
        } else {
            "unconfigured (set SMALL_LLM_URL for Linux headless reflex model)".to_string()
        }
    }

    /// Generate a short reflex response from the configured local small model (0 cloud tokens).
    /// Returns `(text, backend_name)`.
    pub async fn generate(
        settings: &Settings,
        prompt: &str,
        instructions: &str,
        timeout_sec: u64,
    ) -> Result<(String, String), String> {
        let eff = settings.effective();
        // 1. Cross-platform OpenAI-compatible local server (Ollama / llama.cpp / vLLM)
        if let Some(ref base_url) = eff.small_llm_url {
            let trimmed = base_url.trim().trim_end_matches('/');
            let endpoint = if trimmed.ends_with("/chat/completions") {
                trimmed.to_string()
            } else if trimmed.ends_with("/v1") {
                format!("{trimmed}/chat/completions")
            } else {
                format!("{trimmed}/v1/chat/completions")
            };

            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(timeout_sec.max(4)))
                .build()
                .map_err(|e| format!("small_model http client failed: {e}"))?;

            let mut req = client.post(&endpoint).json(&serde_json::json!({
                "model": eff.small_llm_model,
                "messages": [
                    { "role": "system", "content": instructions },
                    { "role": "user", "content": prompt }
                ],
                "temperature": 0.72,
                "top_p": 0.92,
                "repetition_penalty": 1.12,
                "max_tokens": 420,
                "stream": false
            }));
            if let Some(ref key) = eff.small_llm_api_key {
                req = req.bearer_auth(key);
            }

            let resp = req
                .send()
                .await
                .map_err(|e| format!("small_model request failed ({endpoint}): {e}"))?;
            if !resp.status().is_success() {
                let code = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(format!("small_model HTTP {code}: {body}"));
            }
            let json: Value = resp
                .json()
                .await
                .map_err(|e| format!("small_model json parse failed: {e}"))?;
            let content = json
                .pointer("/choices/0/message/content")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "small_model returned empty content".to_string())?;
            return Ok((
                content.to_string(),
                format!("local:{}", eff.small_llm_model),
            ));
        }

        // 2. macOS native on-device Apple ~3B FoundationModel
        let text = apple_fm::generate_with_apple_fm(prompt, instructions, timeout_sec).await?;
        Ok((text, "apple-fm-3b".to_string()))
    }

    /// Read-only **Wernicke Neural Encoder**: calls `POST /v1/wernicke/encode` on the local
    /// MLX latent server to project incoming text into Subcore's 64-D PatternFabric geometry
    /// plus social-subtext affect scores (critique/roast vs warmth). Returns `None` gracefully
    /// if no local latent server is running.
    pub async fn wernicke_encode(settings: &Settings, text: &str) -> Option<WernickePerception> {
        let eff = settings.effective();
        let base_url = eff.small_llm_url?;
        let trimmed = base_url.trim().trim_end_matches('/');
        let root = trimmed
            .strip_suffix("/chat/completions")
            .unwrap_or(trimmed)
            .strip_suffix("/v1")
            .unwrap_or(trimmed);
        let endpoint = format!("{root}/v1/wernicke/encode");

        let client = reqwest::Client::builder()
            .timeout(Duration::from_millis(1800))
            .build()
            .ok()?;
        let resp = client
            .post(&endpoint)
            .json(&serde_json::json!({ "text": text }))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let json: Value = resp.json().await.ok()?;
        let vec64: Vec<f32> = json
            .get("vec64")?
            .as_array()?
            .iter()
            .filter_map(|v| v.as_f64().map(|x| x as f32))
            .collect();
        if vec64.len() != 64 {
            return None;
        }
        let aff = json.get("affect");
        Some(WernickePerception {
            vec64,
            valence: aff.and_then(|a| a.get("valence")).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
            arousal: aff.and_then(|a| a.get("arousal")).and_then(|v| v.as_f64()).unwrap_or(0.4) as f32,
            critique_intensity: aff.and_then(|a| a.get("critique_intensity")).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
            warmth: aff.and_then(|a| a.get("warmth")).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
        })
    }

    /// Batch Wernicke neural encoding (`POST /v1/wernicke/encode_batch`) used to migrate all
    /// existing `PatternFabric` cells into the single unified 64-D neural Wernicke space.
    pub async fn wernicke_encode_batch(
        settings: &Settings,
        texts: &[String],
    ) -> Option<Vec<Vec<f32>>> {
        let eff = settings.effective();
        let base_url = eff.small_llm_url?;
        let trimmed = base_url.trim().trim_end_matches('/');
        let root = trimmed
            .strip_suffix("/chat/completions")
            .unwrap_or(trimmed)
            .strip_suffix("/v1")
            .unwrap_or(trimmed);
        let endpoint = format!("{root}/v1/wernicke/encode_batch");
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .ok()?;
        let resp = client
            .post(&endpoint)
            .json(&serde_json::json!({ "texts": texts }))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let json: Value = resp.json().await.ok()?;
        let arr = json.get("vecs")?.as_array()?;
        let mut out = Vec::with_capacity(arr.len());
        for row in arr {
            let v: Vec<f32> = row
                .as_array()?
                .iter()
                .filter_map(|x| x.as_f64().map(|f| f as f32))
                .collect();
            if v.len() != 64 {
                return None;
            }
            out.push(v);
        }
        Some(out)
    }

    /// Trigger online Sleep-Time Neocortical Consolidation (`POST /v1/sleep/consolidate`) so
    /// high-vitality lived exchanges migrate organically from episodic memory into the local
    /// LoRA + BrainToBrocaProjector weights with zero hardcoded prompts.
    pub async fn sleep_consolidate_broca(
        settings: &Settings,
        examples: &[Value],
        steps: u32,
    ) -> Result<Value, String> {
        let eff = settings.effective();
        let base_url = eff
            .small_llm_url
            .ok_or_else(|| "no local latent broca server configured".to_string())?;
        let trimmed = base_url.trim().trim_end_matches('/');
        let root = trimmed
            .strip_suffix("/chat/completions")
            .unwrap_or(trimmed)
            .strip_suffix("/v1")
            .unwrap_or(trimmed);
        let endpoint = format!("{root}/v1/sleep/consolidate");
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|e| format!("sleep consolidate client: {e}"))?;
        let resp = client
            .post(&endpoint)
            .json(&serde_json::json!({ "examples": examples, "steps": steps }))
            .send()
            .await
            .map_err(|e| format!("sleep consolidate request: {e}"))?;
        if !resp.status().is_success() {
            let code = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("sleep consolidate HTTP {code}: {body}"));
        }
        resp.json::<Value>()
            .await
            .map_err(|e| format!("sleep consolidate parse: {e}"))
    }

    /// Multi-turn OpenAI-compatible chat generation matching Mote's MLX LoRA training format
    /// (`[{"role": "system"|"user"|"assistant", "content": "..."}]`), WITH optional direct
    /// 78-D `brain_state` continuous latent conditioning (zero English stage directions!).
    pub async fn generate_messages(
        settings: &Settings,
        system_prompt: &str,
        turns: &[(String, String)],
        brain_state: Option<&[f32]>,
        timeout_sec: u64,
    ) -> Result<(String, String), String> {
        let eff = settings.effective();
        if let Some(ref base_url) = eff.small_llm_url {
            let trimmed = base_url.trim().trim_end_matches('/');
            let endpoint = if trimmed.ends_with("/chat/completions") {
                trimmed.to_string()
            } else if trimmed.ends_with("/v1") {
                format!("{trimmed}/chat/completions")
            } else {
                format!("{trimmed}/v1/chat/completions")
            };

            let mut messages: Vec<Value> = Vec::with_capacity(turns.len() + 1);
            if !system_prompt.trim().is_empty() {
                messages.push(serde_json::json!({ "role": "system", "content": system_prompt }));
            }
            for (role, content) in turns {
                let r = if role == "assistant" { "assistant" } else { "user" };
                // Ensure strict alternation for Gemma chat templates
                if let Some(last) = messages.last_mut() {
                    if last.get("role").and_then(|v| v.as_str()) == Some(r) {
                        let prev = last.get("content").and_then(|v| v.as_str()).unwrap_or("");
                        last["content"] = Value::String(format!("{prev}\n{content}"));
                        continue;
                    }
                }
                let first_non_sys = if system_prompt.trim().is_empty() { 0 } else { 1 };
                if messages.len() == first_non_sys && r == "assistant" {
                    continue;
                }
                messages.push(serde_json::json!({ "role": r, "content": content }));
            }

            let mut payload = serde_json::json!({
                "model": eff.small_llm_model,
                "messages": messages,
                "temperature": 0.72,
                "top_p": 0.92,
                "repetition_penalty": 1.12,
                "max_tokens": 420,
                "stream": false
            });
            if let Some(bv) = brain_state {
                payload["brain_state"] = serde_json::json!(bv);
            }

            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(timeout_sec.max(4)))
                .build()
                .map_err(|e| format!("small_model http client failed: {e}"))?;
            let mut req = client.post(&endpoint).json(&payload);
            if let Some(ref key) = eff.small_llm_api_key {
                req = req.bearer_auth(key);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| format!("small_model request failed ({endpoint}): {e}"))?;
            if !resp.status().is_success() {
                let code = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(format!("small_model HTTP {code}: {body}"));
            }
            let json: Value = resp
                .json()
                .await
                .map_err(|e| format!("small_model json parse failed: {e}"))?;
            let content = json
                .pointer("/choices/0/message/content")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "small_model returned empty content".to_string())?;
            let used_latent = json
                .get("latent_conditioned")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let backend_tag = if used_latent {
                format!("latent-broca:{}", eff.small_llm_model)
            } else {
                format!("local-lora:{}", eff.small_llm_model)
            };
            return Ok((content.to_string(), backend_tag));
        }

        let flat_prompt = turns
            .iter()
            .map(|(r, c)| format!("{r}: {c}"))
            .collect::<Vec<_>>()
            .join("\n");
        Self::generate(settings, &flat_prompt, system_prompt, timeout_sec).await
    }

    /// Dynamic Cortical Offloading gate: decides when a turn can be handled cleanly by the
    /// fast local 3B–9B model (0 cloud tokens) before escalating to full cortex (`agy`).
    ///
    /// Driven by `PatternFabric` prediction error (familiarity), `LocusCoeruleus` tier, and
    /// whether tools/media/smart-home/studio actions are required.
    #[allow(clippy::too_many_arguments)]
    pub fn should_offload_to_local_cortex(
        user_text: &str,
        fabric_prediction_error: f32,
        is_full_cortex_tier: bool,
        allow_tools: bool,
        creative_turn: bool,
        mentions_smart_home: bool,
        mentions_camera: bool,
        voice_mode: bool,
        has_custom_local_url: bool,
    ) -> bool {
        if allow_tools || creative_turn || mentions_smart_home || mentions_camera || is_full_cortex_tier {
            return false;
        }
        let lower = user_text.to_ascii_lowercase();
        // Never offload explicit action/web/bluesky/music/build requests that need tool tags
        if lower.contains("bluesky")
            || lower.contains("bsky")
            || lower.contains("playlist")
            || lower.contains("queue ")
            || lower.contains("play ")
            || lower.contains("build ")
            || lower.contains("code ")
            || lower.contains("website")
            || lower.contains("http://")
            || lower.contains("https://")
            || lower.contains("remind me")
        {
            return false;
        }
        let words = user_text.split_whitespace().count();
        let max_words = if has_custom_local_url {
            42
        } else if voice_mode {
            28
        } else {
            22
        };
        let max_pe = if has_custom_local_url { 0.62 } else { 0.48 };
        words > 0 && words <= max_words && fabric_prediction_error <= max_pe
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_linux_portable_backend_label_when_url_configured() {
        let mut s = Settings::load();
        s.small_llm_url = Some("http://ollama:11434/v1".to_string());
        s.small_llm_model = "gemma3:4b".to_string();
        let label = SmallModel::backend_label(&s);
        assert!(label.contains("gemma3:4b"));
        assert!(label.contains("ollama:11434"));
    }

    #[test]
    fn cortical_offload_routes_familiar_banter_locally_and_escalates_novel_or_tool_turns() {
        // Familiar short casual banter -> offload locally (0 cloud tokens!)
        assert!(SmallModel::should_offload_to_local_cortex(
            "morning man how are you feeling today",
            0.30,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
        ));
        // High prediction error (genuinely novel topic) -> escalate to full cortex
        assert!(!SmallModel::should_offload_to_local_cortex(
            "what do you think about non-euclidean acoustic geometry",
            0.82,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
        ));
        // Smart home / Bluesky / Full cortex tier -> always escalate
        assert!(!SmallModel::should_offload_to_local_cortex(
            "dim the bedroom lights",
            0.20,
            false,
            false,
            false,
            true,
            false,
            false,
            true,
        ));
        assert!(!SmallModel::should_offload_to_local_cortex(
            "go scroll bluesky for a bit",
            0.20,
            false,
            false,
            false,
            false,
            false,
            false,
            true,
        ));
    }
}
