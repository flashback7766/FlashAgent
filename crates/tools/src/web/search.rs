//! One request per provider, in order. Share only the rate limits of public
//! endpoints across sessions. Each conversation owns its result cache.
use std::collections::VecDeque;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, SystemTime};
use reqwest::{Client, header};
use tokio::sync::{Mutex, Semaphore, watch};
use tokio::time::{Instant, sleep_until, timeout};

use super::{read_body_capped, results, SearchResult, ToolError};

const BUDGET: Duration = Duration::from_secs(24);
const MAX_QUERIES: usize = 32;
const MAX_QUERY_CHARS: usize = 2048;
const DEFAULT_ORDER: [Engine; 4] = [Engine::Brave, Engine::Firecrawl, Engine::Mwmbl, Engine::DuckDuckGo];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Engine { Brave, Firecrawl, Mwmbl, DuckDuckGo }

impl Engine {
    fn url(self) -> &'static str {
        match self {
            Self::Brave => "https://api.search.brave.com/res/v1/web/search",
            Self::Firecrawl => "https://api.firecrawl.dev/v2/search",
            Self::Mwmbl => "https://api.mwmbl.org/api/v2/search/",
            Self::DuckDuckGo => "https://html.duckduckgo.com/html/",
        }
    }

    fn gate(self) -> Arc<Gate> {
        static FIRECRAWL: LazyLock<Arc<Gate>> = LazyLock::new(|| Gate::new(2, 0));
        static MWMBL: LazyLock<Arc<Gate>> = LazyLock::new(|| Gate::new(1, 1050));
        static DDG: LazyLock<Arc<Gate>> = LazyLock::new(|| Gate::new(1, 1200));
        match self {
            Self::Brave => Gate::new(1, 1000),
            Self::Firecrawl => FIRECRAWL.clone(),
            Self::Mwmbl => MWMBL.clone(),
            Self::DuckDuckGo => DDG.clone(),
        }
    }
}

// Never copy a service's error body, URL, query or API key into diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(super) enum Failure {
    #[error("HTTP {0}")]
    Http(u16),
    #[error("bot check")]
    Challenge,
    #[error("timed out")]
    Timeout,
    #[error("network error")]
    Network,
    #[error("unreadable results")]
    Invalid,
    #[error("response too large")]
    Oversized,
}

impl Failure {
    fn pause(self, retry_after: Option<Duration>) -> Duration {
        let seconds = match self {
            Self::Challenge | Self::Http(401 | 403) => 600,
            Self::Http(429) => 300,
            Self::Http(400 | 413 | 414 | 422) => 0, // A different query can work.
            Self::Invalid | Self::Oversized => 60,
            _ => 20,
        };
        retry_after.filter(|d| !d.is_zero()).unwrap_or(Duration::from_secs(seconds))
    }
}

fn retry_after(headers: &header::HeaderMap) -> Option<Duration> {
    let value = headers.get(header::RETRY_AFTER)?.to_str().ok()?.trim();
    let delay = match value.parse::<u64>() {
        Ok(seconds) => Duration::from_secs(seconds),
        Err(_) => httpdate::parse_http_date(value).ok()?.duration_since(SystemTime::now()).ok()?,
    };
    // A malformed server value must never overflow Instant addition.
    Some(delay.min(Duration::from_secs(365 * 24 * 3600)))
}

struct Gate {
    permits: Semaphore,
    interval: Duration,
    state: parking_lot::Mutex<State>,
}

#[derive(Default)]
struct State {
    next: Option<Instant>,
    paused: Option<(Instant, Failure)>,
}

impl Gate {
    fn new(parallel: usize, gap_ms: u64) -> Arc<Self> {
        Arc::new(Self {
            permits: Semaphore::new(parallel),
            interval: Duration::from_millis(gap_ms),
            state: Default::default(),
        })
    }

    /// Call after acquiring a permit. Only a real attempt consumes a slot.
    /// Sleep outside the lock so cancellation leaves no reservation behind.
    async fn enter(&self) -> Result<(), String> {
        loop {
            let next = {
                let mut state = self.state.lock();
                let now = Instant::now();
                if let Some((until, why)) = state.paused {
                    if until > now {
                        let seconds = (until - now).as_secs() + 1;
                        return Err(format!("{why}, paused for {seconds}s"));
                    }
                    state.paused = None;
                }
                match state.next {
                    Some(t) if t > now => t,
                    _ => {
                        state.next = Some(now + self.interval);
                        return Ok(());
                    }
                }
            };
            sleep_until(next).await;
        }
    }

    fn pause(&self, why: Failure, delay: Duration) {
        if delay.is_zero() { return; }
        let until = Instant::now() + delay;
        let mut state = self.state.lock();
        if state.paused.is_none_or(|(old, _)| old < until) {
            state.paused = Some((until, why));
        }
    }
}

struct Provider {
    engine: Engine,
    url: String,
    gate: Arc<Gate>,
    timeout: Duration,
}

impl Provider {
    fn new(engine: Engine) -> Self {
        Self {
            engine,
            url: engine.url().into(),
            gate: engine.gate(),
            timeout: Duration::from_secs(if engine == Engine::Firecrawl { 8 } else { 5 }),
        }
    }

    async fn attempt(&self, search: &Search, query: &str, count: u32) -> Result<Vec<SearchResult>, String> {
        let _permit = self.gate.permits.acquire().await.expect("search gates are never closed");
        self.gate.enter().await?;
        let mut retry = None;
        let response = timeout(self.timeout, self.request(search, query, count, &mut retry)).await
            .unwrap_or(Err(Failure::Timeout));
        response.map_err(|why| {
            let delay = why.pause(retry);
            self.gate.pause(why, delay);
            if delay.is_zero() { why.to_string() } else { format!("{why}, paused for {}s", delay.as_secs()) }
        })
    }

    async fn request(&self, search: &Search, query: &str, count: u32, retry: &mut Option<Duration>) -> Result<Vec<SearchResult>, Failure> {
        let http = &search.http;
        let request = match self.engine {
            Engine::Brave => {
                let mut token = header::HeaderValue::from_str(search.key.as_deref().ok_or(Failure::Http(401))?)
                    .map_err(|_| Failure::Http(401))?;
                token.set_sensitive(true);
                http.get(&self.url).header("X-Subscription-Token", token)
                    .query(&[("q", query), ("count", &count.to_string())])
            }
            Engine::Firecrawl => http.post(&self.url).json(&serde_json::json!({
                "query": query, "limit": count, "sources": ["web"]
            })),
            Engine::Mwmbl | Engine::DuckDuckGo => http.get(&self.url).query(&[("q", query)]),
        };
        let accept = if self.engine == Engine::DuckDuckGo { "text/html" } else { "application/json" };
        let mut resp = request.header(header::ACCEPT, accept).send().await.map_err(|e| {
            if e.is_timeout() { Failure::Timeout } else { Failure::Network }
        })?;
        *retry = retry_after(resp.headers());
        let status = resp.status();
        if status == 202 || super::challenge_header(&resp) { return Err(Failure::Challenge); }
        if !status.is_success() { return Err(Failure::Http(status.as_u16())); }
        let (body, truncated) = read_body_capped(&mut resp, "read search").await.map_err(|_| Failure::Network)?;
        if truncated { return Err(Failure::Oversized); }
        results::parse(self.engine, &body, count as usize)
    }
}

struct Entry {
    until: Instant,
    count: u32,
    found: Vec<SearchResult>,
}

// Cloning a slot while holding the queue lock means a live query can never
// be evicted. If the leader is cancelled, the next waiter can take over.
type Slot = Arc<Mutex<Option<Entry>>>;

/// A server shares one BuiltinTools among sessions. Scope query data to
/// the conversation that owns the turn, including parallel tool calls.
#[derive(Clone)]
pub struct SearchCache {
    entries: Arc<parking_lot::Mutex<VecDeque<(String, Slot)>>>,
    reset: watch::Sender<()>,
}

impl Default for SearchCache {
    fn default() -> Self {
        Self { entries: Default::default(), reset: watch::Sender::new(()) }
    }
}

tokio::task_local! {
    static SESSION_CACHE: SearchCache;
}

impl SearchCache {
    pub async fn scope<F: std::future::Future>(&self, turn: F) -> F::Output {
        SESSION_CACHE.scope(self.clone(), turn).await
    }

    fn clear(&self) {
        self.reset.send_replace(());
        self.entries.lock().clear();
    }

    fn slot(&self, query: &str) -> Result<Slot, ToolError> {
        let mut cache = self.entries.lock();
        let now = Instant::now();
        cache.retain(|(_, slot)| {
            Arc::strong_count(slot) > 1 || slot.try_lock().is_ok_and(|v| v.as_ref().is_some_and(|e| e.until > now))
        });
        let pair = if let Some(pos) = cache.iter().position(|(q, _)| q == query) {
            cache.remove(pos).expect("position in cache")
        } else {
            if cache.len() >= MAX_QUERIES {
                let pos = cache.iter().position(|(_, slot)| Arc::strong_count(slot) == 1)
                    .ok_or_else(|| ToolError::Other("search: too many simultaneous queries".into()))?;
                cache.remove(pos);
            }
            (query.to_owned(), Arc::new(Mutex::new(None)))
        };
        let slot = pair.1.clone();
        cache.push_back(pair);
        Ok(slot)
    }
}

pub(crate) struct Search {
    http: Client,
    key: Option<String>,
    providers: Vec<Provider>,
    local: Option<SearchCache>,
}

fn client_builder() -> reqwest::ClientBuilder {
    Client::builder()
        .user_agent(concat!("FlashAgent/", env!("CARGO_PKG_VERSION"), " (web search)"))
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(4))
}

fn client() -> Result<Client, ToolError> {
    client_builder().build().map_err(|_| ToolError::Other("cannot initialize the search client".into()))
}

impl Search {
    pub(crate) fn new(key: Option<String>, shared: bool) -> Result<Self, ToolError> {
        let selection = std::env::var_os("FLASHAGENT_SEARCH_PROVIDERS").map(|s| s.into_string().unwrap_or_default());
        let mut search = Self::configured(client()?, key, selection.as_deref());
        if shared { search.local = None; }
        Ok(search)
    }

    fn configured(http: Client, key: Option<String>, selection: Option<&str>) -> Self {
        let key = key.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let mut engines = Vec::new();
        if let Some(list) = selection {
            // This is also a privacy boundary. A typo must never send a
            // query to a provider the operator did not explicitly name.
            for value in list.split(',').map(str::trim) {
                let engine = match value.to_ascii_lowercase().as_str() {
                    "firecrawl" => Engine::Firecrawl,
                    "mwmbl" => Engine::Mwmbl,
                    "duckduckgo" => Engine::DuckDuckGo,
                    "brave" => Engine::Brave,
                    _ => { engines.clear(); break; }
                };
                if !engines.contains(&engine) { engines.push(engine); }
            }
        } else {
            engines.extend(DEFAULT_ORDER);
        }
        let providers = engines.into_iter().filter(|e| *e != Engine::Brave || key.is_some()).map(Provider::new).collect();
        Self { http, key, providers, local: Some(SearchCache::default()) }
    }

    fn cache(&self) -> SearchCache {
        // A task outside a server turn must not fall back to a global cache.
        self.local.clone().or_else(|| SESSION_CACHE.try_with(Clone::clone).ok()).unwrap_or_default()
    }

    pub fn clear(&self) {
        self.cache().clear();
    }

    pub async fn run(&self, query: &str, count: u32, enabled: impl Fn() -> bool) -> Result<String, ToolError> {
        let query = query.trim();
        if query.is_empty() || query.chars().count() > MAX_QUERY_CHARS {
            return Err(ToolError::Other(format!("search: provide a query of 1–{MAX_QUERY_CHARS} characters")));
        }
        if self.providers.is_empty() {
            return Err(ToolError::Other("search: check FLASHAGENT_SEARCH_PROVIDERS and the Brave key. No query sent.".into()));
        }
        let cache = self.cache();
        let mut cleared = cache.reset.subscribe();
        if !enabled() { return Err(ToolError::Other("web is turned off".into())); }
        let slot = cache.slot(query)?;
        // Changing session or switching web off also cancels waiters and
        // an in-flight request before it can fall back to another provider.
        tokio::select! {
            biased;
            _ = cleared.changed() => Err(ToolError::Other("search cancelled".into())),
            answer = timeout(BUDGET, self.lookup(query, count.clamp(1, 20), slot)) => {
                answer.map_err(|_| ToolError::Other("search: time limit reached. Do not repeat immediately. Fetch a known URL if available.".into()))?
            }
        }
    }

    async fn lookup(&self, query: &str, count: u32, slot: Slot) -> Result<String, ToolError> {
        let mut cached = slot.lock().await;
        if let Some(hit) = cached.as_ref().filter(|e| e.until > Instant::now() && (e.count >= count || e.found.is_empty())) {
            return Ok(results::format(&hit.found, count as usize));
        }

        let mut errors = Vec::new();
        for provider in &self.providers {
            match provider.attempt(self, query, count).await {
                Ok(found) => {
                    let text = results::format(&found, count as usize);
                    let ttl = if found.is_empty() { 20 } else { 120 };
                    *cached = Some(Entry { found, count, until: Instant::now() + Duration::from_secs(ttl) });
                    return Ok(text);
                }
                Err(reason) => errors.push(format!("{:?}: {reason}", provider.engine)),
            }
        }
        Err(ToolError::Other(format!("search unavailable ({}). Do not repeat immediately. Fetch a known URL if available.", errors.join(", "))))
    }
}

/// Keep the legacy signature. The private search client prevents redirects
/// from forwarding credentials or queries to an unselected destination.
pub async fn search(_http: &Client, api_key: &str, query: &str, count: u32) -> Result<String, ToolError> {
    Search::configured(client()?, Some(api_key.to_owned()), Some("brave"))
        .run(query, count, || true).await
}

pub async fn search_free(_http: &Client, query: &str, count: u32) -> Result<String, ToolError> {
    Search::new(None, false)?.run(query, count, || true).await
}

#[cfg(test)]
mod tests;
