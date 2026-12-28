//! A stand-in for LM Studio with one loaded model and scripted answers. Only
//! agent turns (requests that offer tools) take the next scripted reply; side
//! requests (recap, probes) get a short plain answer.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MODEL: &str = "mock-model";

#[derive(Clone, Debug)]
pub enum Reply {
    /// Streamed a word at a time.
    Text(String),
    ToolCall { name: String, arguments: serde_json::Value },
    /// FlashInference streams public text, a preparation signal and the call
    /// in separate frames of one assistant response.
    WithUpdate { text: String, name: String, arguments: serde_json::Value },
    /// For a turn still running when the scenario acts.
    Slow { text: String, per_word: Duration },
    /// Cut off at the output limit (`finish_reason: length`).
    Cut(String),
    /// Streams `before`, then waits for [`MockServer::release`] to stream
    /// `after`: a turn that is certainly still running while the scenario
    /// acts, however slow the machine.
    Held { before: String, after: String },
}

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub body: serde_json::Value,
    pub at: Instant,
}

impl Request {
    /// As opposed to a side request.
    pub fn is_turn(&self) -> bool {
        self.method == "POST"
            && self.body["tools"].as_array().is_some_and(|t| !t.is_empty())
            && !self.is_warm_up()
            && !self.is_compaction()
    }

    /// Compaction carries the active tool schemas to preserve the KV cache
    /// prefix, so it is identified by its trailing summary instruction.
    pub fn is_compaction(&self) -> bool {
        self.method == "POST"
            && self.body["messages"]
                .as_array()
                .and_then(|m| m.last())
                .and_then(|m| m["content"].as_str())
                .is_some_and(|c| {
                    c.contains("Summarize the conversation above")
                        || c.contains("The summaries above are the parts of one conversation")
                })
    }

    /// The cache warm-up (`warm.rs`): it asks for one token.
    pub fn is_warm_up(&self) -> bool {
        self.method == "POST" && self.body["max_tokens"] == 1
    }
}

pub struct MockServer {
    /// Ends in `/v1`.
    pub url: String,
    /// The one model it serves, `MODEL` unless started with another.
    pub model: String,
    requests: Arc<Mutex<Vec<Request>>>,
    replies: Arc<Mutex<VecDeque<Reply>>>,
    /// Beyond `MODEL`.
    v0_extra_models: Arc<Mutex<Vec<serde_json::Value>>>,
    /// `None` answers 404, the default: most scenarios only need the v0 listing.
    v1_models: Arc<Mutex<Option<serde_json::Value>>>,
    side: Arc<SideRequests>,
}

#[derive(Default)]
struct SideRequests {
    per_word: Mutex<Option<Duration>>,
    /// The body of every side request the app hung up on while it was writing.
    /// The app abandons more than one kind of side request (a warm-up that a
    /// turn overtook is dropped on purpose), so which one it was matters.
    dropped: Mutex<Vec<String>>,
    /// Keyed by a substring anywhere in the request.
    answers: Mutex<Vec<(String, String)>>,
    /// Lets a scenario act while the model is still thinking.
    turn_delay: Mutex<Option<Duration>>,
    prompt_tokens: Mutex<Option<usize>>,
    /// Holds back side answers before the first token, so the card that says a
    /// summary is being written can be seen while it is open.
    answer_delay: Mutex<Option<Duration>>,
    listing_delay: Mutex<Option<Duration>>,
    cloud: std::sync::atomic::AtomicBool,
    no_listing: std::sync::atomic::AtomicBool,
    released: std::sync::atomic::AtomicBool,
}

impl MockServer {
    pub fn start(script: Vec<Reply>) -> Self {
        Self::start_with_model(MODEL, script)
    }

    /// A second server in one scenario, told apart by the model it serves.
    pub fn start_with_model(model: &str, script: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a local port");
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let replies = Arc::new(Mutex::new(VecDeque::from(script)));
        let v0_extra_models = Arc::new(Mutex::new(Vec::new()));
        let v1_models = Arc::new(Mutex::new(None));
        let side = Arc::new(SideRequests::default());
        let served = Arc::new(model.to_string());
        let (req2, rep2, v0e2, v12, side2) =
            (requests.clone(), replies.clone(), v0_extra_models.clone(), v1_models.clone(), side.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (req3, rep3, v0e3, v13, side3) = (req2.clone(), rep2.clone(), v0e2.clone(), v12.clone(), side2.clone());
                let served = served.clone();
                std::thread::spawn(move || {
                    let closer = stream.try_clone();
                    let _ = serve(stream, &served, &req3, &rep3, &v0e3, &v13, &side3);
                    // Close gracefully: dropping the socket at once lets Windows send a reset,
                    // which can cut off the end of a reply the app is still reading.
                    if let Ok(mut socket) = closer {
                        let _ = socket.shutdown(std::net::Shutdown::Write);
                        let _ = socket.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut drain = [0u8; 1024];
                        while matches!(socket.read(&mut drain), Ok(n) if n > 0) {}
                    }
                });
            }
        });
        MockServer { url, model: model.to_string(), requests, replies, v0_extra_models, v1_models, side }
    }

    /// Lets the scenario press a key that must land before the answer.
    pub fn delay_turns(&self, delay: Duration) {
        *self.side.turn_delay.lock().unwrap() = Some(delay);
    }

    /// A server count larger than the visible prompt, as a proxy can report.
    pub fn report_prompt_tokens(&self, tokens: usize) {
        *self.side.prompt_tokens.lock().unwrap() = Some(tokens);
    }

    /// A listing that takes its time before it answers, the way a cloud API does
    /// when it is far away and has hundreds of models to page through.
    pub fn slow_listing(&self, delay: Duration) {
        *self.side.listing_delay.lock().unwrap() = Some(delay);
    }

    /// Instead of "ok".
    pub fn answer_side_requests(&self, key: &str, text: &str) {
        self.side.answers.lock().unwrap().push((key.to_string(), text.to_string()));
    }

    /// Side answers (the recap) arrive a word every `per_word`, so a scenario
    /// can act while one is still being written.
    #[allow(dead_code)]
    pub fn slow_side_requests(&self, per_word: Duration) {
        *self.side.per_word.lock().unwrap() = Some(per_word);
    }

    /// Holds every side answer back before its first token. The card that says
    /// a summary is being written is visible while the wait lasts.
    pub fn delay_side_answers(&self, delay: Duration) {
        *self.side.answer_delay.lock().unwrap() = Some(delay);
    }

    /// Only the OpenAI model list, as a cloud API answers: no loaded model.
    pub fn serve_as_cloud(&self) {
        self.side.cloud.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// A reachable chat endpoint whose model-list routes do not exist.
    pub fn without_model_listing(&self) {
        self.side.no_listing.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Lets a [`Reply::Held`] answer finish.
    pub fn release(&self) {
        self.side.released.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Side requests abandoned while writing whose body named `needle`, so a test
    /// waiting on one kind is not satisfied by the app dropping another.
    #[allow(dead_code)]
    pub fn side_requests_dropped_for(&self, needle: &str) -> usize {
        self.side.dropped.lock().unwrap().iter().filter(|body| body.contains(needle)).count()
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }

    pub fn turns(&self) -> Vec<Request> {
        self.requests().into_iter().filter(Request::is_turn).collect()
    }

    pub fn replies_left(&self) -> usize {
        self.replies.lock().unwrap().len()
    }

    pub fn report_flash_inference(&self) {
        self.report_reasoning(&["low", "high", "xhigh", "max"], "high");
        let mut models = self.v1_models.lock().unwrap();
        let caps = &mut models.as_mut().unwrap()["models"][0]["capabilities"];
        caps["persistent"] = serde_json::json!({
            "provider":"flashinference","version":1,"supported":true,
            "remaining_ms":true,"model_selects_effort":true
        });
        caps["tool_progress"] = serde_json::json!({"provider":"flashinference","version":1,"supported":true});
    }

    /// In LM Studio's native `capabilities.reasoning` shape, for scenarios where
    /// the server lists the model's reasoning settings.
    pub fn report_reasoning(&self, presets: &[&str], default: &str) {
        *self.v1_models.lock().unwrap() = Some(serde_json::json!({ "models": [ {
            "key": self.model,
            "capabilities": {
                "trained_for_tool_use": true,
                "reasoning": { "allowed_options": presets, "default": default }
            },
            "loaded_instances": [ { "config": { "context_length": 32768 } } ]
        } ] }));
    }

    /// No capability information at all: the server says nothing about reasoning,
    /// as opposed to saying the model cannot. Answered from the same script.
    pub fn add_model_the_server_says_nothing_about(&self, id: &str) {
        self.v0_extra_models.lock().unwrap().push(serde_json::json!({
            "id": id, "object": "model", "type": "llm", "state": "loaded",
            "max_context_length": 32768, "loaded_context_length": 32768
        }));
    }
}

fn serve(
    stream: TcpStream,
    model: &str,
    requests: &Mutex<Vec<Request>>,
    replies: &Mutex<VecDeque<Reply>>,
    v0_extra_models: &Mutex<Vec<serde_json::Value>>,
    v1_models: &Mutex<Option<serde_json::Value>>,
    side: &SideRequests,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();
    let mut length = 0usize;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header == "\r\n" {
            break;
        }
        if let Some((k, v)) = header.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                length = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut raw = vec![0u8; length];
    reader.read_exact(&mut raw)?;
    let body: serde_json::Value = serde_json::from_slice(&raw).unwrap_or(serde_json::Value::Null);
    let request = Request { method: method.clone(), path: path.clone(), body, at: Instant::now() };
    requests.lock().unwrap().push(request.clone());

    let mut out = stream;
    if method == "GET" {
        if side.no_listing.load(std::sync::atomic::Ordering::SeqCst) {
            return out.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
        }
        if let Some(delay) = *side.listing_delay.lock().unwrap() {
            std::thread::sleep(delay);
        }
        return if path.ends_with("/api/v1/models") {
            match v1_models.lock().unwrap().clone() {
                Some(body) => json(&mut out, &body),
                None => out.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"),
            }
        } else if path.ends_with("/api/v0/models") && !side.cloud.load(std::sync::atomic::Ordering::SeqCst) {
            let mut data = vec![serde_json::json!({
                "id": model, "object": "model", "type": "llm", "state": "loaded",
                "max_context_length": 32768, "loaded_context_length": 32768
            })];
            data.extend(v0_extra_models.lock().unwrap().iter().cloned());
            json(&mut out, &serde_json::json!({ "data": data }))
        } else if path.ends_with("/v1/models") && !path.contains("/api/") {
            json(&mut out, &serde_json::json!({ "object": "list", "data": [ { "id": model, "object": "model" } ] }))
        } else {
            out.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
        };
    }

    let slow_side = *side.per_word.lock().unwrap();
    if let (false, Some(per_word), true) = (request.is_turn(), slow_side, request.body["stream"] == serde_json::Value::Bool(true)) {
        // A failed write means the app hung up.
        let finished = (|| -> std::io::Result<()> {
            out.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n")?;
            for _ in 0..200 {
                out.write_all(format!("data: {}\n\n", serde_json::json!({ "choices": [ { "delta": { "content": "word " } } ] })).as_bytes())?;
                out.flush()?;
                std::thread::sleep(per_word);
            }
            out.write_all(b"data: [DONE]\n\n")?;
            out.flush()
        })();
        if finished.is_err() {
            side.dropped.lock().unwrap().push(request.body.to_string());
        }
        return Ok(());
    }

    if request.is_turn() {
        if let Some(delay) = *side.turn_delay.lock().unwrap() {
            std::thread::sleep(delay);
        }
    } else if let Some(delay) = *side.answer_delay.lock().unwrap() {
        std::thread::sleep(delay);
    }

    let reply = if request.is_turn() {
        replies.lock().unwrap().pop_front().unwrap_or_else(|| Reply::Text("(the script has no more replies)".into()))
    } else {
        // Anywhere in the request, not just the system prompt: a side request
        // carries its marker wherever the app puts it, and the compaction one
        // changed shape to keep the conversation a cacheable prefix.
        let body = request.body.to_string();
        let answer = side.answers.lock().unwrap().iter().find(|(key, _)| body.contains(key.as_str())).map(|(_, t)| t.clone());
        Reply::Text(answer.unwrap_or_else(|| "ok".into()))
    };

    if request.body["stream"] != serde_json::Value::Bool(true) {
        let text = match &reply {
            Reply::Text(t) | Reply::Slow { text: t, .. } | Reply::Cut(t) => t.clone(),
            Reply::Held { before, after } => format!("{before}{after}"),
            Reply::ToolCall { .. } => String::new(),
            Reply::WithUpdate { text, .. } => text.clone(),
        };
        return json(&mut out, &serde_json::json!({
            "choices": [ { "message": { "role": "assistant", "content": text }, "finish_reason": "stop" } ],
            "usage": { "prompt_tokens": 10, "completion_tokens": 2 }
        }));
    }

    out.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n")?;
    let chunk = |out: &mut TcpStream, v: serde_json::Value| out.write_all(format!("data: {v}\n\n").as_bytes());
    if let Reply::WithUpdate { text, name, .. } = &reply {
        for word in words(text) {
            chunk(&mut out, serde_json::json!({"choices":[{"delta":{"content":word}}]}))?;
        }
        for progress in [serde_json::json!({"name":name,"bytes":58}), serde_json::Value::Null] {
            chunk(&mut out, serde_json::json!({
                "choices":[{"index":0,"delta":{},"finish_reason":null}],
                "flashinference":{"tool_progress":progress}
            }))?;
        }
    }
    match reply {
        Reply::Text(text) => {
            for word in words(&text) {
                chunk(&mut out, serde_json::json!({ "choices": [ { "delta": { "content": word } } ] }))?;
            }
            chunk(&mut out, serde_json::json!({ "choices": [ { "delta": {}, "finish_reason": "stop" } ] }))?;
            // Usage without cache info, as LM Studio reports it.
            let prompt_tokens = if request.is_turn() { side.prompt_tokens.lock().unwrap().unwrap_or(1200) } else { 1200 };
            chunk(&mut out, serde_json::json!({ "choices": [], "usage": { "prompt_tokens": prompt_tokens, "completion_tokens": 4 } }))?;
        }
        Reply::Slow { text, per_word } => {
            for word in words(&text) {
                chunk(&mut out, serde_json::json!({ "choices": [ { "delta": { "content": word } } ] }))?;
                out.flush()?;
                std::thread::sleep(per_word);
            }
            chunk(&mut out, serde_json::json!({ "choices": [ { "delta": {}, "finish_reason": "stop" } ] }))?;
        }
        Reply::Held { before, after } => {
            for word in words(&before) {
                chunk(&mut out, serde_json::json!({ "choices": [ { "delta": { "content": word } } ] }))?;
            }
            out.flush()?;
            // A minute at most, so a scenario that never releases it fails instead of hanging.
            let until = Instant::now() + Duration::from_secs(60);
            while !side.released.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            for word in words(&after) {
                chunk(&mut out, serde_json::json!({ "choices": [ { "delta": { "content": word } } ] }))?;
            }
            chunk(&mut out, serde_json::json!({ "choices": [ { "delta": {}, "finish_reason": "stop" } ] }))?;
        }
        Reply::Cut(text) => {
            for word in words(&text) {
                chunk(&mut out, serde_json::json!({ "choices": [ { "delta": { "content": word } } ] }))?;
            }
            chunk(&mut out, serde_json::json!({ "choices": [ { "delta": {}, "finish_reason": "length" } ] }))?;
        }
        Reply::WithUpdate { name, arguments, .. } | Reply::ToolCall { name, arguments } => {
            chunk(&mut out, serde_json::json!({ "choices": [ { "delta": { "tool_calls": [ {
                "index": 0, "id": "call_1", "type": "function",
                "function": { "name": name, "arguments": arguments.to_string() }
            } ] } } ] }))?;
            chunk(&mut out, serde_json::json!({ "choices": [ { "delta": {}, "finish_reason": "tool_calls" } ] }))?;
        }
    }
    out.write_all(b"data: [DONE]\n\n")?;
    out.flush()
}

/// Each with its trailing space, so the streamed text adds up.
fn words(text: &str) -> Vec<String> {
    text.split_inclusive(' ').map(str::to_string).collect()
}

fn json(out: &mut TcpStream, v: &serde_json::Value) -> std::io::Result<()> {
    let body = v.to_string();
    out.write_all(
        format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
            .as_bytes(),
    )
}
