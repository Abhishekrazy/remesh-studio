// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Minimal OpenAI-compatible chat client (Ollama, llama.cpp server, LM Studio,
//! vLLM, OpenRouter, OpenAI).
//!
//! Works with any endpoint that speaks `POST {base}/chat/completions`.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug)]
pub struct LlmConfig {
    /// Base URL including the version segment, e.g. `http://127.0.0.1:11434/v1`.
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            base_url: "http://127.0.0.1:11434/v1".to_string(),
            model: "qwen2.5:7b".to_string(),
            api_key: None,
        }
    }
}

impl LlmConfig {
    pub fn endpoint(&self) -> String {
        format!("{}/chat/completions", self.base_url.trim_end_matches('/'))
    }
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<ChatMessage<'a>>,
    temperature: f32,
    stream: bool,
}

#[derive(Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatMessageOut,
}

#[derive(Deserialize)]
struct ChatMessageOut {
    #[serde(default)]
    content: String,
}

#[cfg(not(feature = "native"))]
pub fn chat(_cfg: &LlmConfig, _system: &str, _user: &str) -> Result<String, String> {
    Err("Model calls need the native build; the web build uses the heuristic planner.".into())
}

#[cfg(feature = "native")]
pub fn chat(cfg: &LlmConfig, system: &str, user: &str) -> Result<String, String> {
    let body = ChatRequest {
        model: &cfg.model,
        messages: vec![
            ChatMessage {
                role: "system",
                content: system,
            },
            ChatMessage {
                role: "user",
                content: user,
            },
        ],
        temperature: 0.2,
        stream: false,
    };

    let mut request = ureq::post(&cfg.endpoint()).header("Content-Type", "application/json");
    if let Some(key) = cfg.api_key.as_ref().filter(|k| !k.is_empty()) {
        request = request.header("Authorization", &format!("Bearer {key}"));
    }

    let mut response = request
        .send_json(&body)
        .map_err(|e| format!("LLM request to {} failed: {e}", cfg.endpoint()))?;

    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("LLM response could not be read: {e}"))?;

    let parsed: ChatResponse = serde_json::from_str(&text)
        .map_err(|e| format!("LLM response was not chat-completions JSON: {e}"))?;

    parsed
        .choices
        .into_iter()
        .next()
        .map(|choice| choice.message.content)
        .ok_or_else(|| "LLM returned no choices".to_string())
}

/// Pull the first JSON object out of a model reply (models like to add prose).
pub fn extract_json(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end > start {
        Some(&text[start..=end])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_json_from_chatter() {
        let text = "Sure! Here is the plan:\n{\"target_quads\": 8000, \"resolution\": 0, \"smooth_iterations\": 2}\nEnjoy.";
        let json = extract_json(text).expect("json object");
        assert!(json.starts_with('{') && json.ends_with('}'));
        assert!(json.contains("8000"));
    }

    #[test]
    fn endpoint_joining_is_stable() {
        let cfg = LlmConfig {
            base_url: "http://localhost:11434/v1/".to_string(),
            ..Default::default()
        };
        assert_eq!(cfg.endpoint(), "http://localhost:11434/v1/chat/completions");
    }
}
