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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_linux_portable_backend_label_when_url_configured() {
        let mut s = Settings::for_test_ephemeral();
        s.small_llm_url = Some("http://ollama:11434/v1".to_string());
        s.small_llm_model = "gemma3:4b".to_string();
        let label = SmallModel::backend_label(&s);
        assert!(label.contains("gemma3:4b"));
        assert!(label.contains("ollama:11434"));
    }
}
