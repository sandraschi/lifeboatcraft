#![forbid(unsafe_code)]
//! Chat dock + LLM discovery (CRAFT_SKILLS_AND_CHAT_STANDARD 3.1-3.9, Tier-1 slice).
//! Errors are errors: unreachable model shows cause + Retry/Settings, never invented text.
//! API keys live in memory only and never touch settings.json.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub text: String,
    pub tool_name: Option<String>,
    pub latency_ms: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct Discovery {
    pub ollama_models: Vec<String>,
    pub lmstudio_models: Vec<String>,
    pub ollama_up: bool,
    pub lmstudio_up: bool,
    pub last_error: Option<String>,
}

pub fn env_key_status() -> Vec<(&'static str, bool)> {
    vec![
        (
            "GEMINI_API_KEY",
            std::env::var_os("GEMINI_API_KEY").is_some(),
        ),
        (
            "OPENAI_API_KEY",
            std::env::var_os("OPENAI_API_KEY").is_some(),
        ),
        (
            "ANTHROPIC_API_KEY",
            std::env::var_os("ANTHROPIC_API_KEY").is_some(),
        ),
        (
            "OPENROUTER_API_KEY",
            std::env::var_os("OPENROUTER_API_KEY").is_some(),
        ),
        ("GROQ_API_KEY", std::env::var_os("GROQ_API_KEY").is_some()),
    ]
}

fn http() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(2))
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new())
}

/// Live discovery: installed Ollama + LM Studio models. Never invents names.
pub fn discover() -> Discovery {
    let mut d = Discovery::default();
    let client = http();
    if let Ok(resp) = client.get("http://127.0.0.1:11434/api/tags").send() {
        d.ollama_up = resp.status().is_success();
        if d.ollama_up {
            if let Ok(v) = resp.json::<serde_json::Value>() {
                if let Some(arr) = v.get("models").and_then(|m| m.as_array()) {
                    for m in arr {
                        if let Some(name) = m.get("name").and_then(|n| n.as_str()) {
                            // Embedding-only models are not chat pickers.
                            if !name.contains("nomic-embed") && !name.contains("embed") {
                                d.ollama_models.push(name.to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    let lm = std::env::var("LM_STUDIO_URL").unwrap_or_else(|_| "http://127.0.0.1:1234".to_string());
    let url = std::format!("{lm}/v1/models");
    if let Ok(resp) = client.get(&url).send() {
        d.lmstudio_up = resp.status().is_success();
        if d.lmstudio_up {
            if let Ok(v) = resp.json::<serde_json::Value>() {
                if let Some(arr) = v.get("data").and_then(|x| x.as_array()) {
                    for m in arr {
                        if let Some(id) = m.get("id").and_then(|x| x.as_str()) {
                            d.lmstudio_models.push(id.to_string());
                        }
                    }
                }
            }
        }
    }
    if !d.ollama_up && !d.lmstudio_up {
        d.last_error = Some(
            "No local runtime: Ollama 127.0.0.1:11434 and LM Studio 127.0.0.1:1234 both unreachable."
                .to_string(),
        );
    }
    d
}

#[derive(Debug, Clone)]
pub enum ChatSend {
    Sent { reply: String, latency_ms: u64 },
    Failed { error: String },
}

/// Minimal non-streaming completion. Ollama native + OpenAI-compat shapes only.
pub fn send_once(
    provider: &str,
    base_url: &str,
    model: &str,
    api_key: &str,
    prompt: &str,
) -> ChatSend {
    if model.trim().is_empty() {
        return ChatSend::Failed {
            error: "No model selected. Open Settings, run discovery, pick an installed model."
                .to_string(),
        };
    }
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new());
    let started = std::time::Instant::now();
    let base = base_url.trim_end_matches('/');
    if provider == "ollama" {
        let body = serde_json::json!({
            "model": model,
            "messages": [{"role": "user", "content": prompt}],
            "stream": false,
        });
        let url = std::format!("{base}/api/chat");
        match client.post(&url).json(&body).send() {
            Ok(resp) => {
                if !resp.status().is_success() {
                    return ChatSend::Failed {
                        error: std::format!("Ollama HTTP {} on {url}", resp.status()),
                    };
                }
                match resp.json::<serde_json::Value>() {
                    Ok(v) => {
                        let text = v
                            .get("message")
                            .and_then(|m| m.get("content"))
                            .and_then(|c| c.as_str())
                            .unwrap_or("(empty reply)")
                            .to_string();
                        ChatSend::Sent {
                            reply: text,
                            latency_ms: started.elapsed().as_millis() as u64,
                        }
                    }
                    Err(e) => ChatSend::Failed {
                        error: std::format!("Ollama bad JSON: {e}"),
                    },
                }
            }
            Err(e) => ChatSend::Failed {
                error: std::format!("Ollama unreachable at {url}: {e}"),
            },
        }
    } else {
        // lmstudio / openai-compat / anthropic-via-compat: OpenAI chat shape.
        let body = serde_json::json!({
            "model": model,
            "messages": [{"role": "user", "content": prompt}],
            "stream": false,
        });
        let url = std::format!("{base}/v1/chat/completions");
        let mut req = client.post(&url).json(&body);
        if !api_key.trim().is_empty() {
            req = req.bearer_auth(api_key.trim());
        }
        match req.send() {
            Ok(resp) => {
                if !resp.status().is_success() {
                    return ChatSend::Failed {
                        error: std::format!("{provider} HTTP {} on {url}", resp.status()),
                    };
                }
                match resp.json::<serde_json::Value>() {
                    Ok(v) => {
                        let text = v
                            .get("choices")
                            .and_then(|c| c.as_array())
                            .and_then(|a| a.first())
                            .and_then(|c| c.get("message"))
                            .and_then(|m| m.get("content"))
                            .and_then(|c| c.as_str())
                            .unwrap_or("(empty reply)")
                            .to_string();
                        ChatSend::Sent {
                            reply: text,
                            latency_ms: started.elapsed().as_millis() as u64,
                        }
                    }
                    Err(e) => ChatSend::Failed {
                        error: std::format!("{provider} bad JSON: {e}"),
                    },
                }
            }
            Err(e) => ChatSend::Failed {
                error: std::format!("{provider} unreachable at {url}: {e}"),
            },
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn empty_model_refuses_with_settings_hint() {
        let r = send_once("ollama", "http://127.0.0.1:11434", "", "", "hi");
        assert!(matches!(r, ChatSend::Failed { .. }));
        if let ChatSend::Failed { error } = r {
            assert!(error.contains("Settings"));
        }
    }

    #[test]
    fn env_key_badges_are_bools_not_values() {
        for (name, present) in env_key_status() {
            assert!(!name.is_empty());
            let _ = present;
        }
        assert_eq!(env_key_status().len(), 5);
    }
}
