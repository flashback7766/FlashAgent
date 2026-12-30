//! One model client for every protocol. It keeps what outlives a request (the
//! endpoint, the model, what the server was found to support and refuse) and
//! hands each request to the module for the protocol its endpoint speaks.

use std::sync::atomic::{AtomicBool, AtomicI8, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::stream::BoxStream;
use futures::StreamExt;
use parking_lot::RwLock;
use tokio::sync::mpsc;

use crate::protocol::{ApiProtocol, Endpoint};
use crate::thinking::{DiscoveredModel, ServerDiscovery, ServerKind, ThinkingProfile};
use crate::types::{ChatMessage, LlmError, LlmEvent, ThinkingEffort, ToolSpec, TurnOptions};

pub type EventStream = BoxStream<'static, Result<LlmEvent, LlmError>>;

pub struct Client {
    endpoint: RwLock<Endpoint>,
    /// Counts changes of endpoint, so what the previous server answered is
    /// not written over what the new one is found to be.
    generation: AtomicU64,
    model: RwLock<String>,
    pub(crate) http: reqwest::Client,
    profile: RwLock<Option<ThinkingProfile>>,
    discovery: RwLock<Option<ServerDiscovery>>,
    /// The model list that answered last, where a server has several.
    pub(crate) working_models_url: RwLock<Option<String>>,
    /// How many tries a request that has not been answered yet may get: a
    /// connection that never opened, and a rate limit or an overloaded gateway
    /// whose wait is short. Every one of them happens strictly before the
    /// first 2xx, before a single event has been streamed, so none of them can
    /// run a tool call twice. A stream that dropped or ended without saying
    /// why is never retried: the request may already have had effects.
    max_retries: AtomicUsize,
    /// Sampling the user set by hand. Without it, APIs whose makers tune
    /// their own models (Anthropic, Gemini) get none of the presets, which are
    /// tuned for local models: Gemini 3 loops below temperature 1.0.
    user_sampling: AtomicBool,
    /// Auto effort shift in presets, learned from this model's past turns.
    effort_bias: AtomicI8,
    /// Model requests not yet finished, streams included. Background polling
    /// (the model list) waits for zero instead of competing with them.
    in_flight: Arc<AtomicUsize>,
    /// What this server rejected, kept for the model: without it every turn
    /// on a strict cloud API paid for a refused request first.
    pub(crate) learned: RwLock<crate::openai::Learned>,
    /// The conversation id OpenCode's gateway routes and caches by. Generated
    /// per client, so the wizard's probes beside the chat never share one; the
    /// app replaces it with the session's own id, so a resumed conversation
    /// keeps its route and its prompt cache.
    session: RwLock<String>,
    /// When the server asked us to wait before the next attempt, while that
    /// wait is running: the status line says why the answer is quiet instead
    /// of looking like a stalled model.
    rate_limit_wait: RwLock<Option<Instant>>,
}

/// Counts a request as running until dropped; a stream holds it to its last byte.
pub(crate) struct Busy(Arc<AtomicUsize>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What a stream says when it ends without saying why.
pub(crate) const CLOSED_EARLY: &str = "the server closed before saying why";

// A model's token limit does not bound bytes from a broken runner or proxy.
pub(crate) const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;
pub(crate) const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// Turns a response body into events. One per request; bytes arrive in order.
pub(crate) trait WireDecoder: Send + 'static {
    fn feed(&mut self, bytes: &[u8]) -> Vec<Result<LlmEvent, LlmError>>;

    /// The body has ended: whatever is still buffered.
    fn finish(&mut self) -> Vec<Result<LlmEvent, LlmError>> {
        Vec::new()
    }

    /// Whether a frame that ends the answer has been seen: `[DONE]`,
    /// `message_stop`, a `finishReason`, an Ollama `done`. A body that stops
    /// without one was cut off, not finished, and saying `Done(Stop)` for it
    /// would commit half an answer to the history as if it were whole.
    fn saw_terminal(&self) -> bool;

    /// Whether the protocol's final end-of-stream marker has been seen
    /// (`[DONE]`, `message_stop`, `response.completed`, Ollama `done: true`),
    /// so no further frames (including trailing usage) can arrive and the
    /// pump can finish immediately without waiting for TCP EOF.
    fn stream_complete(&self) -> bool {
        false
    }
}

/// Frames in a row that were not JSON. One is a gateway's stray keepalive or
/// a single mangled line; a healthy stream never has two in a row, so a run
/// of them means the framing is broken, and the frames carrying the finish
/// reason are among the ones being lost, which is what makes the stream look
/// clean when it is not.
pub(crate) const MALFORMED_LIMIT: u32 = 3;

/// The run of unparseable frames a decoder is counting, shared by every
/// protocol so the threshold means one thing.
#[derive(Default)]
pub(crate) struct Malformed(u32);

impl Malformed {
    /// A frame parsed: whatever went wrong before is over.
    pub(crate) fn ok(&mut self) {
        self.0 = 0;
    }

    /// The frame did not parse. True once too many in a row have failed.
    pub(crate) fn bad(&mut self) -> bool {
        self.0 = self.0.saturating_add(1);
        self.0 >= MALFORMED_LIMIT
    }

    /// The message the run of failures is reported with.
    pub(crate) fn message(&self) -> LlmError {
        LlmError::Stream(format!(
            "{} frames in a row were not JSON; the ones that say why the answer ended may be among them",
            self.0
        ))
    }
}

impl Client {
    pub fn new(endpoint: Endpoint, model: impl Into<String>) -> Self {
        Self {
            endpoint: RwLock::new(endpoint),
            generation: AtomicU64::new(0),
            model: RwLock::new(model.into()),
            // No total timeout here: a slow local model can stream for many
            // minutes. This one is idle-only, and the stream pump carries the
            // deadline for the response as a whole. The agent name is not
            // decoration: OpenCode's gateway refuses traffic that does not say
            // who is speaking, and reqwest sends no User-Agent by itself.
            http: build_http_client(),
            profile: RwLock::new(None),
            discovery: RwLock::new(None),
            working_models_url: RwLock::new(None),
            max_retries: AtomicUsize::new(0),
            user_sampling: AtomicBool::new(false),
            effort_bias: AtomicI8::new(0),
            in_flight: Arc::new(AtomicUsize::new(0)),
            learned: RwLock::default(),
            session: RwLock::new(generated_session_id()),
            rate_limit_wait: RwLock::new(None),
        }
    }

    pub fn endpoint(&self) -> Endpoint {
        self.endpoint.read().clone()
    }

    pub fn protocol(&self) -> ApiProtocol {
        self.endpoint.read().protocol
    }

    pub fn base_url(&self) -> String {
        self.endpoint.read().url.clone()
    }

    pub fn api_key(&self) -> Option<String> {
        self.endpoint.read().api_key.clone()
    }

    /// The id OpenCode's gateway routes and caches the conversation by.
    pub fn session_id(&self) -> String {
        self.session.read().clone()
    }

    /// How long the server asked us to wait, while the wait is still running.
    /// The request is asleep inside `post`; this is what lets the screen say
    /// so, instead of showing a model that has silently stopped.
    pub fn waiting_for_rate_limit(&self) -> Option<Duration> {
        let until = (*self.rate_limit_wait.read())?;
        let left = until.saturating_duration_since(Instant::now());
        (!left.is_zero()).then_some(left)
    }

    /// Names the conversation: OpenCode's Go routes refuse to route a request
    /// that does not carry one, and a stable id across the turns of one
    /// conversation is what their prompt cache keys on. One id per
    /// conversation, not per turn.
    pub fn set_session_id(&self, id: impl AsRef<str>) {
        *self.session.write() = id.as_ref().trim().to_string();
    }

    /// The provider's own User-Agent, when it named one: the header goes on
    /// every request and outranks the client's default.
    pub(crate) fn provider_user_agent(&self) -> Option<reqwest::header::HeaderValue> {
        self.endpoint.read().user_agent.as_deref().and_then(|ua| reqwest::header::HeaderValue::from_str(ua).ok())
    }

    /// The session header, but only for the host that asked for it: an
    /// OpenCode-shaped id says nothing to any other server and says it in
    /// every request. None where the endpoint is elsewhere.
    pub(crate) fn opencode_session_header(&self) -> Option<reqwest::header::HeaderValue> {
        if !is_opencode_host(&self.base_url()) {
            return None;
        }
        let id = self.session_id();
        (!id.is_empty()).then(|| reqwest::header::HeaderValue::from_str(&id).ok()).flatten()
    }

    /// Another server, or the same one under another key or protocol. What
    /// was learned about the old one (its models, their thinking presets,
    /// the fields it refused) does not carry over. The model is kept: the
    /// caller picks one from the new server's list.
    pub fn set_endpoint(&self, endpoint: Endpoint) {
        let mut current = self.endpoint.write();
        if *current == endpoint {
            return;
        }
        *current = endpoint;
        // Under the endpoint lock, which `settle_discovery` holds while it
        // checks the generation and writes: the two never interleave.
        self.generation.fetch_add(1, Ordering::SeqCst);
        *self.discovery.write() = None;
        *self.working_models_url.write() = None;
        *self.profile.write() = None;
        self.learned.write().reset();
    }

    /// Read before anything about the server, and handed back with what it
    /// answered: an answer from before a change of endpoint is dropped.
    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn requests_in_flight(&self) -> usize {
        self.in_flight.load(Ordering::Relaxed)
    }

    pub(crate) fn busy(&self) -> Busy {
        self.in_flight.fetch_add(1, Ordering::Relaxed);
        Busy(self.in_flight.clone())
    }

    /// How many times one request may be sent again while nothing has been
    /// generated: a connection that never opened, and a rate limit or an
    /// overloaded gateway whose wait is short enough. Zero means one attempt
    /// and no second one, for any reason.
    pub fn set_max_retries(&self, retries: usize) {
        self.max_retries.store(retries, Ordering::Relaxed);
    }

    /// True when the sampling was set by hand (the Custom preset): it then
    /// goes to every server, not only to local ones.
    pub fn set_user_sampling(&self, by_hand: bool) {
        self.user_sampling.store(by_hand, Ordering::Relaxed);
    }

    pub(crate) fn sampling_is_custom(&self) -> bool {
        self.user_sampling.load(Ordering::Relaxed)
    }

    /// What goes out with a request: the caller's options, without sampling
    /// the provider should choose itself, and without what the model's own
    /// sheet says it refuses.
    pub(crate) fn sampling_for_protocol(&self, options: &TurnOptions) -> TurnOptions {
        let mut options = options.clone();
        let tuned_by_maker = matches!(self.protocol(), ApiProtocol::Anthropic | ApiProtocol::Gemini);
        if tuned_by_maker && !self.user_sampling.load(Ordering::Relaxed) {
            options.temperature = None;
            options.top_p = None;
            options.top_k = None;
            options.repeat_penalty = None;
            options.presence_penalty = None;
            options.min_p = None;
        }
        // What the listing said the model refuses or caps. Sending it costs a
        // rejected request on every launch, and a reply longer than the model
        // may write is rejected whole rather than cut short.
        let limits = self.discovery.read().as_ref().and_then(|d| d.model(&self.model())).map(|m| m.limits);
        if let Some(limits) = limits {
            if limits.refuses_temperature {
                options.temperature = None;
            }
            if limits.refuses_top_p {
                options.top_p = None;
            }
            if limits.refuses_top_k {
                options.top_k = None;
            }
            if let Some(cap) = limits.output {
                let cap = u32::try_from(cap).unwrap_or(u32::MAX);
                options.max_tokens = options.max_tokens.map(|asked| asked.min(cap));
            }
        }
        options
    }

    /// Only auto is affected; a preset the user picked by hand stays as is.
    pub fn set_effort_bias(&self, steps: i8) {
        self.effort_bias.store(steps.clamp(-1, 1), Ordering::Relaxed);
    }

    pub fn effort_bias(&self) -> i8 {
        self.effort_bias.load(Ordering::Relaxed)
    }

    pub fn model(&self) -> String {
        self.model.read().clone()
    }

    pub fn set_model(&self, model: impl Into<String>) {
        let model = model.into();
        {
            let mut current = self.model.write();
            if *current == model {
                return;
            }
            *current = model.clone();
        }
        // A thinking profile belongs to the model, so the old one is dropped;
        // otherwise a non-reasoning model gets asked for a reasoning effort.
        let derived = self
            .discovery
            .read()
            .as_ref()
            .and_then(|disc| disc.model(&model).map(|m| m.thinking.clone()));
        *self.profile.write() = derived;
        self.learned.write().reset();
    }

    pub fn discovery(&self) -> Option<ServerDiscovery> {
        self.discovery.read().clone()
    }

    /// Whether a discovery has been recorded, without the copy `discovery`
    /// makes: the model list is large on a cloud API, and callers that only want
    /// to know whether the server answered ask it many times a second.
    /// Whether the server is up. A discovery that only carries "it answered,
    /// the list did not" still counts: that is a working server, and treating
    /// it as absent is what made a healthy OpenRouter look dead.
    pub fn has_discovery(&self) -> bool {
        self.discovery.read().as_ref().is_some_and(|d| d.is_reachable())
    }

    /// Only the kind of server, read without copying the model list beside it.
    pub fn discovery_kind(&self) -> Option<crate::thinking::ServerKind> {
        self.discovery.read().as_ref().map(|d| d.kind)
    }

    /// Reads metadata for `model` from the cached discovery without cloning
    /// the model list (which can be ~750 KB on cloud gateways).
    pub(crate) fn discovered_model_map<T>(&self, model: &str, f: impl FnOnce(&DiscoveredModel) -> T) -> Option<T> {
        self.discovery.read().as_ref().and_then(|d| d.model(model)).map(f)
    }

    /// Also checks `active_model`: some servers do not list the loaded model in
    /// `models`, and without the fallback no profile was adopted.
    pub fn adopt_discovery(&self, disc: &ServerDiscovery) {
        let model = self.model();
        let thinking = disc.model(&model).map(|m| m.thinking.clone());
        *self.discovery.write() = Some(disc.clone());
        if let Some(thinking) = thinking {
            *self.profile.write() = Some(thinking);
        }
    }

    pub(crate) fn server_kind(&self) -> ServerKind {
        self.discovery.read().as_ref().map(|d| d.kind).unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn with_profile(self, profile: ThinkingProfile) -> Self {
        *self.profile.write() = Some(profile);
        self
    }

    /// Only a matching model at this Chat Completions endpoint opts in.
    /// A name, an address or a provider-specific "max" alone is insufficient.
    pub fn flash_inference(&self) -> Option<crate::FlashInference> {
        self.chat_capability(|m| m.persistent)
    }

    pub(crate) fn tool_progress(&self) -> bool {
        self.chat_capability(|m| Some(m.tool_progress)).unwrap_or(false)
    }

    fn chat_capability<T>(&self, get: impl FnOnce(&crate::DiscoveredModel) -> Option<T>) -> Option<T> {
        if self.protocol() != ApiProtocol::OpenAi || self.base_url().ends_with("/responses") || self.learned.read().responses {
            return None;
        }
        let model = self.model();
        let base = self.base_url();
        let disc = self.discovery.read();
        let disc = disc.as_ref()?;
        if disc.base_url.trim_end_matches('/') != base.trim_end_matches('/') { return None; }
        get(disc.model(&model)?)
    }

    pub fn profile(&self) -> Option<ThinkingProfile> {
        self.profile.read().clone()
    }

    pub(crate) fn set_profile(&self, profile: ThinkingProfile) {
        *self.profile.write() = Some(profile);
    }

    /// The models a server listed, whatever its protocol: picks the active
    /// one, adopts its thinking profile and keeps the list, with `models_url`
    /// if that is where the list was. `None`, and nothing kept, when the list
    /// is empty or the endpoint changed since `generation` was read.
    pub(crate) fn settle_discovery(
        &self,
        generation: u64,
        mut models: Vec<DiscoveredModel>,
        kind: ServerKind,
        models_url: Option<String>,
    ) -> Option<ServerDiscovery> {
        if models.is_empty() {
            return None;
        }
        // Held to the end; nothing below may read the endpoint again, as a
        // second read behind a waiting `set_endpoint` would deadlock.
        let endpoint = self.endpoint.read();
        if self.generation() != generation {
            return None;
        }
        let current = self.model();
        for m in models.iter_mut().filter(|m| m.limits.openrouter_estimate) {
            // A configured window describes this gateway better than a catalog.
            m.limits.prompt = endpoint.context_window;
            if m.id == current {
                if let Some(profile) = self.profile().filter(|p| !p.is_unreported()) {
                    // A 400 can teach a different ladder. Do not replace that
                    // correction on a background refresh of a bare listing.
                    m.thinking = profile;
                }
            }
        }
        // Ollama loads any installed model on demand, so there the model the
        // user chose stays chosen; preferring a loaded one would undo a pick at
        // the next look.
        let on_demand = kind == ServerKind::Ollama;
        // The exact name before a similar one: `gpt-4o` must not become
        // `gpt-4o-audio-preview` because the list happens to name that first.
        let exact = |m: &DiscoveredModel| !current.is_empty() && (m.id == current || (on_demand && m.id == format!("{current}:latest")));
        // A server that takes a key bills by the model: one the user did not
        // name is never chosen for them, however close its name. A typo stays
        // a typo, and the request says so. A local server serves what it has.
        let pick_for_user = current.is_empty() || kind.runs_local_models() || endpoint.api_key.is_none();
        let similar = |m: &DiscoveredModel| {
            !current.is_empty()
                && if pick_for_user { m.id.contains(&current) || current.contains(&m.id) } else { crate::thinking::same_model(&m.id, &current) }
        };
        let active = models
            .iter()
            .find(|m| (m.is_loaded || on_demand) && exact(m))
            .or_else(|| models.iter().find(|m| m.is_loaded && similar(m)))
            .or_else(|| models.iter().find(|m| m.is_loaded))
            .or_else(|| models.iter().find(|m| exact(m)))
            .or_else(|| models.iter().find(|m| similar(m)))
            .or_else(|| models.first().filter(|_| pick_for_user))
            .cloned();

        if let Some(ref active) = active {
            self.set_model(&active.id);
            let mut lock = self.profile.write();
            // A listing that says nothing about reasoning keeps what an error taught.
            if active.thinking.supported || lock.is_none() {
                *lock = Some(active.thinking.clone());
            }
        }

        if models_url.is_some() {
            *self.working_models_url.write() = models_url;
        }
        let disc = ServerDiscovery { base_url: endpoint.url.clone(), models, active_model: active, kind, reachable_without_listing: false };
        *self.discovery.write() = Some(disc.clone());
        Some(disc)
    }

    /// The effort this request asks for, as a preset name, or `None` for the
    /// model's own default.
    pub fn resolve_effort(&self, messages: &[ChatMessage], options: &TurnOptions) -> Option<String> {
        // Unknown abilities default to nothing: a guessed preset puts fields in the
        // request that the server warns about.
        let profile = self.profile().unwrap_or_default();
        if let Some(effort) = &options.custom_effort {
            // A level this model does not have is a level the gateway either
            // rejects or quietly drops, so the saved setting would read as
            // applied while nothing was thinking. It falls through to the
            // ladder like any other level.
            //
            // Only a list the server actually sent may correct it: the
            // default profile is a guess at [off, low, medium, high], and
            // holding a name against a guess would throw away a setting that
            // works.
            let listed = self.profile().filter(|p| p.supported && !p.presets.is_empty());
            let known = match listed {
                Some(p) => p.presets.iter().any(|x| x.eq_ignore_ascii_case(effort)),
                None => true,
            };
            if known {
                return Some(effort.clone());
            }
        }
        let resolved = match options.thinking {
            ThinkingEffort::Off => Some(profile.resolve_effort(options.thinking).unwrap_or("off").to_string()),
            ThinkingEffort::Auto => profile.resolve_dynamic_biased(messages, self.effort_bias()).map(String::from),
            ThinkingEffort::TgbotAuto => profile.resolve_tgbot_biased(messages, self.effort_bias()).map(String::from),
            ThinkingEffort::Default => profile.default_preset.clone(),
            _ => profile.resolve_effort(options.thinking).map(String::from),
        };
        if resolved.as_deref() == Some("max") && self.flash_inference().is_some() {
            Some("xhigh".into())
        } else {
            resolved
        }
    }

    /// POSTs `body`. Rate limits and an overloaded gateway are waited out
    /// while the server's wait is short, and a connection that never opened is
    /// tried again, both only up to `max_retries` and only while nothing has
    /// been generated. Anything else is returned as it came.
    ///
    /// Every path here ends at a response that has not been read yet, so no
    /// retry can reach events a reader has already seen, and so no retry can
    /// repeat a tool call the previous attempt streamed.
    pub(crate) async fn post(
        &self,
        url: &str,
        headers: &reqwest::header::HeaderMap,
        body: &serde_json::Value,
    ) -> Result<reqwest::Response, LlmError> {
        self.post_with_clock(url, headers, body, None).await
    }

    pub(crate) async fn post_with_clock(
        &self,
        url: &str,
        headers: &reqwest::header::HeaderMap,
        body: &serde_json::Value,
        window: Option<crate::TaskWindow>,
    ) -> Result<reqwest::Response, LlmError> {
        let retries = self.max_retries.load(Ordering::Relaxed);
        let mut attempt = 0usize;
        loop {
            let mut retry;
            let payload = if let Some(clock) = window.filter(|_| attempt > 0) {
                let ms = clock.remaining_ms();
                if ms == 0 { return Err(LlmError::Stream("reasoning_deadline_exceeded".to_string())); }
                retry = body.clone();
                if let Some(remaining) = retry.pointer_mut("/reasoning/experimental/persistent/remaining_ms") {
                    *remaining = ms.into();
                }
                &retry
            } else {
                body
            };
            let req = self.http.post(url).headers(headers.clone()).json(payload);
            match req.send().await {
                // Nothing was generated: rate limits and an overloaded gateway
                // are worth waiting for, as long as the server's wait is short.
                Ok(resp) if attempt < retries && matches!(resp.status().as_u16(), 429 | 502 | 503 | 504 | 529) => {
                    attempt += 1;
                    let wait = resp
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.trim().parse::<f64>().ok())
                        // Negative, NaN or infinite would panic in `from_secs_f64`.
                        .and_then(|s| Duration::try_from_secs_f64(s).ok())
                        .unwrap_or_else(|| backoff(attempt));
                    if wait > Duration::from_secs(30) {
                        return Ok(resp);
                    }
                    struct RateWaitGuard<'a>(&'a RwLock<Option<Instant>>);
                    impl Drop for RateWaitGuard<'_> {
                        fn drop(&mut self) {
                            *self.0.write() = None;
                        }
                    }
                    *self.rate_limit_wait.write() = Some(Instant::now() + wait);
                    let _guard = RateWaitGuard(&self.rate_limit_wait);
                    tokio::time::sleep(wait).await;
                }
                Ok(resp) => return Ok(resp),
                // Connect errors only: after connecting, the server may already be generating.
                Err(e) if attempt < retries && e.is_connect() => {
                    attempt += 1;
                    tokio::time::sleep(backoff(attempt)).await;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// A GET that answers JSON within `timeout`, or `None`.
    pub(crate) async fn get_json(
        &self,
        url: &str,
        headers: &reqwest::header::HeaderMap,
        timeout: Duration,
    ) -> Option<serde_json::Value> {
        let resp = self.http.get(url).headers(headers.clone()).timeout(timeout).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.json().await.ok()
    }

    /// Whether anything at all answered within `timeout`. Any HTTP status
    /// counts, including 401 and 404: a server that rejects a key is a server
    /// that is up, and calling that "no answer" sends people to reboot a
    /// machine that was working the whole time.
    pub(crate) async fn is_reachable(&self, url: &str, headers: &reqwest::header::HeaderMap, timeout: Duration) -> bool {
        self.http.get(url).headers(headers.clone()).timeout(timeout).send().await.is_ok()
    }

    /// Asks the server what it runs: the models, their context windows,
    /// whether they reason, see images and call tools.
    pub async fn discover_server(&self) -> Option<ServerDiscovery> {
        // First, so an endpoint changed while the server is asked is noticed.
        let generation = self.generation();
        match self.protocol() {
            ApiProtocol::OpenAi => crate::openai::discover(self, generation).await,
            ApiProtocol::Anthropic => crate::anthropic::discover(self, generation).await,
            ApiProtocol::Gemini => crate::gemini::discover(self, generation).await,
            ApiProtocol::Ollama => crate::ollama::discover(self, generation).await,
        }
    }

    /// Measured, not guessed: Qwen-VL charges by area, Gemma a flat rate per
    /// image. Returns `(per_pixel, fixed)`, or `None` where the protocol
    /// cannot tell.
    pub async fn measure_image_cost(&self, probe_png: &[u8], width: u32, height: u32) -> Option<(f32, f32)> {
        match self.protocol() {
            ApiProtocol::OpenAi => crate::openai::measure_image_cost(self, probe_png, width, height).await,
            _ => None,
        }
    }
}

/// Builds the shared HTTP client with explicit timeouts intact. If a custom
/// `FLASHAGENT_USER_AGENT` contains invalid header bytes, falls back to the
/// same timeout-configured client without the custom User-Agent rather than
/// silently stripping timeouts via `Client::default()`.
fn build_http_client() -> reqwest::Client {
    let base = || {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(300))
    };
    base()
        .user_agent(user_agent())
        .build()
        .or_else(|_| base().build())
        .expect("failed to build HTTP client")
}

/// OpenCode's gateway asks third-party agents to name themselves, and reqwest
/// sends no User-Agent of its own. The version is the release's when the
/// release build pins one (`FLASHAGENT_VERSION`), the crate's otherwise.
fn user_agent() -> String {
    // A gateway that serves only the clients it knows can be met with
    // FLASHAGENT_USER_AGENT -- the owner's call to make, not the agent's.
    std::env::var("FLASHAGENT_USER_AGENT")
        .ok()
        .map(|ua| ua.trim().to_string())
        .filter(|ua| !ua.is_empty())
        .unwrap_or_else(|| format!("flashagent/{}", option_env!("FLASHAGENT_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))))
}

/// `opencode.ai` itself or a subdomain: the host whose Go routes refuse a
/// request that carries no `x-opencode-session`.
fn is_opencode_host(url: &str) -> bool {
    crate::protocol::host_matches(url, "opencode.ai")
}

/// Shared non-cryptographic PRNG mixing wall clock, pid, and an atomic counter
/// for session IDs, synthetic tool call IDs, and retry jitter.
pub(crate) fn next_rand_u64() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut x =
        nanos ^ ((std::process::id() as u64) << 32) ^ COUNTER.fetch_add(1, Ordering::Relaxed).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 29;
    x
}

/// Nine alphanumeric characters, unique per process: accepted by Mistral/Ollama
/// templates as well as Gemini and OpenAI tool-call matching.
pub(crate) fn random_call_id() -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut n = next_rand_u64();
    (0..9)
        .map(|_| {
            let c = ALPHABET[(n % ALPHABET.len() as u64) as usize] as char;
            n /= ALPHABET.len() as u64;
            c
        })
        .collect()
}

/// A conversation id for the session header, for when the app has not named
/// one: the wizard's probe clients beside the chat are conversations of their
/// own as far as the gateway is concerned, and two of them must not share an
/// id any more than two launches must.
fn generated_session_id() -> String {
    format!("fa-{:016x}", next_rand_u64())
}

/// The wait before retry number `attempt`, which is at least 1 in every
/// caller. Doubling from there, a third of it taken off at random, and never
/// past half a minute: several agents pointed at one gateway otherwise take
/// their 429 and hit it again on the same second, in lockstep, and the gateway
/// keeps saying no. `attempt` is `usize` and this is reachable from a public,
/// unclamped setting, so the doubling saturates rather than overflowing into
/// a panic or a zero-length sleep.
fn backoff(attempt: usize) -> Duration {
    const CAP: u64 = 30;
    let millis = 2u64.saturating_pow(attempt.min(16) as u32).saturating_mul(1000).min(CAP * 1000);
    let spread = millis / 3;
    Duration::from_millis(millis.saturating_sub(jitter(spread)))
}

/// A number in `0..bound`.
fn jitter(bound: u64) -> u64 {
    if bound == 0 { 0 } else { next_rand_u64() % bound }
}

/// How long one whole response may take, bytes or not. Generous: a slow local
/// model streams for many minutes. `FLASHAGENT_STREAM_DEADLINE_SECS` overrides
/// it, and a test uses [`pump_within`] directly.
fn stream_deadline(task: Option<crate::TaskWindow>) -> Duration {
    static DEADLINE: std::sync::LazyLock<Option<Duration>> = std::sync::LazyLock::new(|| {
        std::env::var("FLASHAGENT_STREAM_DEADLINE_SECS")
            .ok()
            .and_then(|v| Duration::try_from_secs_f64(v.trim().parse().ok()?).ok())
            .filter(|d| !d.is_zero())
    });
    match task {
        // The agent loop handles expiry and preserves partial output. Give
        // it priority over a simultaneous transport timeout.
        Some(window) => {
            let bound = window.remaining() + Duration::from_secs(1);
            DEADLINE.map_or(bound, |explicit| explicit.min(bound))
        }
        None => DEADLINE.unwrap_or(Duration::from_secs(3600)),
    }
}

/// Streams a successful response through `decoder`. The request counts as
/// running until the last byte. A body that ends without a frame saying why
/// the answer ended ends with [`LlmError::Stream`]: a TCP FIN with no error is
/// what flaky wifi and a proxy killing an idle upstream look like, and
/// reporting that as a finished answer puts half a reply into the history.
///
/// The read timeout on the client is per read, not per response: a server that
/// trickles bytes (Anthropic's `ping` during a long thinking block, any gateway
/// that keeps an SSE comment alive) resets it forever, and the turn never ends.
/// So the whole read is under one deadline here.
pub(crate) fn pump(resp: reqwest::Response, busy: Busy, decoder: impl WireDecoder, options: &TurnOptions) -> EventStream {
    pump_within(resp, busy, decoder, stream_deadline(options.task))
}

/// Brief drain window for trailing usage frames after a decoder emits `Done`
/// without an explicit end-of-stream sentinel (e.g. OpenAI `finish_reason`
/// before `[DONE]`, or Gemini `finishReason` before a trailing usage chunk).
/// Bounds wait time so a stalled TCP connection never hangs the turn.
const POST_TERMINAL_DRAIN: Duration = Duration::from_millis(500);

/// [`pump`], with the deadline the caller wants.
pub(crate) fn pump_within(resp: reqwest::Response, busy: Busy, mut decoder: impl WireDecoder, deadline: Duration) -> EventStream {
    let (tx, rx) = mpsc::channel::<Result<LlmEvent, LlmError>>(256);
    tokio::spawn(async move {
        // The server keeps generating while this task reads.
        let _busy = busy;
        let mut terminal = None;
        let mut usage: Option<crate::types::Usage> = None;
        let mut total_bytes = 0usize;
        let mut body = resp.bytes_stream();
        let mut drain_deadline: Option<tokio::time::Instant> = None;
        let read = async {
            loop {
                let chunk = if let Some(until) = drain_deadline {
                    tokio::select! {
                        biased;
                        _ = tx.closed() => return,
                        chunk = body.next() => chunk,
                        _ = tokio::time::sleep_until(until) => break,
                    }
                } else {
                    tokio::select! {
                        biased;
                        _ = tx.closed() => return,
                        chunk = body.next() => chunk,
                    }
                };
                let Some(chunk) = chunk else { break };
                let items = match chunk {
                    Ok(bytes) => {
                        total_bytes = total_bytes.saturating_add(bytes.len());
                        if total_bytes > MAX_RESPONSE_BYTES {
                            vec![Err(LlmError::Stream(format!("the response exceeded the {} MiB byte limit", MAX_RESPONSE_BYTES / (1024 * 1024))))]
                        } else {
                            decoder.feed(&bytes)
                        }
                    }
                    Err(e) => vec![Err(LlmError::Stream(e.to_string()))],
                };
                if !forward(&tx, items, &mut terminal, &mut usage).await {
                    return;
                }
                if decoder.stream_complete() {
                    break;
                }
                if terminal.is_some() && drain_deadline.is_none() {
                    drain_deadline = Some(tokio::time::Instant::now() + POST_TERMINAL_DRAIN);
                }
            }
            if !forward(&tx, decoder.finish(), &mut terminal, &mut usage).await {
                return;
            }
            if let Some(usage) = usage.take() {
                if tx.send(Ok(LlmEvent::Usage(usage.normalized()))).await.is_err() {
                    return;
                }
            }
            if let Some(reason) = terminal {
                let _ = tx.send(Ok(LlmEvent::Done(reason))).await;
            } else if !decoder.saw_terminal() {
                let _ = tx.send(Err(LlmError::Stream(CLOSED_EARLY.into()))).await;
            }
        };
        // An error, not a hang: what was streamed so far is already out, and a
        // turn that has been reading for this long has heard the server say
        // nothing for all of it.
        if tokio::time::timeout(deadline, read).await.is_err() {
            if let Some(usage) = usage.take() {
                let _ = tx.send(Ok(LlmEvent::Usage(usage.normalized()))).await;
            }
            let _ = tx
                .send(Err(LlmError::Stream(format!(
                    "the stream did not end within {}s and was cut off",
                    deadline.as_secs()
                ))))
                .await;
        }
    });
    Box::pin(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|item| (item, rx)) }))
}

/// False once the reader is gone or an error has been passed on: an error ends the stream.
async fn forward(
    tx: &mpsc::Sender<Result<LlmEvent, LlmError>>,
    items: Vec<Result<LlmEvent, LlmError>>,
    terminal: &mut Option<crate::types::FinishReason>,
    usage: &mut Option<crate::types::Usage>,
) -> bool {
    for item in items {
        if let Ok(LlmEvent::Usage(snapshot)) = item {
            usage.get_or_insert_with(Default::default).merge_latest(snapshot.normalized());
            continue;
        }
        let failed = item.is_err();
        if failed {
            if let Some(usage) = usage.take() {
                if tx.send(Ok(LlmEvent::Usage(usage.normalized()))).await.is_err() { return false; }
            }
        }
        if let Ok(LlmEvent::Done(reason)) = item {
            terminal.get_or_insert(reason);
            continue;
        }
        if tx.send(item).await.is_err() || failed {
            return false;
        }
    }
    true
}

#[async_trait]
impl crate::LlmBackend for Client {
    fn name(&self) -> &str {
        self.protocol().id()
    }

    async fn stream(&self, messages: &[ChatMessage], tools: &[ToolSpec]) -> Result<EventStream, LlmError> {
        self.stream_with_options(messages, tools, &TurnOptions::default()).await
    }

    async fn stream_with_options(
        &self,
        messages: &[ChatMessage],
        tools: &[ToolSpec],
        options: &TurnOptions,
    ) -> Result<EventStream, LlmError> {
        let options = &self.sampling_for_protocol(options);
        match self.protocol() {
            ApiProtocol::OpenAi => crate::openai::stream(self, messages, tools, options).await,
            ApiProtocol::Anthropic => crate::anthropic::stream(self, messages, tools, options).await,
            ApiProtocol::Gemini => crate::gemini::stream(self, messages, tools, options).await,
            ApiProtocol::Ollama => crate::ollama::stream(self, messages, tools, options).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_does_not_hide_the_opencode_host() {
        assert!(is_opencode_host("https://opencode.ai/inference/go/v1"));
        assert!(is_opencode_host("https://opencode.ai:443/inference/go/v1"));
        assert!(is_opencode_host("https://api.opencode.ai/v1"));
        assert!(!is_opencode_host("https://notopencode.ai/v1"));
    }

    fn client(model: &str) -> Client {
        Client::new(Endpoint::new(ApiProtocol::OpenAi, "http://localhost:1234/v1", None), model)
    }

    #[test]
    fn an_opencode_endpoint_carries_the_session_header_and_others_do_not() {
        let opencode = Client::new(Endpoint::new(ApiProtocol::OpenAi, "https://opencode.ai/inference/go/v1", Some("k".into())), "m");
        // Generated, not empty: a probe client names itself out of the box.
        assert!(opencode.session_id().starts_with("fa-"), "{}", opencode.session_id());
        let headers = crate::openai::headers(&opencode);
        assert!(
            headers.get("x-opencode-session").is_some_and(|v| v.as_bytes() == opencode.session_id().as_bytes()),
            "the gateway refuses to route a request without it"
        );

        opencode.set_session_id("session_1793555555_4021");
        let headers = crate::openai::headers(&opencode);
        assert_eq!(headers.get("x-opencode-session").unwrap(), "session_1793555555_4021");
        // The same id goes out whatever the protocol module builds the rest.
        assert_eq!(crate::gemini::headers(&opencode).get("x-opencode-session").unwrap(), "session_1793555555_4021");
        assert_eq!(crate::anthropic::headers(&opencode).get("x-opencode-session").unwrap(), "session_1793555555_4021");

        let local = client("m");
        assert!(crate::openai::headers(&local).get("x-opencode-session").is_none(), "a localhost server was never asked for it");
        let cloud = Client::new(Endpoint::new(ApiProtocol::OpenAi, "https://api.openai.com/v1", Some("k".into())), "m");
        assert!(crate::openai::headers(&cloud).get("x-opencode-session").is_none(), "an id of ours says nothing to another cloud");
        // A subdomain is the same gateway.
        let sub = Client::new(Endpoint::new(ApiProtocol::OpenAi, "https://staging.opencode.ai/inference/go/v1", None), "m");
        assert!(crate::openai::headers(&sub).get("x-opencode-session").is_some());
        // A lookalike path on another host is not.
        let lookalike = Client::new(Endpoint::new(ApiProtocol::OpenAi, "https://example.com/opencode.ai/v1", None), "m");
        assert!(crate::openai::headers(&lookalike).get("x-opencode-session").is_none());
    }

    #[test]
    fn a_provider_s_own_user_agent_rides_every_request() {
        let llm = Client::new(
            Endpoint::new(ApiProtocol::OpenAi, "https://gateway.example/v1", Some("k".into())).with_user_agent(Some("opencode/1.0.0".into())),
            "m",
        );
        assert_eq!(
            crate::openai::headers(&llm).get(reqwest::header::USER_AGENT).unwrap(),
            "opencode/1.0.0",
            "some gateways serve only the clients they know"
        );
        assert_eq!(crate::anthropic::headers(&llm).get(reqwest::header::USER_AGENT).unwrap(), "opencode/1.0.0");
        // Without one, the header says nothing and reqwest's default stands.
        let plain = client("m");
        assert!(crate::openai::headers(&plain).get(reqwest::header::USER_AGENT).is_none());
        // A blank or whitespace one is no name at all.
        let blank = Client::new(
            Endpoint::new(ApiProtocol::OpenAi, "https://gateway.example/v1", None).with_user_agent(Some("   ".into())),
            "m",
        );
        assert!(crate::openai::headers(&blank).get(reqwest::header::USER_AGENT).is_none());
    }

    #[test]
    fn the_environment_can_name_the_agent_for_gateways_that_whitelist_clients() {
        std::env::set_var("FLASHAGENT_USER_AGENT", "opencode/1.0.0");
        assert_eq!(user_agent(), "opencode/1.0.0");
        std::env::set_var("FLASHAGENT_USER_AGENT", "   ");
        assert!(user_agent().starts_with("flashagent/"), "a blank override is no name");
        std::env::remove_var("FLASHAGENT_USER_AGENT");
        assert!(user_agent().starts_with("flashagent/"));
    }

    #[test]
    fn two_clients_do_not_share_a_generated_session_id() {
        let a = client("m");
        let b = client("m");
        assert_ne!(a.session_id(), b.session_id(), "the wizard's probe and the chat are separate conversations");
        a.set_session_id(" one with spaces  ");
        assert_eq!(a.session_id(), "one with spaces", "trimmed, so the header value is what was meant");
    }

    #[test]
    fn the_backoff_grows_and_stays_inside_its_ceiling() {
        // `set_max_retries` is public and unclamped, so a large setting really
        // does reach an attempt where `2u64.pow(attempt)` would overflow.
        for attempt in 1..200 {
            let wait = backoff(attempt);
            assert!(wait <= Duration::from_secs(30), "attempt {attempt} waited {wait:?}");
            // Jitter only ever takes a third off, so the wait stays inside the
            // envelope the doubling asked for.
            let asked = Duration::from_millis((2u64.saturating_pow(attempt.min(16) as u32) * 1000).min(30_000));
            assert!(wait >= asked * 2 / 3, "attempt {attempt} waited {wait:?}, asked for {asked:?}");
        }
        // Jitter: two calls at the same attempt are not the same wait, so
        // several agents pointed at one gateway do not march in lockstep.
        let draws: Vec<u64> = (0..32).map(|_| backoff(5).as_millis() as u64).collect();
        assert!(draws.iter().any(|&d| d != draws[0]), "every draw was {draws:?}");
        assert!(jitter(0) == 0 && jitter(10) < 10);
    }

    // The invariant every retry path has to keep: a request that has already
    // streamed events is never sent again, because a tool call in those
    // events may already have been run.
    #[tokio::test]
    async fn no_retry_ever_re_sends_a_request_that_streamed() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // Answers the first attempt with a stream that stops mid tool call, and
        // counts every request it is given.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let asked = Arc::new(std::sync::Mutex::new(0usize));
        let counted = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                *counted.lock().unwrap() += 1;
                let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n";
                sock.write_all(head.as_bytes()).await.ok();
                for frame in [
                    r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_a","name":"run_shell","input":{}}}"#,
                r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"comm"}}"#,
                ] {
                    let piece = format!("{frame}\n\n");
                    let chunked = format!("{:x}\r\n{piece}\r\n", piece.len());
                    if sock.write_all(chunked.as_bytes()).await.is_err() {
                        return;
                    }
                }
                // The chunked body ends cleanly: a FIN with no error, which is
                // what flaky wifi and a proxy killing an idle upstream look like.
                let _ = sock.write_all(b"0\r\n\r\n").await;
                let _ = sock.flush().await;
            }
        });

        let llm = Client::new(Endpoint::new(ApiProtocol::Anthropic, url, None), "m");
        llm.set_max_retries(3);
        let mut events = <Client as crate::LlmBackend>::stream_with_options(&llm, &[ChatMessage::user("run a tool")], &[], &TurnOptions::default())
            .await
            .expect("the request was accepted");
        let mut seen = Vec::new();
        while let Some(item) = events.next().await {
            seen.push(item);
            // Nothing here may re-send: the tool call is already half on screen.
            assert_eq!(*asked.lock().unwrap(), 1, "the request was sent again after it had streamed");
        }
        assert!(
            matches!(seen.last(), Some(Err(LlmError::Stream(m))) if m == CLOSED_EARLY),
            "a stream cut mid tool call is not a finished turn: {seen:?}"
        );
        assert!(!seen.iter().any(|e| matches!(e, Ok(LlmEvent::Done(_)))), "{seen:?}");
    }

    /// A rate limit is waited out, but only while the request has generated
    /// nothing: `max_retries` bounds those attempts too, so asking for none
    /// really means none.
    #[tokio::test]
    async fn a_rate_limit_is_waited_out_only_as_many_times_as_was_asked_for() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let serve = |status: &'static str, asked: Arc<std::sync::Mutex<usize>>| async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/v1", listener.local_addr().unwrap());
            let counted = asked.clone();
            tokio::spawn(async move {
                while let Ok((mut sock, _)) = listener.accept().await {
                    let mut buf = [0u8; 4096];
                    let _ = sock.read(&mut buf).await;
                    *counted.lock().unwrap() += 1;
                    let resp = format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            });
            url
        };

        let zero = Arc::new(std::sync::Mutex::new(0usize));
        let llm = Client::new(Endpoint::new(ApiProtocol::OpenAi, serve("429 Too Many Requests", zero.clone()).await, None), "m");
        llm.set_max_retries(0);
        // The retries are used up, so the last 429 is returned as it came:
        // what to do about a rate limit is the caller's, not this layer's.
        let resp = llm.post(&llm.base_url(), &reqwest::header::HeaderMap::new(), &serde_json::json!({})).await.unwrap();
        assert_eq!(resp.status().as_u16(), 429, "the rate limit is passed back, not hidden");
        assert_eq!(*zero.lock().unwrap(), 1, "zero retries asked for, and got");

        let few = Arc::new(std::sync::Mutex::new(0usize));
        let llm = Client::new(Endpoint::new(ApiProtocol::OpenAi, serve("429 Too Many Requests", few.clone()).await, None), "m");
        llm.set_max_retries(2);
        let resp = llm.post(&llm.base_url(), &reqwest::header::HeaderMap::new(), &serde_json::json!({})).await.unwrap();
        assert_eq!(resp.status().as_u16(), 429);
        assert_eq!(*few.lock().unwrap(), 3, "two retries, so three attempts");
    }

    #[test]
    fn a_wait_for_the_rate_limit_is_not_reported_once_it_is_over() {
        let llm = client("m");
        assert_eq!(llm.waiting_for_rate_limit(), None, "nothing is being waited for");
        *llm.rate_limit_wait.write() = Some(Instant::now() + Duration::from_secs(5));
        assert!(llm.waiting_for_rate_limit().is_some_and(|left| left <= Duration::from_secs(5)));
        *llm.rate_limit_wait.write() = Some(Instant::now() - Duration::from_secs(1));
        assert_eq!(llm.waiting_for_rate_limit(), None, "an expired wait is over");
    }

    #[tokio::test]
    async fn the_status_line_can_see_the_wait_a_rate_limit_asked_for() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let mut first = true;
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let resp = if first {
                    first = false;
                    "HTTP/1.1 429 Too Many Requests\r\nretry-after: 1\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                } else {
                    "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok"
                };
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        let llm = Arc::new(Client::new(Endpoint::new(ApiProtocol::OpenAi, url, None), "m"));
        llm.set_max_retries(1);
        let asking = {
            let llm = llm.clone();
            tokio::spawn(async move { llm.post(&llm.base_url(), &reqwest::header::HeaderMap::new(), &serde_json::json!({})).await })
        };
        let mut seen = None;
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            seen = llm.waiting_for_rate_limit();
            if seen.is_some() {
                break;
            }
        }
        assert!(seen.is_some_and(|left| left <= Duration::from_secs(1)), "the wait was not visible: {seen:?}");
        let resp = asking.await.unwrap().unwrap();
        assert_eq!(resp.status().as_u16(), 200, "the retry went out after the wait");
        assert_eq!(llm.waiting_for_rate_limit(), None, "and the line stops saying it waited");
    }

    #[test]
    fn the_cheap_reads_agree_with_the_copying_one() {
        // The status line asks these many times a second, and `discovery` copies
        // a model list that is around 750 KB on a cloud API. They must not drift
        // apart from what they stand in for.
        let llm = client("m");
        assert!(!llm.has_discovery());
        assert_eq!(llm.discovery_kind(), None);
        assert_eq!(llm.discovery_kind(), llm.discovery().map(|d| d.kind));

        *llm.discovery.write() = Some(crate::thinking::ServerDiscovery {
            base_url: "http://localhost:1234/v1".into(),
            models: Vec::new(),
            active_model: None,
            kind: crate::thinking::ServerKind::LmStudio,
            // It answered, it just had nothing loaded to list.
            reachable_without_listing: true,
        });
        assert!(llm.has_discovery());
        assert_eq!(llm.has_discovery(), llm.discovery().is_some_and(|d| d.is_reachable()));
        assert_eq!(llm.discovery_kind(), Some(crate::thinking::ServerKind::LmStudio));
        assert_eq!(llm.discovery_kind(), llm.discovery().map(|d| d.kind));

        // A discovery that saw nothing and got no answer is not a server.
        *llm.discovery.write() = Some(crate::thinking::ServerDiscovery {
            base_url: "http://localhost:1234/v1".into(),
            kind: crate::thinking::ServerKind::LmStudio,
            reachable_without_listing: false,
            ..Default::default()
        });
        assert!(!llm.has_discovery(), "nothing answered and nothing was seen");
    }

    #[test]
    fn switching_models_does_not_keep_the_old_model_s_thinking_profile() {
        // Regression: the previous model's profile was kept after a model switch.
        let llm = client("thinker").with_profile(ThinkingProfile {
            presets: vec!["off".into(), "on".into()],
            protocol: crate::thinking::ThinkingProtocol::LmStudio,
            supported: true,
            default_preset: Some("on".into()),
        });
        assert!(llm.profile().is_some_and(|p| p.supported));
        llm.set_model("a-model-that-cannot-reason");
        assert!(llm.profile().is_none(), "an unknown model inherits nothing from the one before it");
        llm.set_model("a-model-that-cannot-reason");
        assert!(llm.profile().is_none(), "setting the same model again changes nothing");
    }

    #[test]
    fn a_saved_level_the_model_does_not_have_is_not_sent_as_it_stands() {
        // Seen live: the setting said xhigh, the model listed
        // [high, medium, low, minimal, none], and the request still carried
        // xhigh: the gateway either drops it or refuses it, and the setting
        // reads as applied while nothing is thinking.
        let llm = client("m").with_profile(ThinkingProfile {
            presets: vec!["none".into(), "minimal".into(), "low".into(), "medium".into(), "high".into()],
            protocol: crate::thinking::ThinkingProtocol::Anthropic,
            supported: true,
            default_preset: Some("high".into()),
        });
        let asked = |effort: &str, thinking: ThinkingEffort| {
            llm.resolve_effort(
                &[ChatMessage::user("hi")],
                &TurnOptions { thinking, custom_effort: Some(effort.into()), ..Default::default() },
            )
        };
        // xhigh is above everything this model has, so its own default is the
        // honest answer.
        assert_eq!(asked("xhigh", ThinkingEffort::Default).as_deref(), Some("high"));
        // A level it does have is passed through untouched.
        assert_eq!(asked("medium", ThinkingEffort::Medium).as_deref(), Some("medium"));
        // "none" is a real level here, so the stall retry keeps working.
        assert_eq!(asked("none", ThinkingEffort::Off).as_deref(), Some("none"));
    }

    #[test]
    fn a_level_the_server_never_described_is_still_sent_as_it_stands() {
        // Nothing is known about this model's presets, so guessing a ladder
        // would replace a working setting with a worse one.
        let llm = client("m").with_profile(ThinkingProfile::unreported());
        assert_eq!(
            llm.resolve_effort(&[ChatMessage::user("hi")], &TurnOptions { custom_effort: Some("xhigh".into()), ..Default::default() }).as_deref(),
            Some("xhigh")
        );
        let none = client("m").with_profile(ThinkingProfile::unsupported());
        assert_eq!(
            none.resolve_effort(&[ChatMessage::user("hi")], &TurnOptions { custom_effort: Some("xhigh".into()), ..Default::default() }).as_deref(),
            Some("xhigh"),
            "a model that cannot think still has its setting passed through unchanged"
        );
    }

    #[test]
    fn the_learned_effort_correction_is_never_more_than_one_step() {
        // Clamped, so a bad streak cannot pin the model at "off".
        let llm = client("m");
        assert_eq!(llm.effort_bias(), 0, "nothing learned yet");
        llm.set_effort_bias(-7);
        assert_eq!(llm.effort_bias(), -1);
        llm.set_effort_bias(7);
        assert_eq!(llm.effort_bias(), 1);
        llm.set_effort_bias(0);
        assert_eq!(llm.effort_bias(), 0);
    }

    #[test]
    fn the_sheet_that_says_temperature_is_refused_is_believed_before_the_refusal() {
        // OpenCode's catalog says which sampling a model takes. Learning it
        // from a 400 costs a refused request on every launch, and a reply cap
        // above what the model may write is rejected whole rather than cut.
        let llm = client("m");
        *llm.discovery.write() = Some(ServerDiscovery {
            base_url: "https://opencode.ai/inference/go/v1".into(),
            models: vec![DiscoveredModel {
                id: "m".into(),
                limits: crate::thinking::ModelLimits {
                    prompt: Some(200_000),
                    output: Some(65_536),
                    refuses_temperature: true,
                    refuses_top_p: true,
                    refuses_top_k: false,
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        });
        let asked = TurnOptions { temperature: Some(0.6), top_p: Some(0.9), top_k: Some(20), max_tokens: Some(128_000), ..Default::default() };
        let sent = llm.sampling_for_protocol(&asked);
        assert_eq!((sent.temperature, sent.top_p, sent.top_k), (None, None, Some(20)), "only the fields the model refuses are dropped");
        assert_eq!(sent.max_tokens, Some(65_536), "a reply longer than the model may write is rejected whole");
        assert_eq!(llm.sampling_for_protocol(&TurnOptions { max_tokens: Some(1000), ..Default::default() }).max_tokens, Some(1000), "a cap under the model's own stays as asked");
        // Another model on the same server has nothing on its sheet.
        llm.set_model("other");
        assert_eq!(llm.sampling_for_protocol(&asked), asked);
    }

    #[test]
    fn a_maker_tuned_api_chooses_its_own_sampling_unless_the_user_set_it_by_hand() {
        let options = TurnOptions { temperature: Some(0.6), top_p: Some(0.95), top_k: Some(20), min_p: Some(0.0), max_tokens: Some(100), ..Default::default() };
        let llm = client("m");
        assert_eq!(llm.sampling_for_protocol(&options), options, "local servers get the preset");
        for protocol in [ApiProtocol::Anthropic, ApiProtocol::Gemini] {
            llm.set_endpoint(Endpoint::new(protocol, "https://example.invalid", None));
            let sent = llm.sampling_for_protocol(&options);
            assert_eq!((sent.temperature, sent.top_p, sent.top_k, sent.min_p), (None, None, None, None), "{protocol}");
            assert_eq!(sent.max_tokens, Some(100), "the output cap is not sampling");
            llm.set_user_sampling(true);
            assert_eq!(llm.sampling_for_protocol(&options), options, "{protocol}: set by hand, sent as set");
            llm.set_user_sampling(false);
        }
    }

    #[test]
    fn a_context_window_is_named_as_people_name_it() {
        use crate::thinking::token_count_label as label;
        assert_eq!([label(1_000_000), label(1_048_576), label(2_000_000), label(1_500_000)], ["1M", "1M", "2M", "1.5M"]);
        assert_eq!([label(128_000), label(131_072), label(262_144), label(32_768), label(200_000)], ["128k", "131k", "262k", "33k", "200k"]);
        let mut m = DiscoveredModel { id: "m".into(), display_name: None, is_loaded: false, context_length: Some(1_000_000), max_context_length: None, thinking: ThinkingProfile::unreported(), supports_tools: true, supports_vision: false, ..Default::default() };
        assert_eq!(m.context_display().as_deref(), Some("1M ctx"), "it read 977k ctx");
        m.context_length = Some(131_072);
        assert_eq!(m.context_display().as_deref(), Some("131k ctx"));
    }

    #[test]
    fn a_model_a_keyed_server_does_not_list_is_never_swapped_for_another() {
        let listed = |id: &str| DiscoveredModel {
            persistent: None,
            tool_progress: false,
            id: id.into(),
            display_name: None,
            is_loaded: false,
            context_length: None,
            max_context_length: None,
            thinking: ThinkingProfile::unreported(),
            supports_tools: true,
            supports_vision: false,
            limits: Default::default(),
        };
        let models = || vec![listed("typesafe/jev-router"), listed("stealth/space-bunny-alpha"), listed("stealth/space-bunny-alpha-pro")];
        // One letter off, on OpenRouter: the first listed model was taken, and billed.
        let cloud = Client::new(Endpoint::new(ApiProtocol::OpenAi, "https://openrouter.ai/api/v1", Some("k".into())), "stealth/space-bunny-alfa");
        let disc = cloud.settle_discovery(0, models(), ServerKind::Other, None).unwrap();
        assert_eq!(cloud.model(), "stealth/space-bunny-alfa");
        assert!(disc.active_model.is_none());
        // A dated snapshot of the name is the same model; -pro is another.
        assert!(crate::thinking::same_model("claude-haiku-4-5-20251001", "claude-haiku-4-5"));
        assert!(crate::thinking::same_model("gpt-4o-2024-08-06", "gpt-4o"));
        assert!(!crate::thinking::same_model("gpt-5-pro", "gpt-5") && !crate::thinking::same_model("gpt-4o-audio-preview", "gpt-4o"));
        // A part of a name is not completed to a model the user did not name either.
        let cloud = Client::new(Endpoint::new(ApiProtocol::OpenAi, "https://openrouter.ai/api/v1", Some("k".into())), "stealth/space-bunny");
        cloud.settle_discovery(0, models(), ServerKind::Other, None);
        assert_eq!(cloud.model(), "stealth/space-bunny");
        // The exact name is taken, and nothing saved means the server picks.
        let cloud = Client::new(Endpoint::new(ApiProtocol::OpenAi, "https://openrouter.ai/api/v1", Some("k".into())), "stealth/space-bunny-alpha");
        assert_eq!(cloud.settle_discovery(0, models(), ServerKind::Other, None).unwrap().active_model.unwrap().id, "stealth/space-bunny-alpha");
        let cloud = Client::new(Endpoint::new(ApiProtocol::OpenAi, "https://openrouter.ai/api/v1", Some("k".into())), "");
        cloud.settle_discovery(0, models(), ServerKind::Other, None);
        assert_eq!(cloud.model(), "typesafe/jev-router");
        // A local server without a key still serves what it has.
        let local = Client::new(Endpoint::new(ApiProtocol::OpenAi, "http://localhost:8000/v1", None), "gone-model");
        local.settle_discovery(0, models(), ServerKind::Other, None);
        assert_eq!(local.model(), "typesafe/jev-router");
    }

    #[test]
    fn another_server_starts_with_nothing_learned_about_the_last_one() {
        let llm = client("m").with_profile(ThinkingProfile {
            presets: vec!["low".into(), "high".into()],
            protocol: crate::thinking::ThinkingProtocol::ReasoningEffort,
            supported: true,
            default_preset: None,
        });
        llm.settle_discovery(
            0,
            vec![DiscoveredModel {
                persistent: None,
                tool_progress: false,
                id: "m".into(),
                display_name: None,
                is_loaded: true,
                context_length: Some(8192),
                max_context_length: None,
                thinking: ThinkingProfile::unreported(),
                supports_tools: true,
                supports_vision: false,
                limits: Default::default(),
            }],
            ServerKind::LmStudio,
            None,
        );
        assert!(llm.discovery().is_some());

        llm.set_endpoint(Endpoint::new(ApiProtocol::OpenAi, "http://localhost:1234/v1/", None));
        assert!(llm.discovery().is_some(), "the same endpoint, written differently, is not a change");

        llm.set_endpoint(Endpoint::new(ApiProtocol::Anthropic, "https://api.anthropic.com", Some("k".into())));
        assert_eq!(llm.protocol(), ApiProtocol::Anthropic);
        assert_eq!(llm.base_url(), "https://api.anthropic.com");
        assert!(llm.discovery().is_none() && llm.profile().is_none());
        assert_eq!(llm.model(), "m", "the caller picks the next model");
        assert_eq!(crate::LlmBackend::name(&llm), "anthropic");
    }

    #[tokio::test]
    async fn what_the_server_left_behind_answers_is_not_kept() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // Holds every answer until the client has moved on.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let old = format!("http://{}", listener.local_addr().unwrap());
        let release = Arc::new(tokio::sync::Semaphore::new(0));
        let (asked_tx, mut asked) = mpsc::unbounded_channel();
        let held = release.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let (held, asked_tx) = (held.clone(), asked_tx.clone());
                tokio::spawn(async move {
                    let _ = sock.read(&mut [0u8; 4096]).await;
                    let _ = asked_tx.send(());
                    let _permit = held.acquire().await;
                    let body = r#"{"data":[{"id":"old-model"}]}"#;
                    let head = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                    let _ = sock.write_all(format!("{head}{body}").as_bytes()).await;
                });
            }
        });

        let llm = Client::new(Endpoint::new(ApiProtocol::OpenAi, format!("{old}/v1"), None), "new-model");
        let switch = async {
            asked.recv().await;
            llm.set_endpoint(Endpoint::new(ApiProtocol::OpenAi, "http://127.0.0.1:9/v1", None));
            release.add_permits(16);
        };
        let (found, ()) = tokio::join!(llm.discover_server(), switch);
        assert!(found.is_none(), "the old server's list came back as the new one's");
        assert!(llm.discovery().is_none());
        assert_eq!(llm.model(), "new-model", "the old server's model replaced the chosen one");
        assert!(llm.working_models_url.read().is_none());
    }

    #[tokio::test]
    async fn done_is_emitted_promptly_even_when_server_holds_tcp_open_after_terminal_frame() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let (_hold_tx, hold_rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n";
            let _ = sock.write_all(head.as_bytes()).await;
            for frame in [
                "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\n",
                "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":2}}\n\n",
                "data: [DONE]\n\n",
            ] {
                let chunked = format!("{:x}\r\n{frame}\r\n", frame.len());
                let _ = sock.write_all(chunked.as_bytes()).await;
            }
            let _ = sock.flush().await;
            // Hold the TCP connection open without sending `0\r\n\r\n` or FIN.
            let _ = hold_rx.await;
        });

        let llm = Client::new(Endpoint::new(ApiProtocol::OpenAi, url, None), "m");
        let mut stream = <Client as crate::LlmBackend>::stream(&llm, &[ChatMessage::user("hi")], &[])
            .await
            .unwrap();
        let events: Vec<_> = tokio::time::timeout(Duration::from_secs(2), async {
            let mut out = Vec::new();
            while let Some(item) = stream.next().await {
                out.push(item.unwrap());
            }
            out
        })
        .await
        .expect("stream hung waiting for TCP EOF after [DONE]");
        assert!(events.contains(&LlmEvent::TextDelta("hi".into())));
        assert!(events.iter().any(|e| matches!(e, LlmEvent::Usage(u) if u.prompt == Some(10))));
        assert_eq!(events.last(), Some(&LlmEvent::Done(crate::types::FinishReason::Stop)));
    }
}
