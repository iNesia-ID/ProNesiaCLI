//! Provider AI. Katalog dan format ai.json sama dengan v1: OpenAI dan semua yang kompatibel OpenAI,
//! plus Anthropic. Jawaban di-stream (SSE) supaya teks muncul sambil ditulis.
use crate::util::*;
use futures_util::StreamExt;
use serde_json::{json, Value};

pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub anthropic: bool,
    pub base_url: &'static str,
    pub needs_key: bool,
    pub key_url: &'static str,
}

pub const CATALOG: &[Provider] = &[
    Provider {
        id: "openai",
        name: "OpenAI",
        anthropic: false,
        base_url: "https://api.openai.com/v1",
        needs_key: true,
        key_url: "https://platform.openai.com/api-keys",
    },
    Provider {
        id: "anthropic",
        name: "Anthropic (Claude)",
        anthropic: true,
        base_url: "https://api.anthropic.com/v1",
        needs_key: true,
        key_url: "https://console.anthropic.com/settings/keys",
    },
    Provider {
        id: "gemini",
        name: "Google Gemini",
        anthropic: false,
        base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
        needs_key: true,
        key_url: "https://aistudio.google.com/apikey",
    },
    Provider {
        id: "openrouter",
        name: "OpenRouter",
        anthropic: false,
        base_url: "https://openrouter.ai/api/v1",
        needs_key: true,
        key_url: "https://openrouter.ai/keys",
    },
    Provider {
        id: "groq",
        name: "Groq",
        anthropic: false,
        base_url: "https://api.groq.com/openai/v1",
        needs_key: true,
        key_url: "https://console.groq.com/keys",
    },
    Provider {
        id: "deepseek",
        name: "DeepSeek",
        anthropic: false,
        base_url: "https://api.deepseek.com/v1",
        needs_key: true,
        key_url: "https://platform.deepseek.com/api_keys",
    },
    Provider {
        id: "mistral",
        name: "Mistral",
        anthropic: false,
        base_url: "https://api.mistral.ai/v1",
        needs_key: true,
        key_url: "https://console.mistral.ai/api-keys",
    },
    Provider { id: "xai", name: "xAI (Grok)", anthropic: false, base_url: "https://api.x.ai/v1", needs_key: true, key_url: "https://console.x.ai" },
    Provider {
        id: "9router",
        name: "9Router (local gateway)",
        anthropic: false,
        base_url: "http://127.0.0.1:20128/v1",
        needs_key: false,
        key_url: "http://localhost:20128/dashboard",
    },
    Provider { id: "ollama", name: "Ollama (local)", anthropic: false, base_url: "http://127.0.0.1:11434/v1", needs_key: false, key_url: "" },
    Provider { id: "lmstudio", name: "LM Studio (local)", anthropic: false, base_url: "http://127.0.0.1:1234/v1", needs_key: false, key_url: "" },
    Provider { id: "custom", name: "Custom (OpenAI-compatible)", anthropic: false, base_url: "", needs_key: false, key_url: "" },
];

pub fn find(id: &str) -> R<&'static Provider> {
    CATALOG.iter().find(|p| p.id == id).ok_or_else(|| ApiError::bad("Unknown AI provider"))
}

/// Katalog untuk UI, tanpa kunci API (hanya penanda ada/tidak).
pub fn catalog_json(config: &Value) -> Value {
    Value::Array(
        CATALOG
            .iter()
            .map(|p| {
                let saved = &config["providers"][p.id];
                json!({
                    "id": p.id, "name": p.name, "protocol": if p.anthropic { "anthropic" } else { "openai" },
                    "baseUrl": saved["baseUrl"].as_str().filter(|s| !s.is_empty()).unwrap_or(p.base_url),
                    "needsKey": p.needs_key, "keyUrl": p.key_url, "editableUrl": true,
                    "hasKey": saved["apiKey"].as_str().map(|k| !k.is_empty()).unwrap_or(false),
                    "models": saved["models"].clone(),
                })
            })
            .collect(),
    )
}

pub struct Settings {
    pub provider: &'static Provider,
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub effort: String,
    pub max_output: Option<u64>,
}

impl Settings {
    pub fn from_config(config: &Value, provider: &str, model: &str, effort: &str) -> R<Self> {
        let p = find(provider)?;
        let saved = &config["providers"][p.id];
        let api_key = saved["apiKey"].as_str().unwrap_or("").to_string();
        let base_url = saved["baseUrl"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(p.base_url).trim_end_matches('/').to_string();
        check(base_url.starts_with("http://") || base_url.starts_with("https://"), &format!("Set a base URL for {}", p.name))?;
        if p.needs_key {
            check(!api_key.is_empty(), &format!("Add an API key for {} first (AI tab, Kunci API)", p.name))?;
        }
        check(!model.trim().is_empty(), "Choose a model first")?;
        let max_output = config["defaults"]["maxOutput"].as_u64();
        Ok(Self { provider: p, api_key, base_url, model: model.trim().to_string(), effort: effort.to_string(), max_output })
    }

    fn request(&self, client: &reqwest::Client, suffix: &str) -> reqwest::RequestBuilder {
        let mut builder = client.post(format!("{}{}", self.base_url, suffix)).header("content-type", "application/json");
        if self.provider.anthropic {
            builder = builder.header("x-api-key", &self.api_key).header("anthropic-version", "2023-06-01");
        } else if !self.api_key.is_empty() {
            builder = builder.bearer_auth(&self.api_key);
        }
        if self.provider.id == "openrouter" {
            builder = builder.header("X-Title", "ProNesiaCLI");
        }
        builder
    }
}

/// Satu giliran jawaban asisten dalam format netral (sama dengan chats/*.json v1).
#[derive(Debug, Default, Clone)]
pub struct Turn {
    pub content: String,
    pub tool_calls: Vec<Value>,
    pub usage: Value,
    pub thinking: Vec<Value>,
    pub stop: String,
}

pub fn client() -> reqwest::Client {
    reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(20)).timeout(std::time::Duration::from_secs(600)).build().expect("http client")
}

async fn failure(response: reqwest::Response) -> ApiError {
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    let detail = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(String::from).or_else(|| v["error"].as_str().map(String::from)))
        .unwrap_or(body);
    ApiError::bad(format!("{status} {}", clip(&detail, 400)))
}

fn effort_rejected(message: &str) -> bool {
    let lower = message.to_lowercase();
    lower.starts_with("400")
        && ["reasoning", "thinking", "max_completion_tokens", "unsupported", "not supported", "unknown parameter", "unrecognized"]
            .iter()
            .any(|w| lower.contains(w))
}

/// Kirim percakapan ke model. `on_text` menerima potongan teks saat di-stream.
pub async fn chat(settings: &Settings, system: &str, messages: &[Value], tools: &[Value], on_text: &mut (dyn FnMut(&str) + Send)) -> R<Turn> {
    let http = client();
    let first = if settings.provider.anthropic {
        anthropic_chat(&http, settings, system, messages, tools, true, on_text).await
    } else {
        openai_chat(&http, settings, system, messages, tools, true, on_text).await
    };
    match first {
        Err(error) if !settings.effort.is_empty() && settings.effort != "default" && effort_rejected(&error.message) => {
            // Model ini tidak menerima pengaturan effort: ulangi tanpa itu (seperti fallback varian v1).
            if settings.provider.anthropic {
                anthropic_chat(&http, settings, system, messages, tools, false, on_text).await
            } else {
                openai_chat(&http, settings, system, messages, tools, false, on_text).await
            }
        }
        other => other,
    }
}

/// Pesan pengguna dengan gambar/PDF lampiran untuk Chat Completions (seperti openAIUser v1).
fn openai_user(m: &Value, provider: &str) -> Value {
    let text = m["content"].as_str().unwrap_or("");
    let images = m["imageData"].as_array().cloned().unwrap_or_default();
    let docs = m["docData"].as_array().cloned().unwrap_or_default();
    if images.is_empty() && docs.is_empty() {
        return json!({ "role": "user", "content": text });
    }
    let mut first = text.to_string();
    let mut parts = Vec::new();
    for i in &images {
        let url = format!("data:{};base64,{}", i["mimeType"].as_str().unwrap_or("image/png"), i["data"].as_str().unwrap_or(""));
        parts.push(json!({ "type": "image_url", "image_url": { "url": url } }));
    }
    for d in &docs {
        let name = d["name"].as_str().unwrap_or("document.pdf");
        if crate::attachments::PDF_PROVIDERS.contains(&provider) {
            let data = format!("data:application/pdf;base64,{}", d["data"].as_str().unwrap_or(""));
            parts.push(json!({ "type": "file", "file": { "filename": name, "file_data": data } }));
        } else {
            first.push_str(&format!(
                "\n(PDF \"{name}\" could not be shown: this provider cannot read PDFs. Ask the user to paste the text or attach page images.)"
            ));
        }
    }
    parts.insert(0, json!({ "type": "text", "text": first }));
    json!({ "role": "user", "content": parts })
}

fn openai_messages(system: &str, messages: &[Value], provider: &str) -> Vec<Value> {
    let mut out = vec![json!({ "role": "system", "content": system })];
    // Pesan tool OpenAI hanya berisi teks: screenshot dikirim sebagai pesan user sesudah deretan hasil tool.
    let mut pending: Vec<Value> = Vec::new();
    for m in messages {
        if m["role"] != "tool" && !pending.is_empty() {
            let mut parts = vec![json!({ "type": "text", "text": "Screenshot(s) returned by the tools above:" })];
            parts.append(&mut pending);
            out.push(json!({ "role": "user", "content": parts }));
        }
        if m["role"] == "tool" {
            for image in m["imageData"].as_array().cloned().unwrap_or_default() {
                let url = format!("data:{};base64,{}", image["mimeType"].as_str().unwrap_or("image/png"), image["data"].as_str().unwrap_or(""));
                pending.push(json!({ "type": "image_url", "image_url": { "url": url } }));
            }
        }
        match m["role"].as_str().unwrap_or("") {
            "user" => out.push(openai_user(m, provider)),
            "assistant" => {
                let mut row = json!({ "role": "assistant", "content": m["content"].as_str().unwrap_or("") });
                if let Some(calls) = m["toolCalls"].as_array().filter(|c| !c.is_empty()) {
                    row["tool_calls"] = Value::Array(
                        calls
                            .iter()
                            .map(|c| {
                                json!({ "id": c["id"], "type": "function", "function": {
                                "name": c["name"], "arguments": serde_json::to_string(&c["args"]).unwrap_or_else(|_| "{}".into()) } })
                            })
                            .collect(),
                    );
                    if row["content"] == "" {
                        row["content"] = Value::Null;
                    }
                }
                out.push(row);
            }
            "tool" => out.push(json!({ "role": "tool", "tool_call_id": m["toolCallId"], "content": m["content"].as_str().unwrap_or("") })),
            _ => {}
        }
    }
    if !pending.is_empty() {
        let mut parts = vec![json!({ "type": "text", "text": "Screenshot(s) returned by the tools above:" })];
        parts.append(&mut pending);
        out.push(json!({ "role": "user", "content": parts }));
    }
    out
}

fn openai_tools(tools: &[Value]) -> Vec<Value> {
    tools
        .iter()
        .map(|t| json!({ "type": "function", "function": { "name": t["name"], "description": t["description"], "parameters": t["inputSchema"] } }))
        .collect()
}

/// Baca aliran SSE baris demi baris, panggil `f(event, data)`.
async fn read_sse(response: reqwest::Response, mut f: impl FnMut(&str, &str) -> R<()>) -> R<()> {
    let mut stream = response.bytes_stream();
    let mut buffer = String::new();
    let mut event = String::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| ApiError::bad(format!("Connection to the AI provider dropped: {e}")))?;
        buffer.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(pos) = buffer.find('\n') {
            let line: String = buffer.drain(..=pos).collect();
            let line = line.trim_end_matches(['\r', '\n']);
            if let Some(rest) = line.strip_prefix("event:") {
                event = rest.trim().to_string();
            } else if let Some(rest) = line.strip_prefix("data:") {
                f(&event, rest.trim_start())?;
            } else if line.is_empty() {
                event.clear();
            }
        }
    }
    if let Some(rest) = buffer.trim().strip_prefix("data:") {
        f(&event, rest.trim_start())?;
    }
    Ok(())
}

async fn openai_chat(
    http: &reqwest::Client,
    s: &Settings,
    system: &str,
    messages: &[Value],
    tools: &[Value],
    with_effort: bool,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> R<Turn> {
    let mut body = json!({ "model": s.model, "messages": openai_messages(system, messages, s.provider.id), "stream": true });
    if !tools.is_empty() {
        body["tools"] = Value::Array(openai_tools(tools));
    }
    if matches!(s.provider.id, "openai" | "openrouter" | "groq" | "deepseek" | "xai" | "mistral") {
        body["stream_options"] = json!({ "include_usage": true });
    }
    if with_effort && ["low", "medium", "high"].contains(&s.effort.as_str()) {
        body["reasoning_effort"] = json!(s.effort);
    }
    if let Some(max) = s.max_output {
        body[if s.provider.id == "openai" { "max_completion_tokens" } else { "max_tokens" }] = json!(max);
    }
    let response =
        s.request(http, "/chat/completions").json(&body).send().await.map_err(|e| ApiError::bad(format!("Could not reach {}: {e}", s.provider.name)))?;
    if !response.status().is_success() {
        return Err(failure(response).await);
    }
    let mut turn = Turn::default();
    let mut calls: Vec<(String, String, String)> = Vec::new();
    read_sse(response, |_, data| {
        if data == "[DONE]" {
            return Ok(());
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else { return Ok(()) };
        if let Some(message) = value["error"]["message"].as_str() {
            return Err(ApiError::bad(message.to_string()));
        }
        if value["usage"].is_object() {
            turn.usage = json!({ "input": value["usage"]["prompt_tokens"], "output": value["usage"]["completion_tokens"] });
        }
        let choice = &value["choices"][0];
        if let Some(reason) = choice["finish_reason"].as_str() {
            turn.stop = reason.to_string();
        }
        let delta = &choice["delta"];
        if let Some(text) = delta["content"].as_str() {
            if !text.is_empty() {
                turn.content.push_str(text);
                on_text(text);
            }
        }
        if let Some(list) = delta["tool_calls"].as_array() {
            for call in list {
                let index = call["index"].as_u64().unwrap_or(calls.len() as u64) as usize;
                while calls.len() <= index {
                    calls.push(Default::default());
                }
                if let Some(id) = call["id"].as_str() {
                    calls[index].0 = id.to_string();
                }
                if let Some(name) = call["function"]["name"].as_str() {
                    calls[index].1.push_str(name);
                }
                if let Some(args) = call["function"]["arguments"].as_str() {
                    calls[index].2.push_str(args);
                }
            }
        }
        Ok(())
    })
    .await?;
    for (id, name, args) in calls.into_iter().filter(|c| !c.1.is_empty()) {
        let parsed = if args.trim().is_empty() { json!({}) } else { serde_json::from_str(&args).unwrap_or_else(|_| json!({ "_raw": args })) };
        turn.tool_calls.push(json!({ "id": if id.is_empty() { format!("call_{}", &new_id()[..8]) } else { id }, "name": name, "args": parsed }));
    }
    Ok(turn)
}

fn anthropic_messages(messages: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut push = |role: &str, block: Vec<Value>| {
        if let Some(last) = out.last_mut() {
            if last["role"] == role {
                last["content"].as_array_mut().unwrap().extend(block);
                return;
            }
        }
        out.push(json!({ "role": role, "content": block }));
    };
    for m in messages {
        match m["role"].as_str().unwrap_or("") {
            "user" => {
                let mut blocks = vec![json!({ "type": "text", "text": m["content"].as_str().filter(|s| !s.is_empty()).unwrap_or("(empty)") })];
                for i in m["imageData"].as_array().into_iter().flatten() {
                    blocks.push(json!({ "type": "image", "source": { "type": "base64", "media_type": i["mimeType"].as_str().unwrap_or("image/png"), "data": i["data"] } }));
                }
                for d in m["docData"].as_array().into_iter().flatten() {
                    let title: String = d["name"].as_str().unwrap_or("document.pdf").chars().take(200).collect();
                    blocks.push(
                        json!({ "type": "document", "source": { "type": "base64", "media_type": "application/pdf", "data": d["data"] }, "title": title }),
                    );
                }
                push("user", blocks)
            }
            "assistant" => {
                let mut blocks: Vec<Value> = m["thinking"].as_array().cloned().unwrap_or_default();
                if let Some(text) = m["content"].as_str().filter(|s| !s.is_empty()) {
                    blocks.push(json!({ "type": "text", "text": text }));
                }
                for c in m["toolCalls"].as_array().cloned().unwrap_or_default() {
                    let input = if c["args"].is_object() { c["args"].clone() } else { json!({}) };
                    blocks.push(json!({ "type": "tool_use", "id": c["id"], "name": c["name"], "input": input }));
                }
                if blocks.is_empty() {
                    blocks.push(json!({ "type": "text", "text": "(no text)" }));
                }
                push("assistant", blocks);
            }
            "tool" => {
                let text = m["content"].as_str().unwrap_or("");
                let images = m["imageData"].as_array().cloned().unwrap_or_default();
                let content = if images.is_empty() {
                    json!(text)
                } else {
                    let mut blocks = vec![json!({ "type": "text", "text": if text.is_empty() { "(screenshot)" } else { text } })];
                    blocks.extend(images.iter().map(|i| {
                        json!({ "type": "image", "source": { "type": "base64", "media_type": i["mimeType"].as_str().unwrap_or("image/png"), "data": i["data"] } })
                    }));
                    Value::Array(blocks)
                };
                push("user", vec![json!({ "type": "tool_result", "tool_use_id": m["toolCallId"], "content": content })])
            }
            _ => {}
        }
    }
    out
}

async fn anthropic_chat(
    http: &reqwest::Client,
    s: &Settings,
    system: &str,
    messages: &[Value],
    tools: &[Value],
    with_effort: bool,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> R<Turn> {
    let output = s.max_output.unwrap_or(8192);
    let mut body = json!({ "model": s.model, "system": system, "messages": anthropic_messages(messages), "max_tokens": output, "stream": true });
    if !tools.is_empty() {
        body["tools"] =
            Value::Array(tools.iter().map(|t| json!({ "name": t["name"], "description": t["description"], "input_schema": t["inputSchema"] })).collect());
    }
    let budget = match s.effort.as_str() {
        "low" => 4000,
        "medium" => 10000,
        "high" => 24000,
        _ => 0,
    };
    if with_effort && budget > 0 {
        body["thinking"] = json!({ "type": "enabled", "budget_tokens": budget });
        body["max_tokens"] = json!(budget + output);
    } else {
        // Tanpa thinking, blok thinking lama tidak boleh dikirim.
        for m in body["messages"].as_array_mut().unwrap() {
            if let Some(blocks) = m["content"].as_array_mut() {
                blocks.retain(|b| b["type"] != "thinking" && b["type"] != "redacted_thinking");
            }
        }
    }
    let response = s.request(http, "/messages").json(&body).send().await.map_err(|e| ApiError::bad(format!("Could not reach Anthropic: {e}")))?;
    if !response.status().is_success() {
        return Err(failure(response).await);
    }
    let mut turn = Turn::default();
    let mut blocks: Vec<Value> = Vec::new();
    let mut inputs: Vec<String> = Vec::new();
    read_sse(response, |_, data| {
        let Ok(value) = serde_json::from_str::<Value>(data) else { return Ok(()) };
        match value["type"].as_str().unwrap_or("") {
            "error" => return Err(ApiError::bad(value["error"]["message"].as_str().unwrap_or("Anthropic error").to_string())),
            "message_start" => turn.usage = json!({ "input": value["message"]["usage"]["input_tokens"], "output": 0 }),
            "content_block_start" => {
                let index = value["index"].as_u64().unwrap_or(0) as usize;
                while blocks.len() <= index {
                    blocks.push(Value::Null);
                    inputs.push(String::new());
                }
                blocks[index] = value["content_block"].clone();
            }
            "content_block_delta" => {
                let index = value["index"].as_u64().unwrap_or(0) as usize;
                if index >= blocks.len() {
                    return Ok(());
                }
                let delta = &value["delta"];
                match delta["type"].as_str().unwrap_or("") {
                    "text_delta" => {
                        let text = delta["text"].as_str().unwrap_or("");
                        turn.content.push_str(text);
                        on_text(text);
                    }
                    "input_json_delta" => inputs[index].push_str(delta["partial_json"].as_str().unwrap_or("")),
                    "thinking_delta" => {
                        let old = blocks[index]["thinking"].as_str().unwrap_or("").to_string();
                        blocks[index]["thinking"] = json!(old + delta["thinking"].as_str().unwrap_or(""));
                    }
                    "signature_delta" => blocks[index]["signature"] = delta["signature"].clone(),
                    _ => {}
                }
            }
            "message_delta" => {
                turn.usage["output"] = value["usage"]["output_tokens"].clone();
                if let Some(reason) = value["delta"]["stop_reason"].as_str() {
                    turn.stop = reason.to_string();
                }
            }
            _ => {}
        }
        Ok(())
    })
    .await?;
    for (index, block) in blocks.into_iter().enumerate() {
        match block["type"].as_str().unwrap_or("") {
            "tool_use" => {
                let raw = &inputs[index];
                let args = if raw.trim().is_empty() { json!({}) } else { serde_json::from_str(raw).unwrap_or_else(|_| json!({ "_raw": raw })) };
                turn.tool_calls.push(json!({ "id": block["id"], "name": block["name"], "args": args }));
            }
            "thinking" | "redacted_thinking" => turn.thinking.push(block),
            _ => {}
        }
    }
    Ok(turn)
}

/// Daftar model dari endpoint /models provider.
pub async fn list_models(config: &Value, provider: &str) -> R<Vec<String>> {
    let p = find(provider)?;
    let settings = Settings::from_config(config, provider, "list", "")?;
    let http = client();
    let mut request = http.get(format!("{}/models", settings.base_url)).timeout(std::time::Duration::from_secs(20));
    if p.anthropic {
        request = request.header("x-api-key", &settings.api_key).header("anthropic-version", "2023-06-01");
    } else if !settings.api_key.is_empty() {
        request = request.bearer_auth(&settings.api_key);
    }
    let response = request.send().await.map_err(|e| ApiError::bad(format!("Could not reach {}: {e}", p.name)))?;
    if !response.status().is_success() {
        return Err(failure(response).await);
    }
    let body: Value = response.json().await.map_err(|e| ApiError::bad(e.to_string()))?;
    let list = body["data"].as_array().or_else(|| body["models"].as_array()).cloned().unwrap_or_default();
    let mut ids: Vec<String> =
        list.iter().filter_map(|m| m["id"].as_str().or_else(|| m["name"].as_str())).map(|id| id.trim_start_matches("models/").to_string()).collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_history_for_both_protocols() {
        let history = vec![
            json!({ "role": "user", "content": "hai" }),
            json!({ "role": "assistant", "content": "", "toolCalls": [{ "id": "c1", "name": "project_tree", "args": { "depth": 1 } }] }),
            json!({ "role": "tool", "toolCallId": "c1", "name": "project_tree", "content": "{}" }),
            json!({ "role": "user", "content": "lanjut" }),
        ];
        let openai = openai_messages("sys", &history, "openai");
        assert_eq!(openai[0]["role"], "system");
        assert_eq!(openai[2]["tool_calls"][0]["function"]["arguments"], "{\"depth\":1}");
        assert_eq!(openai[3]["role"], "tool");
        let anthropic = anthropic_messages(&history);
        assert_eq!(anthropic.len(), 3, "hasil tool dan pesan user digabung jadi satu giliran user");
        assert_eq!(anthropic[1]["content"][0]["type"], "tool_use");
        assert_eq!(anthropic[2]["content"][0]["type"], "tool_result");
        let shot = vec![
            json!({ "role": "user", "content": "lihat" }),
            json!({ "role": "assistant", "content": "", "toolCalls": [{ "id": "s1", "name": "studio_screenshot", "args": {} }] }),
            json!({ "role": "tool", "toolCallId": "s1", "name": "studio_screenshot", "content": "ok", "imageData": [{ "mimeType": "image/png", "data": "AAAA" }] }),
        ];
        let shot_openai = openai_messages("sys", &shot, "openai");
        assert_eq!(shot_openai[3]["role"], "tool");
        assert_eq!(shot_openai[4]["role"], "user");
        assert_eq!(shot_openai[4]["content"][1]["image_url"]["url"], "data:image/png;base64,AAAA");
        let shot_anthropic = anthropic_messages(&shot);
        assert_eq!(shot_anthropic[2]["content"][0]["content"][1]["type"], "image");
        assert_eq!(anthropic[2]["content"][1]["type"], "text");
    }

    #[test]
    fn attached_images_and_pdfs_go_to_the_model() {
        let message = json!({ "role": "user", "content": "buat ini", "imageData": [{ "mimeType": "image/jpeg", "data": "IMG" }],
            "docData": [{ "name": "gdd.pdf", "data": "PDF" }] });
        let openai = openai_messages("sys", std::slice::from_ref(&message), "openai");
        let parts = &openai[1]["content"];
        assert_eq!(parts[0]["text"], "buat ini");
        assert_eq!(parts[1]["image_url"]["url"], "data:image/jpeg;base64,IMG");
        assert_eq!(parts[2]["file"]["file_data"], "data:application/pdf;base64,PDF");
        // Provider tanpa PDF: gambar tetap, PDF jadi catatan.
        let groq = openai_messages("sys", std::slice::from_ref(&message), "groq");
        assert_eq!(groq[1]["content"].as_array().unwrap().len(), 2);
        assert!(groq[1]["content"][0]["text"].as_str().unwrap().contains("PDF \"gdd.pdf\" could not be shown"));
        let anthropic = anthropic_messages(std::slice::from_ref(&message));
        let blocks = &anthropic[0]["content"];
        assert_eq!(blocks[1]["source"]["media_type"], "image/jpeg");
        assert_eq!(blocks[2]["type"], "document");
        assert_eq!(blocks[2]["title"], "gdd.pdf");
        assert_eq!(openai_messages("sys", &[json!({ "role": "user", "content": "biasa" })], "openai")[1]["content"], "biasa");
    }

    #[test]
    fn settings_need_key() {
        let config = json!({ "providers": {} , "defaults": {} });
        assert!(Settings::from_config(&config, "openai", "gpt", "").is_err());
        assert!(Settings::from_config(&config, "ollama", "llama3", "").is_ok());
        assert!(Settings::from_config(&config, "custom", "x", "").is_err(), "custom butuh base URL");
        let catalog = catalog_json(&json!({ "providers": { "openai": { "apiKey": "sk" } } }));
        assert_eq!(catalog[0]["hasKey"], true);
        assert!(catalog[0].get("apiKey").is_none(), "kunci API tidak pernah dikirim ke UI");
    }
}
