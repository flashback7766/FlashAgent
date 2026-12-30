//! The OpenAI chat-completions protocol, and every server that copies it: LM
//! Studio, llama.cpp, vLLM, Ollama's `/v1`, OpenRouter, OpenAI, DeepSeek, …
//! The client adapts to the server instead of assuming one: a field the server
//! refuses by name is left out from then on.

use std::time::Duration;

use crate::client::{pump, Client, EventStream, Malformed, WireDecoder};
use crate::parse::{ChunkParser, SseDecoder};
use crate::thinking::{ServerDiscovery, ServerKind, ThinkingProfile, ThinkingProtocol};
use crate::types::{ChatMessage, LlmError, LlmEvent, Role, ToolSpec, TurnOptions};

/// Request fields that are not in every OpenAI-compatible API. A server that
/// names one in a 400/422 gets requests without it from then on. The thinking
/// switches are here too: a server that refuses one by name (Groq's
/// "`reasoning_effort` is not supported with this model") keeps its sampling
/// settings instead of losing them all to the fallback.
const OPTIONAL_FIELDS: [&str; 16] = [
    "temperature", "top_p", "top_k", "repeat_penalty", "repetition_penalty", "presence_penalty", "min_p",
    "stream_options", "cache_prompt", "prompt_cache",
    "reasoning_effort", "reasoning", "enable_thinking", "chat_template_kwargs", "chat_template_config", "thinking",
];

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Learned {
    /// Learned only from an explicit refusal of Chat Completions, per model.
    pub(crate) responses: bool,
    pub(crate) responses_dropped: Vec<&'static str>,
    /// Resource-bound reasoning was refused, but its visible text was accepted.
    pub(crate) responses_visible_only: bool,
    /// A reset invalidates in-flight learning, even after switching away and back.
    generation: u64,
    fields: Option<Fields>,
    dropped: Vec<&'static str>,
    /// Newer OpenAI models take `max_completion_tokens` and refuse `max_tokens`.
    completion_tokens: bool,
    /// DeepSeek's reasoner refuses a history that carries its earlier reasoning.
    no_reasoning_replay: bool,
    /// OpenRouter answers 402 when the reply the model may write costs more
    /// than the balance holds, and says how much the balance does buy.
    token_cap: Option<i64>,
}

impl Learned {
    pub(crate) fn reset(&mut self) {
        *self = Self { generation: self.generation.wrapping_add(1), ..Default::default() };
    }

    /// Only this adapter's fields: another request may have learned different
    /// Chat restrictions since the snapshot was taken.
    pub(crate) fn merge_responses(self, into: &mut Self) {
        if self.generation != into.generation { return; }
        into.responses_visible_only |= self.responses_visible_only;
        for field in self.responses_dropped {
            if !into.responses_dropped.contains(&field) { into.responses_dropped.push(field); }
        }
    }

    /// From the server's error text about the request it refused; false when
    /// it named nothing that request carried and we can drop.
    fn learn(&mut self, error: &str, sent: &serde_json::Value) -> bool {
        let error = error.to_lowercase();
        if !self.completion_tokens && error.contains("max_completion_tokens") {
            self.completion_tokens = true;
            return true;
        }
        let replayed = || sent["messages"].as_array().is_some_and(|m| m.iter().any(|m| m.get("reasoning_content").is_some()));
        if !self.no_reasoning_replay && mentions(&error, "reasoning_content") && replayed() {
            self.no_reasoning_replay = true;
            return true;
        }
        let named: Vec<&'static str> = OPTIONAL_FIELDS
            .iter()
            .copied()
            .filter(|f| !self.dropped.contains(f) && sent.get(*f).is_some() && mentions(&error, f))
            .collect();
        self.dropped.extend(&named);
        !named.is_empty()
    }

    fn apply(&self, body: &mut serde_json::Value) {
        let Some(map) = body.as_object_mut() else { return };
        for field in &self.dropped {
            map.remove(*field);
        }
        if self.completion_tokens {
            if let Some(n) = map.remove("max_tokens") {
                map.insert("max_completion_tokens".into(), n);
            }
        }
        if let Some(cap) = self.token_cap {
            let key = if self.completion_tokens { "max_completion_tokens" } else { "max_tokens" };
            // Only a limit the owner set is capped. The learned number came
            // from a refusal of a request that carried one; adding it to a
            // request that asked for no limit would invent a limit.
            if let Some(n) = map.get(key).and_then(|n| n.as_i64()) {
                map.insert(key.into(), serde_json::json!(n.min(cap)));
            }
        }
        if self.no_reasoning_replay {
            for message in map.get_mut("messages").and_then(|m| m.as_array_mut()).into_iter().flatten() {
                if let Some(message) = message.as_object_mut() {
                    message.remove("reasoning_content");
                }
            }
        }
    }

    /// Merged, not replaced: a request running alongside (a subagent) may
    /// have learned something else meanwhile.
    fn merge_into(self, into: &mut Learned) {
        if self.generation != into.generation { return; }
        for field in self.dropped {
            if !into.dropped.contains(&field) {
                into.dropped.push(field);
            }
        }
        into.completion_tokens |= self.completion_tokens;
        into.no_reasoning_replay |= self.no_reasoning_replay;
        into.token_cap = match (into.token_cap, self.token_cap) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if self.fields.is_some() {
            into.fields = self.fields;
        }
    }
}

/// The 402 text "... but can only afford 68094": the most the balance buys.
fn affordable_tokens(error: &str) -> Option<i64> {
    let rest = &error[error.find("can only afford ")? + "can only afford ".len()..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|n| *n >= 256)
}

/// `top_p` is named in "top_p is not supported", not in "top_probs".
fn mentions(text: &str, field: &str) -> bool {
    text.match_indices(field).any(|(i, _)| {
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        !text[..i].chars().next_back().is_some_and(word) && !text[i + field.len()..].chars().next().is_some_and(word)
    })
}

const MAX_ADAPTIVE_RETRIES: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fields {
    All,
    /// Thinking controls, but only temperature and max_tokens for sampling.
    NoExtraSampling,
    Standard,
}

impl Fields {
    fn fewer(self) -> Self {
        match self {
            Fields::All => Fields::NoExtraSampling,
            _ => Fields::Standard,
        }
    }
}

/// Where the API lives. A bare `http://host:port` means its `/v1`: that is
/// where every local server that copies OpenAI serves it (LM Studio, vLLM,
/// llama.cpp, Ollama, LocalAI, …), and several serve nothing at the root.
/// A URL with a path is taken as written.
pub(crate) fn api_base(client: &Client) -> String {
    let base = client.base_url();
    let base = base.strip_suffix("/responses").unwrap_or(&base).to_string();
    if crate::protocol::has_non_empty_path(&base) { base } else { format!("{base}/v1") }
}

pub(crate) fn headers(client: &Client) -> reqwest::header::HeaderMap {
    let mut headers = reqwest::header::HeaderMap::new();
    if let Some(key) = client.api_key() {
        if let Ok(value) = reqwest::header::HeaderValue::from_str(&format!("Bearer {key}")) {
            headers.insert(reqwest::header::AUTHORIZATION, value);
        }
    }
    if let Some(session) = client.opencode_session_header() {
        headers.insert("x-opencode-session", session);
    }
    if let Some(ua) = client.provider_user_agent() {
        headers.insert(reqwest::header::USER_AGENT, ua);
    }
    headers
}

pub(crate) async fn stream(
    client: &Client,
    messages: &[ChatMessage],
    tools: &[ToolSpec],
    options: &TurnOptions,
) -> Result<EventStream, LlmError> {
    let capability = client.flash_inference();
    if options.task.is_some_and(|w| w.hosted() == Some(true)) && capability.is_none() {
        return Err(LlmError::Stream("FlashInference Persistent capability changed during the task".into()));
    }
    let use_responses = client.learned.read().responses || client.base_url().ends_with("/responses");
    if use_responses {
        return crate::responses::stream(client, messages, tools, options).await;
    }
    // A 400 often means an optional field was rejected. Up to
    // MAX_ADAPTIVE_RETRIES times: learn the preset list if the error names one,
    // else drop fields (All -> NoExtraSampling -> Standard).
    let busy = client.busy();
    let url = format!("{}/chat/completions", api_base(client));
    let headers = headers(client);
    let mut learned = client.learned.read().clone();
    let known = learned.clone();
    let mut fields = learned.fields.unwrap_or(Fields::All);
    let mut adaptive_retries = 0u8;
    let hosted = options.task.filter(|w| w.hosted() != Some(false)).zip(capability);
    let progress = !tools.is_empty() && client.tool_progress();
    let resp = loop {
        let mut body = body_at(client, messages, tools, options, fields, &learned);
        if progress {
            body["flashinference_tool_progress"] = true.into();
        }
        if let Some((window, caps)) = hosted {
            // The server chooses the native effort after each tool result.
            // Remove every representation of a fixed level, including Off.
            for key in ["reasoning", "reasoning_effort", "enable_thinking", "chat_template_kwargs", "chat_template_config", "thinking"] {
                body.as_object_mut().unwrap().remove(key);
            }
            let remaining = window.remaining_ms();
            if remaining == 0 { return Err(LlmError::Stream("reasoning_deadline_exceeded".into())); }
            if caps.remaining_ms {
                body["reasoning"] = serde_json::json!({"experimental":{"persistent":{
                    "deadline":"24h", "remaining_ms":remaining
                }}});
                if window.fresh() {
                    // A new prompt after a cancelled tool round must not
                    // inherit an already expired deadline from its tool ID.
                    body["reasoning"]["experimental"]["persistent"]["renew"] = true.into();
                }
            } else {
                body["reasoning_effort"] = serde_json::json!("max");
            }
        }
        let resp = client.post_with_clock(&url, &headers, &body, hosted.map(|(window, _)| window)).await?;
        if resp.status().is_success() {
            // Kept only once a request without those fields went through: a
            // context overflow names no field and must not strip every request.
            if learned != known {
                learned.merge_into(&mut client.learned.write());
            }
            break resp;
        }
        let status = resp.status().as_u16();
        let body_text = resp.text().await.unwrap_or_default();
        if hosted.is_some() && (body_text.contains("reasoning_deadline_exceeded")
            || body_text.to_ascii_lowercase().contains("persistent"))
        {
            return Err(LlmError::Status { status, body: body_text });
        }
        // A refused request generated nothing, so switching the wire format
        // here cannot repeat a streamed tool call. Never infer this from a
        // model name, a 5xx, or an answer that was already accepted.
        if hosted.is_none() && matches!(status, 400 | 404 | 405 | 422) && crate::responses::required_by(&body_text) {
            {
                let mut current = client.learned.write();
                if current.generation == learned.generation {
                    current.responses = true;
                }
            }
            drop(busy);
            return crate::responses::stream(client, messages, tools, options).await;
        }
        if status == 402 && adaptive_retries < MAX_ADAPTIVE_RETRIES {
            if let Some(cap) = affordable_tokens(&body_text).filter(|c| learned.token_cap.is_none_or(|old| *c < old)) {
                learned.token_cap = Some(cap);
                adaptive_retries += 1;
                continue;
            }
        }
        // 422: Mistral and other pydantic servers refuse unknown fields with it.
        if !matches!(status, 400 | 422) || adaptive_retries >= MAX_ADAPTIVE_RETRIES {
            return Err(LlmError::Status { status, body: body_text });
        }
        adaptive_retries += 1;
        match ThinkingProfile::parse_api_error(&body_text) {
            Some(taught) if fields == Fields::All && Some(&taught) != client.profile().as_ref() => client.set_profile(taught),
            _ => {
                if !learned.learn(&body_text, &body) {
                    if fields == Fields::Standard {
                        return Err(LlmError::Status { status, body: body_text });
                    }
                    fields = fields.fewer();
                    learned.fields = Some(fields);
                }
            }
        }
    };
    let preview_tools = if progress { tools.iter().map(|s| s.name.clone()).collect() } else { Vec::new() };
    Ok(pump(resp, busy, Decoder { hosted: hosted.is_some(), preview_tools, ..Default::default() }, options))
}

#[derive(Default)]
struct Decoder {
    preview_tools: Vec<String>,
    hosted: bool,
    usage: Option<crate::types::Usage>,
    sse: SseDecoder,
    parser: ChunkParser,
    /// Unknown until the first byte that is not blank: `{` is a server that
    /// ignored `stream: true` and answered with one JSON reply.
    whole_reply: Option<bool>,
    reply: Vec<u8>,
    saw_done: bool,
    failed: bool,
    malformed: Malformed,
}

impl Decoder {
    fn payloads(&mut self, payloads: Vec<String>) -> Vec<Result<LlmEvent, LlmError>> {
        let mut events = Vec::new();
        for payload in payloads {
            if self.failed {
                break;
            }
            if payload.trim() == "[DONE]" {
                self.saw_done = true;
                self.parser.end(&mut events);
                continue;
            }
            // Parsed once, for the error check and the events both.
            let Ok(chunk) = serde_json::from_str::<serde_json::Value>(&payload) else {
                // One unreadable chunk is dropped; the chunks that carry the
                // finish reason may still be coming. A run of them means those
                // are among the ones being lost.
                if self.malformed.bad() {
                    self.failed = true;
                    let mut out: Vec<_> = events.into_iter().map(Ok).collect();
                    out.push(Err(self.malformed.message()));
                    return out;
                }
                // Dropped for tolerance, which is what makes this necessary: the
                // frame that said why the answer ended is among the ones that may
                // be lost, so a `[DONE]` after it cannot be called a clean stop.
                self.parser.note_lost_frame();
                continue;
            };
            self.malformed.ok();
            // Failures after the 200 (context overflow, crash) arrive in-stream.
            if let Some(msg) = stream_error(&chunk) {
                self.failed = true;
                let mut out: Vec<_> = events.into_iter().map(Ok).collect();
                out.push(Err(LlmError::Stream(msg)));
                return out;
            }
            if !self.preview_tools.is_empty() {
                if let Some(frame) = chunk.pointer("/flashinference/tool_progress") {
                    if frame.is_null() {
                        events.push(LlmEvent::ToolPreview(None));
                    } else if let (Some(name), Some(bytes)) = (frame["name"].as_str(), frame["bytes"].as_u64()) {
                        if name.len() <= 128 && self.preview_tools.iter().any(|known| known == name) {
                            events.push(LlmEvent::ToolPreview(Some(crate::ToolPreview {
                                name: name.to_owned(), bytes: usize::try_from(bytes).unwrap_or(usize::MAX),
                            })));
                        }
                    }
                }
            }
            if self.hosted {
                if let Some(update) = crate::TaskEvent::from_chunk(&chunk) {
                    events.push(LlmEvent::Task(update));
                }
            }
            // Tool calls written as text are caught by the loop's scanner, not here.
            self.parser.feed_value(chunk, &mut events);
        }
        events.into_iter().filter_map(|event| {
            if let LlmEvent::Usage(snapshot) = event {
                self.usage.get_or_insert_with(Default::default).merge_latest(snapshot);
                None
            } else {
                Some(Ok(event))
            }
        }).collect()
    }
}

impl WireDecoder for Decoder {
    fn feed(&mut self, bytes: &[u8]) -> Vec<Result<LlmEvent, LlmError>> {
        if self.failed {
            return Vec::new();
        }
        if self.whole_reply.is_none() {
            let first = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes).iter().find(|b| !b.is_ascii_whitespace());
            self.whole_reply = first.map(|&b| b == b'{');
        }
        if self.whole_reply == Some(true) {
            if self.reply.len().saturating_add(bytes.len()) > crate::client::MAX_FRAME_BYTES {
                self.reply.clear();
                self.failed = true;
                return vec![Err(LlmError::Stream("response body exceeded the byte limit".into()))];
            }
            self.reply.extend_from_slice(bytes);
            return Vec::new();
        }
        match self.sse.feed(bytes) {
            Ok(events) => self.payloads(events.into_iter().map(|(_, d)| d).collect()),
            Err(err) => {
                self.failed = true;
                vec![Err(err)]
            }
        }
    }

    fn finish(&mut self) -> Vec<Result<LlmEvent, LlmError>> {
        let payloads = if self.whole_reply == Some(true) {
            let raw = self.reply.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&self.reply);
            let reply = String::from_utf8_lossy(raw).into_owned();
            // One reply, or one chunk per line from a server that streams without SSE.
            if serde_json::from_str::<serde::de::IgnoredAny>(&reply).is_ok() {
                vec![reply]
            } else {
                reply.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect()
            }
        } else {
            match self.sse.finish() {
                Ok(events) => events.into_iter().map(|(_, d)| d).collect(),
                Err(err) => {
                    self.failed = true;
                    return vec![Err(err)];
                }
            }
        };
        let mut out = self.payloads(payloads);
        if !self.failed {
            out.extend(self.parser.finish().into_iter().map(Ok));
            if let Some(usage) = self.usage.take() {
                out.push(Ok(LlmEvent::Usage(usage)));
            }
            // No finish reason and no `[DONE]`: the body stopped mid-answer.
            // Servers that ignore `stream: true` are covered too, as their
            // one reply carries a finish reason or this says the same.
            if !self.parser.saw_terminal() {
                self.failed = true;
                out.push(Err(LlmError::Stream(crate::client::CLOSED_EARLY.into())));
            }
        }
        out
    }

    fn saw_terminal(&self) -> bool {
        self.parser.saw_terminal()
    }

    fn stream_complete(&self) -> bool {
        self.saw_done || self.failed
    }
}

fn body_at(
    client: &Client,
    messages: &[ChatMessage],
    tools: &[ToolSpec],
    options: &TurnOptions,
    fields: Fields,
    learned: &Learned,
) -> serde_json::Value {
    let current_model = client.model();
    let current_profile = client.profile().unwrap_or_default();
    let resolved_effort = client.resolve_effort(messages, options);

    // Kind of server, not its address: a remote llama-server still caches
    // prompts, a hosted API tunnelled to localhost does not.
    let is_local_or_lmstudio = client.server_kind().runs_local_models()
        || current_profile.protocol == ThinkingProtocol::LmStudio
        || current_profile.protocol == ThinkingProtocol::BooleanFlag;

    // Always replay `reasoning_content` across turns (not just the latest tool
    // chain) so prompt/KV prefix caching stays warm on local servers
    // (FlashInference/llama.cpp/vLLM) and cloud providers alike. Providers that
    // reject `reasoning_content` in input messages are caught by `no_reasoning_replay`.
    let mut has_system = false;
    let mut msgs: Vec<serde_json::Value> = messages
        .iter()
        .map(|m| match m.role {
            Role::Tool => serde_json::json!({
                "role": "tool",
                "tool_call_id": m.tool_call_id,
                "content": m.content,
            }),
            Role::Assistant => {
                let mut v = serde_json::json!({ "role": "assistant", "content": m.content });
                if let Some(ref r) = m.reasoning {
                    if !r.trim().is_empty() {
                        v["reasoning_content"] = serde_json::json!(r);
                    }
                }
                if !m.tool_calls.is_empty() {
                    v["tool_calls"] = serde_json::Value::Array(
                        m.tool_calls
                            .iter()
                            .map(|c| {
                                serde_json::json!({
                                    "id": c.id,
                                    "type": "function",
                                    "function": {
                                        "name": c.name,
                                        "arguments": c.args_json,
                                    },
                                })
                            })
                            .collect(),
                    );
                }
                v
            }
            Role::System => {
                has_system = true;
                // Sent unchanged regardless of thinking: the system prompt is the cache
                // prefix, and rewriting it made the server re-read the whole conversation.
                // The per-turn instruction goes at the end instead.
                serde_json::json!({ "role": "system", "content": m.content })
            }
            Role::User => {
                if m.images.is_empty() {
                    serde_json::json!({ "role": "user", "content": m.content })
                } else {
                    // Text first, so the question is read before the image.
                    let mut parts = Vec::new();
                    if !m.content.trim().is_empty() {
                        parts.push(serde_json::json!({ "type": "text", "text": m.content }));
                    }
                    for url in &m.images {
                        parts.push(serde_json::json!({
                            "type": "image_url",
                            "image_url": { "url": url }
                        }));
                    }
                    serde_json::json!({ "role": "user", "content": parts })
                }
            }
        })
        .collect();

    if !has_system && is_local_or_lmstudio {
        msgs.insert(0, serde_json::json!({
            "role": "system",
            "content": "You are FlashAgent, a local coding assistant."
        }));
    }

    let mut body = serde_json::json!({
        "model": current_model,
        "messages": msgs,
        "stream": true,
        "stream_options": { "include_usage": true },
    });

    // OpenRouter prices the turn itself and only says so when asked, with
    // `usage: {include: true}` in the body. `stream_options` is what OpenAI
    // takes; OpenRouter ignores it, so without this the cost never arrives and
    // the ledger records nothing. Its host, not its protocol or its port: every
    // one of these servers speaks the same protocol, and the field is refused
    // by name elsewhere.
    if crate::protocol::host_matches(&client.base_url(), "openrouter.ai") {
        body["usage"] = serde_json::json!({ "include": true });
    }

    if let Some(t) = options.temperature {
        body["temperature"] = serde_json::json!(t);
    }
    if let Some(mt) = options.max_tokens {
        body["max_tokens"] = serde_json::json!(mt);
    }
    // The seed of the sampling: the same seed and the same request give the
    // same answer, which is what makes a run repeatable.
    if let Some(seed) = options.seed {
        body["seed"] = serde_json::json!(seed);
    }
    if fields == Fields::Standard {
        return finish(body, tools, learned);
    }

    // Keeps prefix KV cache reuse high (f_keep >= 0.9).
    if is_local_or_lmstudio {
        body["cache_prompt"] = serde_json::json!(true);
        body["prompt_cache"] = serde_json::json!(true);
    }

    if fields == Fields::All {
        if let Some(p) = options.top_p {
            body["top_p"] = serde_json::json!(p);
        }
        if let Some(k) = options.top_k {
            body["top_k"] = serde_json::json!(k);
        }
        if let Some(rp) = options.repeat_penalty {
            body["repeat_penalty"] = serde_json::json!(rp);
            body["repetition_penalty"] = serde_json::json!(rp);
        }
        if let Some(pp) = options.presence_penalty {
            body["presence_penalty"] = serde_json::json!(pp);
        }
        if let Some(mp) = options.min_p {
            body["min_p"] = serde_json::json!(mp);
        }
    }

    // Gemini shows its thinking only when asked to, effort or not.
    if resolved_effort.is_none() && current_profile.protocol == ThinkingProtocol::Gemini {
        current_profile.apply_to_request(&mut body, "auto");
    }
    if let Some(ref effort_str) = resolved_effort {
        let is_off = effort_str == "off" || effort_str == "disabled" || effort_str == "none" || effort_str == "false" || effort_str == "0";
        if current_profile.supported {
            current_profile.apply_to_request(&mut body, effort_str);
        } else if (is_local_or_lmstudio || current_profile.is_unreported()) && is_off {
            // No explicit profile on a local server: turn thinking off so small models
            // do not spend their token budget on it.
            body["reasoning"] = serde_json::json!("off");
            body["reasoning_effort"] = serde_json::json!("none");
            body["enable_thinking"] = serde_json::json!(false);
            body["chat_template_kwargs"] = serde_json::json!({ "thinking": false, "enable_thinking": false });
            body["chat_template_config"] = serde_json::json!({ "thinking": false, "enable_thinking": false });
        }
    }

    finish(body, tools, learned)
}

fn finish(mut body: serde_json::Value, tools: &[ToolSpec], learned: &Learned) -> serde_json::Value {
    learned.apply(&mut body);
    with_tools(body, tools)
}

fn with_tools(mut body: serde_json::Value, tools: &[ToolSpec]) -> serde_json::Value {
    if !tools.is_empty() {
        body["tools"] = tools_json(tools);
    }
    body
}

/// The function-tool list, which Ollama's own API takes as it is.
pub(crate) fn tools_json(tools: &[ToolSpec]) -> serde_json::Value {
    serde_json::Value::Array(
        tools
            .iter()
            .map(|t| {
                serde_json::json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": serde_json::from_str::<serde_json::Value>(&t.parameters_json)
                            .unwrap_or(serde_json::json!({})),
                    },
                })
            })
            .collect(),
    )
}

/// Google's own list beside its compatible endpoint
/// (`…/v1beta/openai` → `…/v1beta/models`), asked with Google's key header:
/// it is the one that knows each model's context and whether it thinks.
async fn discover_gemini(client: &Client, generation: u64) -> Option<ServerDiscovery> {
    let base = client.base_url();
    let root = base.strip_suffix("/openai")?;
    if !root.contains("generativelanguage.googleapis.com") {
        return None;
    }
    let url = format!("{root}/models?pageSize=1000");
    let mut headers = reqwest::header::HeaderMap::new();
    if let Some(value) = client.api_key().and_then(|k| reqwest::header::HeaderValue::from_str(&k).ok()) {
        headers.insert("x-goog-api-key", value);
    }
    let val = client.get_json(&url, &headers, Duration::from_secs(5)).await?;
    apply_listing(client, generation, &url, &val, None).await
}

/// A server on this machine or network answers at once; a cloud API's list
/// (OpenRouter's is 750 KB) needs seconds.
fn listing_timeout(base: &str) -> Duration {
    Duration::from_millis(if crate::protocol::is_local_url(base) { 1500 } else { 15_000 })
}

/// OpenCode serves one catalog for the console and one for Go, and neither
/// sits under the base the documentation gives for a request:
/// `/inference/openai/v1` and `/inference/go/openai/v1` answer 404 at `/models`,
/// while `/inference/v1/models` and `/inference/go/v1/models` list every model.
/// The host is the same, so the catalog is derived from it and a base copied
/// out of the docs still lists its models.
fn opencode_catalogs(base: &str) -> Vec<String> {
    if !crate::protocol::host_matches(base, "opencode.ai") {
        // A lookalike in the path or another host is another server.
        return Vec::new();
    }
    let Some(parsed) = crate::protocol::parse_url(base) else { return Vec::new() };
    let path = parsed.path().trim_start_matches('/');
    let catalog = if path.starts_with("inference/go/") {
        "inference/go/v1"
    } else if path.starts_with("inference/") {
        "inference/v1"
    } else {
        return Vec::new();
    };
    let origin = crate::protocol::url_origin(base);
    let url = format!("{origin}/{catalog}/models");
    // A base that is the catalog's own is already probed as `{base}/models`.
    (url != format!("{base}/models")).then_some(url).into_iter().collect()
}

/// Tries LM Studio's `/api/v1/models` and `/api/v0/models`, then the standard `/models`.
pub(crate) async fn discover(client: &Client, generation: u64) -> Option<ServerDiscovery> {
    if let Some(disc) = discover_gemini(client, generation).await {
        return Some(disc);
    }
    let base = api_base(client);
    let root = base.strip_suffix("/v1").unwrap_or(&base).to_string();
    let headers = headers(client);
    let wait = listing_timeout(&base);
    let probe = |url: String| {
        let headers = headers.clone();
        async move {
            let val = client.get_json(&url, &headers, wait).await;
            (url, val)
        }
    };
    // This gateway publishes a single OpenAI list. Avoid three extra
    // authenticated probes of unrelated paths on every new connection.
    if crate::protocol::url_host(&base).as_deref() == Some("bansos.gratis") {
        let (url, listing) = probe(format!("{base}/models")).await;
        if let Some(val) = listing {
            if let Some(disc) = apply_listing(client, generation, &url, &val, None).await {
                return Some(disc);
            }
        }
        return without_listing(client, generation, &base, &headers).await;
    }
    let v0_url = format!("{root}/api/v0/models");

    let cached = client.working_models_url.read().clone();
    if let Some(url) = cached {
        if let (_, Some(val)) = probe(url.clone()).await {
            let extra = if url.ends_with("/api/v1/models") { probe(v0_url.clone()).await.1 } else { None };
            if let Some(disc) = apply_listing(client, generation, &url, &val, extra.as_ref()).await {
                return Some(disc);
            }
        }
        *client.working_models_url.write() = None;
    }

    let mut candidates: Vec<String> = Vec::with_capacity(4);
    for url in [format!("{root}/api/v1/models"), v0_url.clone(), format!("{base}/models"), format!("{root}/models")] {
        if !candidates.contains(&url) {
            candidates.push(url);
        }
    }
    for url in opencode_catalogs(&base) {
        if !candidates.contains(&url) {
            candidates.push(url);
        }
    }
    let results = futures::future::join_all(candidates.into_iter().map(probe)).await;
    let v0 = results.iter().find(|(u, v)| *u == v0_url && v.is_some()).and_then(|(_, v)| v.as_ref());
    for (url, val) in &results {
        let Some(val) = val else { continue };
        let extra = if url.ends_with("/api/v1/models") { v0 } else { None };
        if let Some(disc) = apply_listing(client, generation, url, val, extra).await {
            return Some(disc);
        }
    }

    without_listing(client, generation, &base, &headers).await
}

async fn without_listing(client: &Client, generation: u64, base: &str, headers: &reqwest::header::HeaderMap) -> Option<ServerDiscovery> {
    // Nothing listed. Before calling the server dead, find out whether it is
    // merely slow: a cloud list that outran its timeout is a server that is
    // working, and the status bar saying "no answer" while it streams is the
    // kind of lie that sends someone to reboot a machine that is fine.
    if reachable_without_listing(client, base, headers).await {
        // Through the same gate as a real listing: if the endpoint changed while
        // the probe was in flight, this answer belongs to a server nobody is
        // talking to any more.
        if client.generation() == generation {
            let disc = ServerDiscovery {
                base_url: base.to_owned(),
                reachable_without_listing: true,
                ..Default::default()
            };
            client.adopt_discovery(&disc);
            return Some(disc);
        }
    }
    None
}

/// Whether anything at all answers at the endpoint. Any HTTP status counts: a
/// 401 or a 404 still means the connection was made and a server replied.
async fn reachable_without_listing(client: &Client, base: &str, headers: &reqwest::header::HeaderMap) -> bool {
    let root = base.trim_end_matches('/');
    client.is_reachable(&format!("{root}/models"), headers, Duration::from_secs(5)).await
}

/// A model list that answered at `url`; `extra_v0` is LM Studio's older list,
/// which knows things the newer one does not.
async fn apply_listing(
    client: &Client,
    generation: u64,
    url: &str,
    val: &serde_json::Value,
    extra_v0: Option<&serde_json::Value>,
) -> Option<ServerDiscovery> {
    // OpenRouter's list is also at `/api/v1/models`; only LM Studio's answer
    // has a `models` array or a per-model load `state`.
    let lm_studio_shape = val.get("models").is_some_and(|m| m.is_array())
        || val["data"].as_array().is_some_and(|d| d.iter().any(|m| m.get("state").is_some() || m.get("loaded_instances").is_some()));
    let kind = if (url.ends_with("/api/v1/models") || url.ends_with("/api/v0/models")) && lm_studio_shape {
        ServerKind::LmStudio
    } else if val["data"].as_array().is_some_and(|d| d.iter().any(|m| m["owned_by"] == "llamacpp")) {
        ServerKind::LlamaCpp
    } else {
        ServerKind::Other
    };

    let mut models = crate::thinking::parse_server_models(val);
    if let Some(extra) = extra_v0 {
        models = crate::thinking::merge_server_models(models, crate::thinking::parse_server_models(extra));
    }
    if models.is_empty() {
        return None;
    }
    if kind == ServerKind::Other && extra_v0.is_none() {
        crate::catalog::enrich(url, val, &mut models).await;
    }
    client.settle_discovery(generation, models, kind, Some(url.to_string()))
}

/// Live probing via `/chat/completions` is disabled: sending synthetic base64
/// PNG probes thrashes local KV caches and burns cloud credits.
pub(crate) async fn measure_image_cost(
    _client: &Client,
    _probe_png: &[u8],
    _width: u32,
    _height: u32,
) -> Option<(f32, f32)> {
    None
}

pub(crate) fn stream_error(v: &serde_json::Value) -> Option<String> {
    let err = v.get("error").filter(|e| !e.is_null())?;
    Some(match err {
        serde_json::Value::String(s) => s.clone(),
        other => other
            .get("message")
            .and_then(|m| m.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| other.to_string()),
    })
}

/// A local server for tests that answers every request from a script and
/// keeps what it was sent.
#[cfg(test)]
pub(crate) mod test_server {
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[derive(Debug, Clone)]
    pub(crate) struct Request {
        pub method: String,
        pub path: String,
        pub body: String,
    }

    impl Request {
        pub fn json(&self) -> serde_json::Value {
            serde_json::from_str(&self.body).unwrap_or_default()
        }
    }

    pub(crate) type Log = Arc<Mutex<Vec<Request>>>;

    /// `answer` gives the status line, the content type and the body. The
    /// address has no path.
    pub(crate) async fn serve<F>(answer: F) -> (String, Log)
    where
        F: Fn(&Request) -> (&'static str, &'static str, String) + Send + Sync + 'static,
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let log: Log = Arc::default();
        let seen = log.clone();
        let answer = Arc::new(answer);
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let (seen, answer) = (seen.clone(), answer.clone());
                tokio::spawn(async move {
                    let Some(req) = read_request(&mut sock).await else { return };
                    seen.lock().unwrap().push(req.clone());
                    let (status, content_type, body) = answer(&req);
                    let head = format!("HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(body.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), log)
    }

    async fn read_request(sock: &mut tokio::net::TcpStream) -> Option<Request> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 16384];
        let head_end = loop {
            let n = sock.read(&mut chunk).await.ok()?;
            if n == 0 {
                return None;
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
        let length = head
            .lines()
            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()))
            .unwrap_or(0);
        while buf.len() < head_end + length {
            let n = sock.read(&mut chunk).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        let mut first = head.lines().next()?.split_whitespace();
        Some(Request {
            method: first.next()?.to_string(),
            path: first.next()?.to_string(),
            body: String::from_utf8_lossy(&buf[head_end..]).to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{ApiProtocol, Endpoint};
    use crate::types::FinishReason;
    use crate::LlmBackend;
    use futures::StreamExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn discover_tasks(llm: &Client, url: &str, owner: &str, version: u8) {
        let caps = serde_json::json!({"provider":owner,"version":version,"supported":true,"remaining_ms":true,"model_selects_effort":true});
        let models = crate::thinking::parse_server_models(&serde_json::json!({"data":[
            {"id":"q","capabilities":{"persistent":caps,"tool_progress":caps}},
            {"id":"q-extra"}
        ]}));
        llm.adopt_discovery(&ServerDiscovery { base_url:url.into(),models,..Default::default() });
    }

    #[test]
    fn task_discovery_requires_endpoint_model_provider_and_version() {
        let url = "http://localhost:1234/v1";
        let llm = client(url,"q");
        for (base,owner,version) in [(url,"other",1),(url,"flashinference",2),("http://localhost:1234/ru/v1","flashinference",1)] {
            discover_tasks(&llm,base,owner,version);
            assert!(llm.flash_inference().is_none());
            assert!(!llm.tool_progress());
        }
        discover_tasks(&llm,url,"flashinference",1);
        assert!(llm.flash_inference().unwrap().model_selects_effort);
        assert!(llm.tool_progress());
        llm.set_model("q-extra");
        assert!(llm.flash_inference().is_none());
        assert!(!llm.tool_progress());
        llm.set_model("q");
        assert!(llm.tool_progress());
        let url = "http://localhost:1234/v1/responses";
        let other = client(url,"q");
        discover_tasks(&other,url,"flashinference",1);
        assert!(!other.tool_progress());
        assert!(other.flash_inference().is_none());
    }

    #[tokio::test]
    async fn only_negotiated_tasks_send_clock_and_read_progress() {
        let (url, seen) = test_server::serve(|_| {
            let mut s = String::new();
            for value in [
                serde_json::json!({"persistent":{"phase":"started","data":{"stream_key":"secret","remaining_ms":4000}}}),
                serde_json::json!({"persistent":{"phase":"effort","data":{"source":"model","level":"xhigh","selector_ms":11.5}}}),
                serde_json::json!({"persistent":{"phase":"effort","data":{"source":"model","level":"malicious"}}}),
                serde_json::json!({"flashinference":{"tool_progress":{"name":"unknown","bytes":8000}}}),
                serde_json::json!({"flashinference":{"tool_progress":{"name":"read","bytes":1024}}}),
                serde_json::json!({"flashinference":{"tool_progress":null}}),
            ] {
                let mut chunk = value;
                chunk["choices"] = serde_json::json!([{"index":0,"delta":{},"finish_reason":null}]);
                s.push_str(&format!("data: {chunk}\n\n"));
            }
            s.push_str("data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n");
            ("200 OK","text/event-stream",s)
        }).await;
        let llm=client(&url,"q");
        let opts=TurnOptions {task:Some(crate::TaskWindow::new(Some(Duration::from_secs(60)))),
            custom_effort:Some("low".into()),thinking:crate::ThinkingEffort::Off,..Default::default()};
        let tools=[ToolSpec{name:"read".into(),description:"read".into(),parameters_json:"{}".into()}];
        let msgs=[ChatMessage::user("check")];
        let plain=collect(stream(&llm,&msgs,&tools,&opts).await.unwrap()).await;
        assert!(!plain.iter().any(|ev|matches!(ev,LlmEvent::Task(_)|LlmEvent::ToolPreview(_))));
        discover_tasks(&llm,&url,"flashinference",1);
        let events=collect(stream(&llm,&msgs,&tools,&opts).await.unwrap()).await;
        assert!(!format!("{events:?}").contains("secret"));
        assert_eq!(events.iter().filter(|e|matches!(e,LlmEvent::Task(_))).count(),2);
        assert!(events.contains(&LlmEvent::Task(crate::TaskEvent::Effort{level:"xhigh",selector_ms:12})));
        assert!(events.contains(&LlmEvent::ToolPreview(Some(crate::ToolPreview{name:"read".into(),bytes:1024}))));
        assert_eq!(events.iter().filter(|e|matches!(e,LlmEvent::ToolPreview(_))).count(),2);
        assert!(!events.iter().any(|e|matches!(e,LlmEvent::ToolCallDelta{..})));
        let _ = collect(stream(&llm,&msgs,&[],&TurnOptions::default()).await.unwrap()).await;
        let requests=seen.lock().unwrap();
        assert_eq!(requests.len(),3);
        let plain=requests[0].json();
        assert!(plain.pointer("/reasoning/experimental").is_none());
        assert!(plain.get("flashinference_tool_progress").is_none());
        let hosted=requests[1].json();
        assert_eq!(hosted["flashinference_tool_progress"],true);
        assert!(hosted.get("reasoning_effort").is_none() && hosted["reasoning"].get("effort").is_none());
        assert!(hosted.get("enable_thinking").is_none());
        let p=&hosted["reasoning"]["experimental"]["persistent"];
        assert_eq!(p["deadline"],"24h");
        assert!((1..=60000).contains(&p["remaining_ms"].as_u64().unwrap()));
        assert!(requests[2].json().get("flashinference_tool_progress").is_none());
        assert!(requests[2].json().pointer("/reasoning/experimental").is_none());
    }

    #[test]
    fn a_documented_opencode_base_still_finds_the_catalog() {
        // The docs give `/inference/openai/v1` as the endpoint, and it answers
        // 404 at `/models`: the catalog is one path up, on the same host.
        assert_eq!(opencode_catalogs("https://opencode.ai/inference/openai/v1"), vec!["https://opencode.ai/inference/v1/models"]);
        assert_eq!(opencode_catalogs("https://opencode.ai/inference/anthropic/v1"), vec!["https://opencode.ai/inference/v1/models"]);
        assert_eq!(opencode_catalogs("https://opencode.ai/inference/go/openai/v1"), vec!["https://opencode.ai/inference/go/v1/models"]);
        assert_eq!(
            opencode_catalogs("https://staging.opencode.ai/inference/openai/v1"),
            vec!["https://staging.opencode.ai/inference/v1/models"],
            "a subdomain keeps its own host"
        );
        assert!(opencode_catalogs("https://opencode.ai/inference/v1").is_empty(), "that base is its own catalog");
        assert!(opencode_catalogs("https://opencode.ai/inference/go/v1").is_empty());
        assert!(opencode_catalogs("https://example.com/inference/openai/v1").is_empty(), "another host is another server");
        assert!(opencode_catalogs("https://example.com/opencode.ai/inference/openai/v1").is_empty(), "a path is not a host");
    }

    fn client(url: impl Into<String>, model: &str) -> Client {
        Client::new(Endpoint::new(ApiProtocol::OpenAi, url, None), model)
    }

    fn body(client: &Client, messages: &[ChatMessage], tools: &[ToolSpec], options: &TurnOptions) -> serde_json::Value {
        let learned = client.learned.read().clone();
        body_at(client, messages, tools, options, Fields::All, &learned)
    }

    /// The limit of the answer and the seed of the sampling reach the server.
    /// Without them the owner has no way to say how much the model may write
    /// or to make a run repeatable.
    #[test]
    fn the_limit_of_the_answer_and_the_seed_reach_the_server() {
        let c = client("https://api.openai.com/v1", "gpt-4o");
        let opts = TurnOptions { max_tokens: Some(4096), seed: Some(42), ..Default::default() };
        let body = body(&c, &[ChatMessage::user("hi")], &[], &opts);
        assert_eq!(body["max_tokens"], 4096);
        assert_eq!(body["seed"], 42);
    }

    /// Nothing is said about them until the owner says it: a server that
    /// does not know the fields must not see them.
    #[test]
    fn no_limit_and_no_seed_are_not_mentioned() {
        let c = client("https://api.openai.com/v1", "gpt-4o");
        let body = body(&c, &[ChatMessage::user("hi")], &[], &TurnOptions::default());
        assert!(body.get("max_tokens").is_none(), "{body}");
        assert!(body.get("seed").is_none(), "{body}");
    }

    #[test]
    fn responses_learning_is_monotonic_and_preserves_concurrent_chat_fields() {
        let mut current = Learned { fields: Some(Fields::All), token_cap: Some(1024), ..Default::default() };
        let full = current.clone();
        let mut recovered = current.clone();
        recovered.responses_visible_only = true;
        recovered.responses_dropped.push("temperature");
        current.responses = true;
        current.responses_dropped.push("top_p");
        current.fields = Some(Fields::Standard);
        current.dropped.push("top_k");
        current.completion_tokens = true;
        current.no_reasoning_replay = true;
        current.token_cap = Some(512);
        let mut expected = current.clone();
        expected.responses_visible_only = true;
        expected.responses_dropped.push("temperature");
        recovered.clone().merge_responses(&mut current);
        recovered.merge_responses(&mut current);
        full.merge_responses(&mut current);
        assert_eq!(current, expected, "a stale success may add knowledge, never erase it");
    }

    #[test]
    fn a_learned_state_reset_rejects_in_flight_updates_from_either_adapter() {
        let mut current = Learned {
            responses_visible_only: true, responses_dropped: vec!["temperature"],
            dropped: vec!["top_k"], token_cap: Some(512), ..Default::default()
        };
        let stale = current.clone();
        current.reset();
        let expected = current.clone();
        stale.clone().merge_responses(&mut current);
        stale.merge_into(&mut current);
        assert_eq!(current, expected);
    }

    #[test]
    fn a_learned_cap_only_limits_a_reply_the_owner_bounded() {
        let c = client("https://api.openai.com/v1", "gpt-4o");
        *c.learned.write() = Learned { token_cap: Some(68094), ..Default::default() };
        let unbounded = body(&c, &[ChatMessage::user("hi")], &[], &TurnOptions::default());
        assert!(unbounded.get("max_tokens").is_none(), "a cap the owner did not ask for was added: {unbounded}");
        let asked = TurnOptions { max_tokens: Some(131072), ..Default::default() };
        let bounded = body(&c, &[ChatMessage::user("hi")], &[], &asked);
        assert_eq!(bounded["max_tokens"], 68094, "the cap learned from a 402 did not limit the reply");
    }

    #[test]
    fn a_lost_finish_frame_over_the_openai_path_is_not_a_clean_stop() {
        // This reader parses payloads itself and never goes through
        // `ChunkParser::feed`, so the frame that says why the answer ended is
        // lost the same way but has to be noticed here. OpenRouter speaks this
        // protocol, so a gap in this reader is a gap in the real thing.
        let mut d = Decoder::default();
        let events = d.payloads(vec![
            r#"{"choices":[{"delta":{"content":"part one"}}]}"#.into(),
            "{ this frame carries the finish reason but is not json".into(),
            "[DONE]".into(),
        ]);
        let all: Vec<LlmEvent> = events.into_iter().map(|e| e.expect("no error expected")).collect();
        assert!(
            !all.iter().any(|e| matches!(e, LlmEvent::Done(FinishReason::Stop))),
            "a clean stop after the finish frame was lost: {all:?}"
        );
        // The text that did arrive is still the user's; only the ending is unproven.
        assert!(
            all.iter().any(|e| matches!(e, LlmEvent::TextDelta(t) if t.contains("part one"))),
            "the readable part of the answer was thrown away with the frame: {all:?}"
        );
    }

    #[test]
    fn keepalive_noise_on_the_openai_path_still_finishes_cleanly() {
        // The other half of the tolerance: noise followed by more real frames is
        // a gateway keeping the connection warm, not a lost end.
        let mut d = Decoder::default();
        let events = d.payloads(vec![
            r#"{"choices":[{"delta":{"content":"a"}}]}"#.into(),
            "ping".into(),
            r#"{"choices":[{"delta":{"content":"b"},"finish_reason":"stop"}]}"#.into(),
            "[DONE]".into(),
        ]);
        let all: Vec<LlmEvent> = events.into_iter().map(|e| e.expect("no error expected")).collect();
        assert!(
            all.iter().any(|e| matches!(e, LlmEvent::Done(FinishReason::Stop))),
            "keepalive noise cost the stream its clean finish: {all:?}"
        );
    }

    #[test]
    fn a_message_with_a_picture_is_sent_as_content_parts() {
        let llm = client("http://localhost:1234/v1", "vlm");
        let mut msg = ChatMessage::user("why does this frame look wrong?");
        msg.images.push("data:image/png;base64,AAAA".to_string());
        let body = body(&llm, &[msg], &[], &TurnOptions::default());
        let user = body["messages"].as_array().unwrap().iter().find(|m| m["role"] == "user").unwrap().clone();
        let parts = user["content"].as_array().expect("content is a list of parts");
        assert_eq!(parts[0]["type"], "text", "the question comes before the picture it is about");
        assert_eq!(parts[0]["text"], "why does this frame look wrong?");
        assert_eq!(parts[1]["type"], "image_url");
        assert_eq!(parts[1]["image_url"]["url"], "data:image/png;base64,AAAA");
    }

    #[test]
    fn an_image_only_message_has_no_text_part() {
        let llm = client("http://localhost:1234/v1", "vlm");
        let mut msg = ChatMessage::user("");
        msg.images.push("data:image/png;base64,AAAA".to_string());
        let body = body(&llm, &[msg], &[], &TurnOptions::default());
        let user = body["messages"].as_array().unwrap().iter().find(|m| m["role"] == "user").unwrap().clone();
        let parts = user["content"].as_array().expect("content is a list of parts");
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0]["type"], "image_url");
        assert_eq!(parts[0]["image_url"]["url"], "data:image/png;base64,AAAA");
    }


    #[test]
    fn a_message_without_pictures_is_sent_exactly_as_before() {
        let llm = client("http://localhost:1234/v1", "m");
        let options = TurnOptions { thinking: crate::types::ThinkingEffort::Default, ..Default::default() };
        let body = body(&llm, &[ChatMessage::user("hello")], &[], &options);
        let user = body["messages"].as_array().unwrap().iter().find(|m| m["role"] == "user").unwrap().clone();
        assert_eq!(user["content"], "hello");
    }

    async fn canned_server(status: &'static str, body: &'static str) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hits2 = hits.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                hits2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut buf = vec![0u8; 65536];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        (format!("http://{addr}/v1"), hits)
    }

    #[tokio::test]
    async fn a_stream_counts_as_a_request_until_its_last_byte() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 65536];
            let _ = sock.read(&mut buf).await;
            let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(b"data: {\"choices\":[{\"delta\":{\"content\":\"par\"}}]}\n\n").await;
            let _ = release_rx.await;
            let _ = sock.write_all(b"data: [DONE]\n\n").await;
        });
        let b = client(format!("http://{addr}/v1"), "m");
        assert_eq!(b.requests_in_flight(), 0);
        let mut stream = b.stream(&[ChatMessage::user("hi")], &[]).await.unwrap();
        assert!(matches!(stream.next().await, Some(Ok(LlmEvent::TextDelta(_)))));
        assert_eq!(b.requests_in_flight(), 1, "the server is still sending");
        release_tx.send(()).unwrap();
        while stream.next().await.is_some() {}
        assert_eq!(b.requests_in_flight(), 0, "the stream has ended");
    }

    #[tokio::test]
    async fn a_request_the_server_refuses_is_not_counted_as_running() {
        let (url, _) = canned_server("500 Internal Server Error", "boom").await;
        let b = client(url, "m");
        assert!(b.stream(&[ChatMessage::user("hi")], &[]).await.is_err());
        assert_eq!(b.requests_in_flight(), 0);
    }

    #[tokio::test]
    async fn a_look_at_the_server_that_says_nothing_keeps_what_its_errors_taught() {
        // A listing that does not mention reasoning must not erase a preset list
        // learned from a 400.
        let (url, _) = canned_server("200 OK", r#"{"data":[{"id":"m","state":"loaded"}]}"#).await;
        let learned = crate::thinking::ThinkingProfile {
            presets: vec!["low".into(), "high".into()],
            protocol: crate::thinking::ThinkingProtocol::ReasoningEffort,
            supported: true,
            default_preset: None,
        };
        let b = client(url, "m").with_profile(learned.clone());
        let disc = b.discover_server().await.expect("the listing was read");
        assert!(disc.models[0].thinking.is_unreported(), "the listing says nothing about reasoning");
        assert_eq!(b.profile(), Some(learned), "a look that said nothing replaced what the server's error taught");

        let fresh = client(b.base_url(), "m");
        fresh.discover_server().await.expect("the listing was read");
        assert!(fresh.profile().is_some_and(|p| p.is_unreported()));
    }

    #[tokio::test]
    async fn persistent_400_is_retried_a_bounded_number_of_times() {
        // "[3]" looks like a preset list to the parser; this used to recurse forever.
        let (url, hits) = canned_server("400 Bad Request", r#"{"error":"invalid messages[3].content"}"#).await;
        let b = client(url, "m");
        let res = b.stream(&[ChatMessage::user("hi")], &[]).await;
        assert!(matches!(res, Err(LlmError::Status { status: 400, .. })));
        assert!(hits.load(std::sync::atomic::Ordering::SeqCst) <= 1 + MAX_ADAPTIVE_RETRIES as usize);
    }

    #[tokio::test]
    async fn unrelated_400_never_becomes_a_thinking_profile_and_fallback_drops_extras() {
        // Rejects any body carrying `top_k`, with a bracketed number in the error.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 65536];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let resp = if req.contains("top_k") {
                    let body = r#"{"error":"Unrecognized request argument: top_k (messages[3])"}"#;
                    format!("HTTP/1.1 400 Bad Request\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                } else {
                    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n";
                    format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                };
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        let b = client(format!("http://{addr}/v1"), "m");
        let opts = TurnOptions { top_k: Some(20), temperature: Some(0.5), ..Default::default() };
        let mut stream = b.stream_with_options(&[ChatMessage::user("hi")], &[], &opts).await.expect("recovers without top_k");
        let mut text = String::new();
        while let Some(Ok(ev)) = stream.next().await {
            if let LlmEvent::TextDelta(t) = ev {
                text.push_str(&t);
            }
        }
        assert_eq!(text, "ok");
        assert!(b.profile().is_none(), "learned a bogus profile: {:?}", b.profile());
    }

    #[tokio::test]
    async fn a_field_the_server_names_is_left_out_from_then_on() {
        // A strict cloud API: refuses `top_k` and `max_tokens` by name.
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let log = seen.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let mut buf = vec![0u8; 65536];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                log.lock().unwrap().push(req.clone());
                let resp = if req.contains("\"top_k\"") {
                    let body = r#"{"error":{"message":"Unrecognized request argument supplied: top_k"}}"#;
                    format!("HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                } else if req.contains("\"max_tokens\"") {
                    let body = r#"{"error":{"message":"Unsupported parameter: 'max_tokens' is not supported with this model. Use 'max_completion_tokens' instead."}}"#;
                    format!("HTTP/1.1 422 Unprocessable Entity\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                } else {
                    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n";
                    format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                };
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        let b = client(format!("http://{addr}/v1"), "m");
        let opts = TurnOptions { top_k: Some(20), top_p: Some(0.9), max_tokens: Some(100), ..Default::default() };
        for _ in 0..2 {
            let mut stream = b.stream_with_options(&[ChatMessage::user("hi")], &[], &opts).await.expect("adapts to the server");
            while stream.next().await.is_some() {}
        }
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 4, "two refusals on the first turn, none on the second");
        let last = seen.last().unwrap();
        assert!(last.contains("\"max_completion_tokens\":100") && last.contains("\"top_p\"") && !last.contains("\"top_k\""), "{last}");
    }

    #[tokio::test]
    async fn a_refusal_that_names_no_field_does_not_strip_later_requests() {
        let (url, _) = canned_server(
            "400 Bad Request",
            r#"{"error":{"message":"This model's maximum context length is 8192 tokens."}}"#,
        )
        .await;
        let b = client(url, "m");
        let opts = TurnOptions { top_k: Some(20), ..Default::default() };
        assert!(b.stream_with_options(&[ChatMessage::user("hi")], &[], &opts).await.is_err());
        let learned = b.learned.read().clone();
        assert!(learned.fields.is_none() && learned.dropped.is_empty(), "{learned:?}");
        assert!(body(&b, &[ChatMessage::user("hi")], &[], &opts).get("top_k").is_some());
    }

    #[tokio::test]
    async fn discovery_keeps_the_model_named_exactly_and_knows_openrouter_from_lm_studio() {
        let b = client("https://openrouter.ai/api/v1", "openai/gpt-4o");
        let listing = serde_json::json!({ "data": [
            { "id": "openai/gpt-4o-audio-preview", "context_length": 128000 },
            { "id": "openai/gpt-4o", "context_length": 128000 }
        ] });
        let disc = apply_listing(&b, 0, "https://openrouter.ai/api/v1/models", &listing, None).await.expect("discovered");
        assert_eq!(b.model(), "openai/gpt-4o");
        assert_eq!(disc.kind, crate::thinking::ServerKind::Other);
    }

    #[test]
    fn a_field_is_named_only_as_a_whole_word() {
        assert!(mentions("top_p is not supported", "top_p"));
        assert!(!mentions("unknown field top_probs", "top_p"));
        assert!(!mentions("bad logit_temperature", "temperature"));
    }

    #[tokio::test]
    async fn in_stream_error_payload_surfaces_as_error() {
        let (url, _) = canned_server(
            "200 OK",
            "data: {\"choices\":[{\"delta\":{\"content\":\"par\"}}]}\n\ndata: {\"error\":{\"message\":\"context length exceeded\"}}\n\n",
        )
        .await;
        let b = client(url, "m");
        let mut stream = b.stream(&[ChatMessage::user("hi")], &[]).await.unwrap();
        let mut saw_err = None;
        while let Some(item) = stream.next().await {
            if let Err(e) = item {
                saw_err = Some(e.to_string());
            }
        }
        assert!(saw_err.is_some_and(|e| e.contains("context length exceeded")));
    }

    #[test]
    fn body_includes_tools_and_stream() {
        let b = client("http://localhost:1234/v1", "test-model");
        let body = body(&b, 
            &[ChatMessage::user("hi")],
            &[ToolSpec {
                name: "shell".into(),
                description: "run".into(),
                parameters_json: r#"{"type":"object"}"#.into(),
            }],
            &TurnOptions::default(),
        );
        assert_eq!(body["stream"], true);
        assert_eq!(body["model"], "test-model");
        assert_eq!(body["tools"][0]["function"]["name"], "shell");
    }

    #[test]
    fn body_tool_result_shape() {
        let b = client("http://x/v1", "m");
        let body = body(&b, 
            &[
                ChatMessage::assistant("calling"),
                ChatMessage::tool_result("c1", "out"),
            ],
            &[],
            &TurnOptions::default(),
        );
        assert_eq!(body["messages"][1]["role"], "tool");
        assert_eq!(body["messages"][1]["tool_call_id"], "c1");
    }

    #[test]
    fn body_includes_thinking_effort_when_specified() {
        let b = client("http://localhost:1234/v1", "test-model");
        let body_low = body(&b, 
            &[ChatMessage::user("hi")],
            &[],
            &TurnOptions { thinking: crate::types::ThinkingEffort::Low, ..Default::default() },
        );
        assert_eq!(body_low["reasoning_effort"], "low");

        let b_binary = client("http://localhost:1234/v1", "binary-model")
            .with_profile(crate::thinking::ThinkingProfile {
                presets: vec!["off".into(), "on".into()],
                protocol: crate::thinking::ThinkingProtocol::BooleanFlag,
                supported: true,
                default_preset: None,
            });
        let body_binary = body(&b_binary, 
            &[ChatMessage::user("hi")],
            &[],
            &TurnOptions { thinking: crate::types::ThinkingEffort::Off, ..Default::default() },
        );
        assert_eq!(body_binary["enable_thinking"], false);

        let b_lm = client("http://localhost:1234/v1", "gemma-4")
            .with_profile(crate::thinking::ThinkingProfile {
                presets: vec!["off".into(), "on".into()],
                protocol: crate::thinking::ThinkingProtocol::LmStudio,
                supported: true,
                default_preset: Some("on".into()),
            });
        let body_lm_default = body(&b_lm, 
            &[ChatMessage::user("hi")],
            &[],
            &TurnOptions { thinking: crate::types::ThinkingEffort::Default, ..Default::default() },
        );
        assert_eq!(body_lm_default["reasoning"], "on");
        assert_eq!(body_lm_default["enable_thinking"], true);

        let sys_template = "You are FlashAgent. REASONING INSTRUCTIONS:\n- break down into bold stages\n\nTASK EXECUTION:\n- write clean code";
        let body_lm_auto_hi = body(&b_lm, 
            &[
                ChatMessage::system(sys_template),
                ChatMessage::user("Hello!"),
            ],
            &[],
            &TurnOptions::default(),
        );
        assert_eq!(body_lm_auto_hi["reasoning"], "off");
        assert_eq!(body_lm_auto_hi["enable_thinking"], false);
        assert_eq!(body_lm_auto_hi["chat_template_kwargs"]["enable_thinking"], false);
        let sys_hi = body_lm_auto_hi["messages"][0]["content"].as_str().unwrap();
        assert_eq!(sys_hi, sys_template, "the system prompt is never rewritten: it is the cached prefix");
        let user_hi = body_lm_auto_hi["messages"][1]["content"].as_str().unwrap();
        assert_eq!(user_hi, "Hello!", "user messages are never rewritten: keeps prefix KV cache valid");

        let body_lm_auto_code = body(&b_lm, 
            &[
                ChatMessage::system(sys_template),
                ChatMessage::user("Write a parser function in Rust"),
            ],
            &[],
            &TurnOptions::default(),
        );
        assert_eq!(body_lm_auto_code["reasoning"], "on");
        assert_eq!(body_lm_auto_code["enable_thinking"], true);
        assert_eq!(body_lm_auto_code["chat_template_kwargs"]["enable_thinking"], true);
        let sys_code = body_lm_auto_code["messages"][0]["content"].as_str().unwrap();
        assert_eq!(sys_code, sys_hi, "thinking on or off, the prompt starts with the same bytes");
        assert_eq!(body_lm_auto_code["messages"][1]["content"], "Write a parser function in Rust");

        let body_later = body(&b_lm, 
            &[
                ChatMessage::system(sys_template),
                ChatMessage::user("Write a parser function in Rust"),
                ChatMessage::assistant("Done."),
                ChatMessage::user("thanks"),
            ],
            &[],
            &TurnOptions { thinking: crate::types::ThinkingEffort::Off, ..Default::default() },
        );
        assert_eq!(body_later["messages"][0]["content"], sys_template);
        assert_eq!(body_later["messages"][1]["content"], "Write a parser function in Rust");
        assert_eq!(body_later["messages"][3]["content"], "thanks");

        let body_lm_off = body(&b_lm, 
            &[ChatMessage::user("hi")],
            &[],
            &TurnOptions { thinking: crate::types::ThinkingEffort::Off, ..Default::default() },
        );
        assert_eq!(body_lm_off["reasoning"], "off");
        assert_eq!(body_lm_off["enable_thinking"], false);

        let b_xhigh = client("http://localhost:1234/v1", "xhigh-model")
            .with_profile(crate::thinking::ThinkingProfile {
                presets: vec!["low".into(), "high".into(), "xhigh".into()],
                protocol: crate::thinking::ThinkingProtocol::ReasoningEffort,
                supported: true,
                default_preset: None,
            });
        let body_min = body(&b_xhigh, 
            &[ChatMessage::user("hi")],
            &[],
            &TurnOptions { thinking: crate::types::ThinkingEffort::Off, ..Default::default() },
        );
        assert_eq!(body_min["reasoning_effort"], "low");
        let body_max = body(&b_xhigh, 
            &[ChatMessage::user("hi")],
            &[],
            &TurnOptions { thinking: crate::types::ThinkingEffort::High, ..Default::default() },
        );
        assert_eq!(body_max["reasoning_effort"], "xhigh");

        let body_custom = body(&b_xhigh, 
            &[ChatMessage::user("hi")],
            &[],
            &TurnOptions {
                custom_effort: Some("xhigh".into()),
                ..Default::default()
            },
        );
        assert_eq!(body_custom["reasoning_effort"], "xhigh");
    }

    async fn collect(stream: EventStream) -> Vec<LlmEvent> {
        stream.map(|e| e.expect("no stream error")).collect().await
    }

    fn text_of(events: &[LlmEvent]) -> String {
        events.iter().filter_map(|e| match e { LlmEvent::TextDelta(t) => Some(t.as_str()), _ => None }).collect()
    }

    fn sse(body: &str) -> (&'static str, &'static str, String) {
        ("200 OK", "text/event-stream", body.to_string())
    }

    #[test]
    fn what_the_balance_buys_is_read_from_the_402_text() {
        let said = r#"{"error":{"message":"This request requires more credits, or fewer max_tokens. You requested up to 131072 tokens, but can only afford 68094. To increase, visit https://openrouter.ai/settings/credits"}}"#;
        assert_eq!(affordable_tokens(said), Some(68094));
        assert_eq!(affordable_tokens("can only afford 12 tokens"), None, "a cap too small to answer in is not one");
        assert_eq!(affordable_tokens("insufficient credits"), None);
    }

    #[test]
    fn a_cloud_list_gets_seconds_and_a_server_at_hand_gets_one_and_a_half() {
        assert_eq!(listing_timeout("https://openrouter.ai/api/v1"), Duration::from_secs(15));
        assert_eq!(listing_timeout("http://localhost:1234/v1"), Duration::from_millis(1500));
        assert_eq!(listing_timeout("http://127.0.0.1:8080"), Duration::from_millis(1500));
        assert_eq!(listing_timeout("http://192.168.1.20:11434"), Duration::from_millis(1500));
        assert_eq!(listing_timeout("http://gpu-box.local:8000/v1"), Duration::from_millis(1500));
    }

    #[tokio::test]
    async fn a_402_that_names_the_affordable_reply_is_retried_within_it() {
        // OpenRouter refuses a reply the balance cannot pay for, and says how big one it can.
        let (url, log) = test_server::serve(|req| {
            let asked = req.json()["max_tokens"].as_i64();
            match asked {
                Some(n) if n <= 68094 => sse("data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"),
                _ => (
                    "402 Payment Required",
                    "application/json",
                    r#"{"error":{"message":"You requested up to 131072 tokens, but can only afford 68094. To increase, visit"}}"#.into(),
                ),
            }
        })
        .await;
        let b = client(format!("{url}/v1"), "m");
        let asked = TurnOptions { max_tokens: Some(131072), ..Default::default() };
        let events = collect(b.stream_with_options(&[ChatMessage::user("hi")], &[], &asked).await.expect("the second request goes through")).await;
        assert_eq!(text_of(&events), "ok");
        let sent: Vec<_> = log.lock().unwrap().iter().map(|r| r.json()["max_tokens"].as_i64()).collect();
        assert_eq!(sent, [Some(131072), Some(68094)], "the asked limit first, the affordable one after the 402");

        // Kept: the next turn does not ask for more than the balance buys.
        let events = collect(b.stream_with_options(&[ChatMessage::user("again")], &[], &asked).await.unwrap()).await;
        assert_eq!(text_of(&events), "ok");
        assert_eq!(log.lock().unwrap().len(), 3, "one request, not a refusal and a retry");
    }

    #[tokio::test]
    async fn an_address_typed_without_v1_still_reaches_the_api() {
        // vLLM and LM Studio serve nothing at the root: `http://localhost:8000` means its `/v1`.
        let (url, log) = test_server::serve(|req| match req.path.as_str() {
            "/v1/models" => ("200 OK", "application/json", r#"{"object":"list","data":[{"id":"Qwen/Qwen3-8B","owned_by":"vllm","max_model_len":40960}]}"#.into()),
            "/v1/chat/completions" => sse("data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"),
            _ => ("404 Not Found", "text/plain", "not found".into()),
        })
        .await;
        let b = client(&url, "");
        let disc = b.discover_server().await.expect("the list under /v1 was found");
        assert_eq!(b.model(), "Qwen/Qwen3-8B");
        assert_eq!(disc.models[0].context_length, Some(40960), "vLLM's max_model_len is the window it serves");
        let events = collect(b.stream(&[ChatMessage::user("hi")], &[]).await.unwrap()).await;
        assert_eq!(text_of(&events), "ok");
        assert!(log.lock().unwrap().iter().any(|r| r.method == "POST" && r.path == "/v1/chat/completions"));
        // A URL with a path is used as written.
        assert_eq!(api_base(&client("https://openrouter.ai/api/v1", "m")), "https://openrouter.ai/api/v1");
        assert_eq!(api_base(&client("http://localhost:8080", "m")), "http://localhost:8080/v1");
    }

    #[tokio::test]
    async fn a_server_that_ignores_streaming_is_read_from_its_one_reply() {
        let reply = r#"{"id":"x","object":"chat.completion","choices":[{"index":0,"message":{"role":"assistant","content":"Reading it.","reasoning_content":"plan","tool_calls":[{"id":"c1","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"a.rs\"}"}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":50,"completion_tokens":9}}"#;
        let (url, _) = test_server::serve(move |_| ("200 OK", "application/json", reply.to_string())).await;
        let events = collect(client(format!("{url}/v1"), "m").stream(&[ChatMessage::user("hi")], &[]).await.unwrap()).await;
        assert!(events.contains(&LlmEvent::ReasoningDelta("plan".into())));
        assert_eq!(text_of(&events), "Reading it.");
        assert!(events.iter().any(|e| matches!(e, LlmEvent::ToolCallDelta { name: Some(n), args_delta, .. } if n == "read_file" && args_delta == r#"{"path":"a.rs"}"#)));
        assert!(events.iter().any(|e| matches!(e, LlmEvent::Usage(u) if u.prompt == Some(50))));
        assert!(events.contains(&LlmEvent::Done(FinishReason::ToolUse)));
    }

    #[tokio::test]
    async fn the_last_event_of_a_body_without_a_closing_blank_line_is_read() {
        // Without it the reason was lost and the pump said Stop for an answer cut at the limit.
        let (url, _) = test_server::serve(|_| sse("data: {\"choices\":[{\"delta\":{\"content\":\"par\"}}]}\r\n\r\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}")).await;
        let events = collect(client(format!("{url}/v1"), "m").stream(&[ChatMessage::user("hi")], &[]).await.unwrap()).await;
        assert_eq!(events, vec![LlmEvent::TextDelta("par".into()), LlmEvent::Done(FinishReason::Length)]);
    }

    #[tokio::test]
    async fn an_error_after_some_text_keeps_the_text_and_ends_the_stream() {
        let (url, _) = test_server::serve(|_| sse("data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"b\"}}]}\n\ndata: {\"error\":{\"message\":\"upstream died\"}}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"c\"}}]}\n\n")).await;
        let items: Vec<_> = client(format!("{url}/v1"), "m").stream(&[ChatMessage::user("hi")], &[]).await.unwrap().collect().await;
        assert!(matches!(&items[..], [Ok(LlmEvent::TextDelta(a)), Ok(LlmEvent::TextDelta(b)), Err(LlmError::Stream(e))] if a == "a" && b == "b" && e == "upstream died"), "{items:?}");
    }

    #[tokio::test]
    async fn reasoning_the_server_refuses_to_be_sent_back_is_left_out_from_then_on() {
        let (url, log) = test_server::serve(|req| {
            if req.body.contains("\"reasoning_content\"") {
                ("400 Bad Request", "application/json", r#"{"error":{"message":"The reasoning_content field is not allowed in input messages","type":"invalid_request_error"}}"#.into())
            } else {
                sse("data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n")
            }
        })
        .await;
        let b = client(format!("{url}/v1"), "deepseek-reasoner");
        let mut active = ChatMessage::assistant("");
        active.reasoning = Some("let me run a tool".into());
        active.tool_calls = vec![crate::types::ToolCall { id: "c1".into(), name: "read".into(), args_json: "{}".into() }];
        let history = [ChatMessage::user("check a.rs"), active, ChatMessage::tool_result("c1", "ok")];
        let opts = TurnOptions { top_p: Some(0.9), ..Default::default() };
        for _ in 0..2 {
            assert_eq!(text_of(&collect(b.stream_with_options(&history, &[], &opts).await.unwrap()).await), "ok");
        }
        let log = log.lock().unwrap();
        assert_eq!(log.len(), 3, "one refusal, then never again");
        assert!(log[2].json()["top_p"].is_number(), "nothing else was given up: {}", log[2].body);
    }

    #[test]
    fn reasoning_content_is_replayed_across_all_turns_to_preserve_kv_cache() {
        let b = client("http://localhost:1234/v1", "qwen3-coder");
        let mut old_step = ChatMessage::assistant("");
        old_step.reasoning = Some("old tool thought".into());
        old_step.tool_calls = vec![crate::types::ToolCall { id: "c0".into(), name: "read".into(), args_json: "{}".into() }];
        let mut old_reply = ChatMessage::assistant("Done with turn 1.");
        old_reply.reasoning = Some("old final thought".into());

        let mut active_step = ChatMessage::assistant("");
        active_step.reasoning = Some("current turn thought".into());
        active_step.tool_calls = vec![crate::types::ToolCall { id: "c1".into(), name: "read".into(), args_json: "{}".into() }];

        let history = [
            ChatMessage::user("turn 1"),
            old_step,
            ChatMessage::tool_result("c0", "file1"),
            old_reply,
            ChatMessage::user("turn 2"),
            active_step,
            ChatMessage::tool_result("c1", "file2"),
        ];
        let payload = body(&b, &history, &[], &TurnOptions::default());
        let msgs = payload["messages"].as_array().unwrap();
        // Skip optional synthetic system prompt at index 0 if present.
        let assistants: Vec<&serde_json::Value> = msgs.iter().filter(|m| m["role"] == "assistant").collect();
        assert_eq!(assistants.len(), 3);
        assert_eq!(assistants[0]["reasoning_content"], "old tool thought", "prior tool-call step must keep reasoning_content for KV cache");
        assert_eq!(assistants[1]["reasoning_content"], "old final thought", "prior completed reply must keep reasoning_content for KV cache");
        assert_eq!(assistants[2]["reasoning_content"], "current turn thought", "active tool-call chain keeps reasoning_content");
    }

    #[tokio::test]
    async fn measure_image_cost_does_not_fire_http_probes() {
        let (url, log) = test_server::serve(|_| ("200 OK", "application/json", "{}".into())).await;
        let b = client(format!("{url}/v1"), "m");
        assert_eq!(b.measure_image_cost(&[0u8; 16], 64, 64).await, None);
        assert!(log.lock().unwrap().is_empty(), "must never send live HTTP probes");
    }

    #[tokio::test]
    async fn a_thinking_switch_refused_by_name_is_dropped_without_the_sampling_settings() {
        let (url, log) = test_server::serve(|req| {
            if req.body.contains("\"reasoning_effort\"") {
                ("400 Bad Request", "application/json", r#"{"error":{"message":"`reasoning_effort` is not supported with this model","type":"invalid_request_error"}}"#.into())
            } else {
                sse("data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n")
            }
        })
        .await;
        let b = client(format!("{url}/v1"), "llama-3.3-70b-versatile").with_profile(ThinkingProfile {
            presets: vec!["low".into(), "medium".into(), "high".into()],
            protocol: ThinkingProtocol::ReasoningEffort,
            supported: true,
            default_preset: None,
        });
        let opts = TurnOptions { thinking: crate::types::ThinkingEffort::High, top_p: Some(0.9), top_k: Some(20), ..Default::default() };
        assert_eq!(text_of(&collect(b.stream_with_options(&[ChatMessage::user("hi")], &[], &opts).await.unwrap()).await), "ok");
        let log = log.lock().unwrap();
        let last = log.last().unwrap().json();
        assert!(last.get("reasoning_effort").is_none() && last["top_p"].is_number() && last["top_k"].is_number(), "{last}");
    }

    #[tokio::test]
    async fn cloud_model_lists_say_what_each_model_takes() {
        let b = client("https://openrouter.ai/api/v1", "deepseek/deepseek-r1");
        let openrouter = serde_json::json!({ "data": [
            { "id": "deepseek/deepseek-r1", "context_length": 163840, "architecture": { "input_modalities": ["text"] },
              "supported_parameters": ["max_tokens", "reasoning", "include_reasoning", "tools", "tool_choice"] },
            { "id": "openai/gpt-4o", "context_length": 128000, "architecture": { "input_modalities": ["text", "image"] },
              "supported_parameters": ["max_tokens", "tools"] }
        ] });
        let disc = apply_listing(&b, 0, "https://openrouter.ai/api/v1/models", &openrouter, None).await.unwrap();
        let r1 = &disc.models[0];
        assert!(r1.supports_tools && !r1.supports_vision && r1.context_length == Some(163840));
        assert_eq!(r1.thinking.protocol, ThinkingProtocol::ReasoningObject);
        assert!(r1.thinking.supported);
        let gpt = &disc.models[1];
        assert!(gpt.supports_vision && gpt.thinking.is_unreported(), "no reasoning parameter: nothing claimed");

        let groq = serde_json::json!({ "object": "list", "data": [ { "id": "llama-3.3-70b-versatile", "owned_by": "Meta", "context_window": 131072, "active": true } ] });
        let disc = apply_listing(&client("https://api.groq.com/openai/v1", "m"), 0, "https://api.groq.com/openai/v1/models", &groq, None).await.unwrap();
        assert_eq!(disc.models[0].context_length, Some(131072));

        let mistral = serde_json::json!({ "object": "list", "data": [
            { "id": "mistral-embed", "capabilities": { "completion_chat": false, "function_calling": false }, "max_context_length": 8192 },
            { "id": "pixtral-large-latest", "capabilities": { "completion_chat": true, "function_calling": true, "vision": true }, "max_context_length": 131072 }
        ] });
        let disc = apply_listing(&client("https://api.mistral.ai/v1", "m"), 0, "https://api.mistral.ai/v1/models", &mistral, None).await.unwrap();
        assert_eq!(disc.models.len(), 1, "the embedding model is not offered for chat");
        assert!(disc.models[0].supports_tools && disc.models[0].supports_vision);
        assert_eq!(disc.models[0].max_context_length, Some(131072));
    }

    #[tokio::test]
    async fn a_refusal_naming_a_field_the_request_did_not_carry_wastes_no_retry() {
        // The error says "thinking", but no `thinking` field was sent: dropping it would
        // change nothing and spend one of the few retries.
        let (url, log) = test_server::serve(|req| {
            if req.body.contains("\"enable_thinking\"") {
                ("400 Bad Request", "application/json", r#"{"error":"thinking is not supported by this model"}"#.into())
            } else {
                sse("data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n")
            }
        })
        .await;
        let b = client(format!("{url}/v1"), "m").with_profile(ThinkingProfile {
            presets: vec!["off".into(), "on".into()],
            protocol: ThinkingProtocol::LmStudio,
            supported: true,
            default_preset: Some("on".into()),
        });
        let opts = TurnOptions { thinking: crate::types::ThinkingEffort::Off, ..Default::default() };
        assert_eq!(text_of(&collect(b.stream_with_options(&[ChatMessage::user("hi")], &[], &opts).await.unwrap()).await), "ok");
        assert_eq!(log.lock().unwrap().len(), 3, "all fields, fewer, standard");
    }
}
