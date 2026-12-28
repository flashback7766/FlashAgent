use super::*;
use flashagent_core::WebFailure;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const LINKS: &str = r#"{"success":true,"data":{"web":[{"url":"https://example.org/a","title":"A","description":"one"},{"url":"https://example.org/b","title":"B","description":"two"}]}}"#;
const ALT: &str = r#"{"results":[{"url":"https://docs.rs/","title":"Docs","content":"Rust packages"}]}"#;
const HTML: &str = r#"<a href="https://rust-lang.org/" class="result__a">Rust</a><a class="result__snippet">A language</a>"#;

struct Mock {
    base: String,
    requests: Arc<parking_lot::Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Mock {
    fn drop(&mut self) { self.task.abort(); }
}

impl Mock {
    async fn start(responses: Vec<(u16, &'static str, &'static str)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let record = requests.clone();
        let task = tokio::spawn(async move {
            let mut responses = responses.into_iter();
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut bytes = Vec::new();
                loop {
                    let mut buf = [0; 4096];
                    let n = socket.read(&mut buf).await.unwrap();
                    if n == 0 { break; }
                    bytes.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&bytes);
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let size = head.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length: ")?.parse::<usize>().ok()).unwrap_or(0);
                        if body.len() >= size { break; }
                    }
                }
                record.lock().push(String::from_utf8(bytes).unwrap());
                let (status, headers, body) = responses.next().unwrap_or((500, "", "unexpected call"));
                if status == 0 {
                    tokio::spawn(async move {
                        let _ = socket.read(&mut [0]).await;
                    });
                    continue;
                }
                let reply = format!("HTTP/1.1 {status} Test\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(reply.as_bytes()).await;
            }
        });
        Self { base, requests, task }
    }

    fn client(&self, names: &str) -> Search {
        let client = client_builder().no_proxy().build().unwrap();
        let mut search = Search::configured(client, Some("brave-secret".into()), Some(names));
        for provider in &mut search.providers {
            provider.url = format!("{}/{:?}", self.base, provider.engine);
            provider.gate = Gate::new(1, 0);
        }
        search
    }

    fn paths(&self) -> Vec<String> {
        self.requests.lock().iter().map(|r| {
            r.split_whitespace().nth(1).unwrap().split('?').next().unwrap().to_owned()
        }).collect()
    }
}

#[test]
fn route_is_explicit_and_can_be_restricted_without_accidental_fallback() {
    let order = |key: &str, names| {
        Search::configured(client().unwrap(), Some(key.to_owned()), names)
            .providers.into_iter().map(|p| p.engine).collect::<Vec<_>>()
    };
    assert_eq!(order(" ", None), DEFAULT_ORDER[1..]);
    assert_eq!(order("secret", None), DEFAULT_ORDER);
    assert_eq!(order("", Some("brave")), []);
    assert_eq!(order("", Some("Firecrawl, MWMBL,firecrawl")), [Engine::Firecrawl, Engine::Mwmbl]);
    assert_eq!(order("", Some("mwmbl,typo")), []);
}

#[tokio::test]
async fn rejection_then_limit_then_bad_format_falls_through_once_and_keeps_credentials_private() {
    let server = Mock::start(vec![
        (401, "", "service diagnostic including secret"),
        (429, "Retry-After: 90\r\n", "exhausted limit"),
        (200, "", r#"{"error":"upstream issue","results":[]}"#),
        (200, "", HTML),
        (200, "", HTML),
    ]).await;
    let search = server.client("brave,firecrawl,mwmbl,duckduckgo");
    for query in ["Тест #1 & +", "second"] {
        let found = search.run(query, 5, || true).await.unwrap();
        assert_eq!(found, "1. Rust\nhttps://rust-lang.org/\nA language\n\n");
    }
    assert_eq!(server.paths(), ["/Brave", "/Firecrawl", "/Mwmbl", "/DuckDuckGo", "/DuckDuckGo"]);
    let sent = server.requests.lock();
    assert!(sent[0].contains("brave-secret"));
    assert!(sent.iter().skip(1).all(|s| !s.contains("brave-secret")));
    assert!(sent[1].starts_with("POST /Firecrawl "));
    let data: serde_json::Value = serde_json::from_str(sent[1].split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(data["query"], "Тест #1 & +");
    assert_eq!(data["limit"], 5);
    assert!(sent[2].contains("q=%D0%A2%D0%B5%D1%81%D1%82+%231+%26+%2B"));
}

#[tokio::test]
async fn a_valid_empty_result_stops_the_chain_but_a_broken_payload_does_not() {
    let server = Mock::start(vec![
        (200, "", r#"{"success":true,"data":{"web":[]}}"#),
        (200, "", r#"{"success":true,"data":{}}"#),
        (200, "", ALT),
    ]).await;
    let search = server.client("firecrawl,mwmbl,duckduckgo");
    assert_eq!(search.run("empty", 5, || true).await.unwrap(), "no results");
    assert_eq!(search.run("empty", 12, || true).await.unwrap(), "no results");
    assert_eq!(search.run("bad", 5, || true).await.unwrap(), "1. Docs\nhttps://docs.rs/\nRust packages\n\n");
    assert_eq!(server.paths(), ["/Firecrawl", "/Firecrawl", "/Mwmbl"]);
}

#[tokio::test]
async fn challenge_cools_the_provider_for_queued_calls_without_echoing_the_page() {
    let server = Mock::start(vec![(200, "", "<form id=\"challenge-form\">No results. INTERNAL_TOKEN</form>")]).await;
    let search = server.client("duckduckgo");
    let runs = (0..8).map(|i| {
        let search = &search;
        async move { search.run(&format!("unrelated {i}"), 5, || true).await }
    });
    for result in futures::future::join_all(runs).await {
        let error = result.unwrap_err().to_string();
        assert!(error.contains("bot check") && error.contains("paused"), "{error}");
        assert_eq!(WebFailure::from_tool_error("web", &error), Some(WebFailure::Challenge));
        assert!(!error.contains("INTERNAL_TOKEN") && !error.contains("no results"));
    }
    assert_eq!(server.paths(), ["/DuckDuckGo"]);
}

#[tokio::test]
async fn duplicates_share_a_single_request_and_smaller_counts_reuse_the_result() {
    let server = Mock::start(vec![(200, "", LINKS), (200, "", LINKS), (200, "", LINKS)]).await;
    let search = server.client("firecrawl");
    let jobs = (0..8).map(|_| search.run(" rust book ", 5, || true));
    for result in futures::future::join_all(jobs).await {
        assert!(result.unwrap().contains("2. B"));
    }
    let short = search.run("rust book", 1, || true).await.unwrap();
    assert_eq!(short, "1. A\nhttps://example.org/a\none\n\n");
    assert_eq!(server.paths(), ["/Firecrawl"]);
    let slot = search.cache().slot("rust book").unwrap();
    slot.lock().await.as_mut().unwrap().until = Instant::now();
    search.run("rust book", 5, || true).await.unwrap();
    search.clear();
    search.run("rust book", 5, || true).await.unwrap();
    assert_eq!(server.paths().len(), 3);
}

#[tokio::test]
async fn an_abandoned_or_slow_request_does_not_strand_another_search() {
    let server = Mock::start(vec![(0, "", ""), (0, "", ""), (200, "", ALT)]).await;
    let mut search = server.client("firecrawl,mwmbl");
    let aborted = async {
        tokio::select! {
            _ = search.run("rust", 5, || true) => panic!("server is waiting"),
            _ = async { while server.requests.lock().is_empty() { tokio::task::yield_now().await; } } => {}
        }
    };
    timeout(Duration::from_secs(3), aborted).await.unwrap();
    search.providers[0].timeout = Duration::from_millis(100);
    let found = search.run("rust", 5, || true).await.unwrap();
    assert!(found.contains("Rust packages"));
    assert_eq!(server.paths(), ["/Firecrawl", "/Firecrawl", "/Mwmbl"]);
}

#[tokio::test]
async fn a_redirect_never_receives_the_key_and_the_search_does_not_follow_it() {
    let server = Mock::start(vec![(302, "Location: /untrusted\r\n", ""), (200, "", LINKS)]).await;
    let search = server.client("brave,firecrawl");
    assert!(search.run("rust", 5, || true).await.unwrap().contains("1. A"));
    assert_eq!(server.paths(), ["/Brave", "/Firecrawl"]);
    assert!(!server.requests.lock()[1].contains("brave-secret"));
}

#[tokio::test]
async fn a_disabled_or_invalid_request_never_sends_a_query() {
    let server = Mock::start(vec![(200, "", LINKS)]).await;
    let search = server.client("firecrawl");
    assert!(search.run("   ", 5, || true).await.is_err());
    assert!(search.run(&"a".repeat(2049), 5, || true).await.is_err());
    assert!(search.run("test", 5, || false).await.is_err());
    let invalid = server.client("unknown").run("test", 5, || true).await.unwrap_err();
    assert_eq!(WebFailure::from_tool_error("web", &invalid.to_string()), Some(WebFailure::Settings));
    assert!(server.paths().is_empty());
    search.run("valid", 999, || true).await.unwrap();
    assert!(server.requests.lock()[0].contains("\"limit\":20"));
}

#[test]
fn retry_after_accepts_a_date_or_seconds_and_a_limit_expires() {
    let mut headers = header::HeaderMap::new();
    headers.insert(header::RETRY_AFTER, header::HeaderValue::from_static("120"));
    assert_eq!(retry_after(&headers), Some(Duration::from_secs(120)));
    let date = httpdate::fmt_http_date(SystemTime::now() + Duration::from_secs(120));
    headers.insert(header::RETRY_AFTER, date.parse().unwrap());
    let delay = retry_after(&headers).unwrap();
    assert!((117..=120).contains(&delay.as_secs()));
    assert_eq!(Failure::Http(429).pause(None), Duration::from_secs(300));
    assert_eq!(Failure::Http(429).pause(Some(delay)), delay);
}

#[tokio::test]
async fn rate_limits_are_shared_but_a_cancelled_wait_holds_no_future_slot() {
    let gate = Gate::new(1, 60_000);
    gate.enter().await.unwrap();
    let next = gate.state.lock().next.unwrap();
    {
        let mut pending = std::pin::pin!(gate.enter());
        assert!(futures::poll!(&mut pending).is_pending());
    }
    assert_eq!(gate.state.lock().next, Some(next));
    gate.state.lock().next = Some(Instant::now());
    gate.enter().await.unwrap();
    gate.pause(Failure::Challenge, Duration::from_secs(60));
    assert!(gate.enter().await.is_err());
    gate.state.lock().next = None;
    gate.state.lock().paused = Some((Instant::now(), Failure::Challenge));
    gate.enter().await.unwrap();
    let a = Provider::new(Engine::Mwmbl);
    let b = Provider::new(Engine::Mwmbl);
    assert!(Arc::ptr_eq(&a.gate, &b.gate));
    assert_eq!(a.gate.interval, Duration::from_millis(1050));
}

#[test]
fn results_are_bounded_deduplicated_and_kept_on_their_own_lines() {
    let payload = serde_json::json!({"web":{"results":[
        {"url":"javascript:bad","title":"bad"},
        {"url":"http://127.0.0.1:8080/","title":"private"},
        {"url":"https://user:pw@example.org/","title":"secret"},
        {"url":"https://docs.rs/a#intro","title":"Rust\nDocs","description":"<strong>Fast</strong> &amp; easy"},
        {"url":"https://docs.rs/a#next","title":"duplicate"},
        {"url":"https://example.org/more","title":"…","description":"語".repeat(3000)}
    ]}});
    let results = results::parse(Engine::Brave, &payload.to_string(), 10).unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].title, "Rust Docs");
    assert_eq!(results[0].snippet, "Fast & easy");
    assert!(results[1].snippet.chars().count() <= 541);
    assert_eq!(results::parse(Engine::Mwmbl, r#"{"results":[{"url":"file:///bad"}]}"#, 5), Err(Failure::Invalid));
}

#[test]
fn long_results_only_count_complete_rows_fitting_the_model_budget() {
    let rows: Vec<_> = (0..20).map(|n| serde_json::json!({
        "title": "a".repeat(250),
        "url": format!("https://docs.rs/{n}/{}", "x".repeat(1950)),
        "content": "пример".repeat(200),
    })).collect();
    let body = serde_json::json!({"results": rows}).to_string();
    let found = results::parse(Engine::Mwmbl, &body, 20).unwrap();
    assert_eq!(found.len(), 20);
    let text = results::format(&found, 20);
    let n = results::result_count(&text).unwrap();
    assert!((1..20).contains(&n));
    assert_eq!(text.matches("https://docs.rs/").count(), n);
    assert!(text.ends_with("\n\n") && text.chars().count() <= crate::MAX_OUTPUT_CHARS);
    assert_eq!(results::parse(Engine::Mwmbl, &body, 3).unwrap().len(), 3);
}

#[test]
fn a_recognized_empty_page_is_distinct_from_a_challenge_or_a_rewritten_site() {
    let parse = |html: &str| results::parse(Engine::DuckDuckGo, html, 5);
    assert_eq!(parse("<h1>No results found for <b>abc</b></h1>"), Ok(Vec::new()));
    assert_eq!(parse("<form id='challenge-form'>No results</form>"), Err(Failure::Challenge));
    assert_eq!(parse("<p>Waiting for the search service…</p>"), Err(Failure::Invalid));
    assert_eq!(results::parse(Engine::Firecrawl, r#"{"maxCreditsReached":true,"data":{"web":[]}}"#, 5),
        Err(Failure::Http(429)));
}

#[test]
fn a_long_series_of_queries_keeps_a_bounded_cache_without_evicting_active_searches() {
    let cache = SearchCache::default();
    let held = cache.slot("active").unwrap();
    for n in 0..200 {
        let slot = cache.slot(&format!("test-{n}")).unwrap();
        *slot.try_lock().unwrap() = Some(Entry {
            until: Instant::now() + Duration::from_secs(120), count: 1, found: Vec::new(),
        });
    }
    assert_eq!(cache.entries.lock().len(), MAX_QUERIES);
    assert!(Arc::ptr_eq(&held, &cache.slot("active").unwrap()));
    let waiting: Vec<_> = (1..MAX_QUERIES).map(|n| cache.slot(&format!("pending-{n}")).unwrap()).collect();
    assert!(cache.slot("overflow").is_err());
    drop(waiting);
    assert!(cache.slot("new search").is_ok());
}

#[tokio::test]
async fn shared_tools_only_reuse_an_answer_inside_its_own_session() {
    let server = Mock::start(vec![(200, "", LINKS), (200, "", LINKS), (200, "", LINKS), (200, "", LINKS)]).await;
    let mut search = server.client("firecrawl");
    search.local = None;
    let (a, b) = (SearchCache::default(), SearchCache::default());
    let lookup = || search.run("same question", 5, || true);
    let (left, right) = tokio::join!(a.scope(lookup()), b.scope(lookup()));
    assert!(left.is_ok() && right.is_ok());
    a.scope(lookup()).await.unwrap();
    b.scope(lookup()).await.unwrap();
    assert_eq!(server.paths().len(), 2);
    // A task not belonging to either conversation gets no shared data.
    lookup().await.unwrap();
    lookup().await.unwrap();
    assert_eq!(server.paths().len(), 4);
}

#[tokio::test]
async fn switching_off_web_cancels_the_leader_waiters_and_fallback() {
    use flashagent_core::ToolExec;
    use flashagent_llm::ToolCall;
    for from_settings in [true, false] {
        let server = Mock::start(vec![(0, "", ""), (200, "", LINKS)]).await;
        let root = tempfile::tempdir().unwrap();
        let mut tools = crate::BuiltinTools::new(crate::BuiltinToolsConfig {
            cwd: root.path().to_owned(), ..Default::default()
        }).unwrap();
        tools.search = server.client("firecrawl,mwmbl");
        let call = ToolCall { id: "s".into(), name: "web".into(), args_json: r#"{"action":"search","query":"Rust"}"#.into() };
        let stop = async {
            while server.paths().is_empty() { tokio::task::yield_now().await; }
            if from_settings {
                tools.set_web_enabled(false);
            } else {
                tools.set_disabled_tools(vec!["web".into()]);
            }
        };
        let (first, second, ()) = timeout(Duration::from_secs(3), async {
            tokio::join!(tools.execute(&call), tools.execute(&call), stop)
        }).await.unwrap();
        assert!(first.is_error && second.is_error);
        for result in [first, second] {
            assert_eq!(WebFailure::from_tool_error("web", &result.content), Some(WebFailure::Cancelled));
        }
        assert_eq!(server.paths(), ["/Firecrawl"]);
        assert!(tools.search.cache().entries.lock().is_empty());
        tools.set_web_enabled(true);
        tools.set_disabled_tools(vec![]);
        assert!(!tools.execute(&call).await.is_error);
        assert_eq!(server.paths(), ["/Firecrawl", "/Firecrawl"]);
    }
}

#[tokio::test]
async fn redirects_resolve_relative_page_links_without_fetching_them() {
    let server = Mock::start(vec![
        (302, "Location: /guide/chapter/\r\n", ""),
        (200, "Content-Type: Text/HTML; charset=utf-8\r\n",
            r##"<p><a href="../book?q=a&amp;lang=ru">Book</a> <a href="#part">here</a> <a href="javascript:fake()">ignore</a></p>"##),
    ]).await;
    let page = crate::web::fetch_text(&format!("{}/start", server.base)).await.unwrap();
    assert!(page.contains(&format!("[Book]({}/guide/book?q=a&lang=ru)", server.base)), "{page}");
    assert!(!page.contains("javascript:") && !page.contains("#part"));
    assert_eq!(server.paths(), ["/start", "/guide/chapter/"]);
}

#[tokio::test]
async fn empty_html_challenges_binary_and_rate_limits_do_not_become_page_text() {
    let html = "Content-Type: text/html\r\n";
    let server = Mock::start(vec![
        (200, html, "<html><script>document.write('opaque')</script></html>"),
        (200, html, "<title>Just a moment...</title><script src='/cdn-cgi/challenge-platform/test'></script>"),
        (403, "cf-mitigated: challenge\r\n", "secret challenge"),
        (200, "Content-Type: application/pdf\r\n", "%PDF..."),
        (429, html, "<p>service diagnostics</p>"),
        (200, html, "<article>How do CAPTCHAs and bot checks work?</article>"),
    ]).await;
    for reason in ["no readable text", "bot check", "bot check", "binary response", "429"] {
        let error = crate::web::fetch_text(&server.base).await.unwrap_err().to_string();
        assert!(error.contains(reason) && !error.contains("secret") && !error.contains("diagnostic"), "{error}");
        if reason == "bot check" {
            assert_eq!(WebFailure::from_tool_error("web", &error), Some(WebFailure::Challenge));
        } else if reason == "429" {
            assert_eq!(WebFailure::from_tool_error("web", &error), Some(WebFailure::RateLimit));
        }
    }
    let article = crate::web::fetch_text(&server.base).await.unwrap();
    assert!(article.contains("How do CAPTCHAs"));
    assert_eq!(server.paths().len(), 6);
}

#[tokio::test]
async fn the_agent_recognizes_a_rate_limit_even_when_all_routes_are_paused() {
    let server = Mock::start(vec![(429, "Retry-After: 60\r\n", "private"), (502, "", "upstream")]).await;
    let search = server.client("firecrawl,mwmbl");
    for query in ["topic", "topic", "different"] {
        let error = search.run(query, 5, || true).await.unwrap_err().to_string();
        assert_eq!(WebFailure::from_tool_error("web", &error), Some(WebFailure::RateLimit));
        assert!(!error.contains("private") && !error.contains("upstream"));
    }
    assert_eq!(server.paths(), ["/Firecrawl", "/Mwmbl"]);
}

#[tokio::test]
async fn timeouts_and_challenges_are_distinct_from_zero_matches_for_every_route() {
    let server = Mock::start(vec![
        (200, "cf-mitigated: challenge\r\n", LINKS),
        (502, "", "unsafe response"),
        (202, "", "No results"),
    ]).await;
    let search = server.client("firecrawl,mwmbl,duckduckgo");
    let failure = search.run("topic", 5, || true).await.unwrap_err().to_string();
    assert!(failure.contains("Firecrawl: bot check") && failure.contains("Mwmbl: HTTP 502")
        && failure.contains("DuckDuckGo: bot check") && !failure.contains("unsafe"), "{failure}");
    assert!(search.run("another topic", 5, || true).await.is_err());
    assert_eq!(server.paths().len(), 3);
}

#[tokio::test]
async fn the_builtin_tool_repairs_aliases_and_does_not_send_the_same_query_twice() {
    use flashagent_core::ToolExec;
    use flashagent_llm::ToolCall;
    let server = Mock::start(vec![(200, "", LINKS), (503, "", ""), (200, "", ALT)]).await;
    let root = tempfile::tempdir().unwrap();
    let mut tools = crate::BuiltinTools::new(crate::BuiltinToolsConfig {
        cwd: root.path().to_path_buf(), ..Default::default()
    }).unwrap();
    tools.search = server.client("firecrawl,mwmbl");
    let call = |json: &str| ToolCall { id: "s".into(), name: "web".into(), args_json: json.to_owned() };
    let result = tools.execute(&call(r#"{"action":"lookup","q":"Docs","limit":"2"}"#)).await;
    assert!(!result.is_error, "{}", result.content);
    assert_eq!(crate::web::result_count(&result.content), Some(2));
    assert!(server.requests.lock()[0].contains("\"limit\":2"));
    let query = call(r#"{"action":"search","query":"Docs","count":1}"#);
    let result = tools.execute(&query).await;
    assert_eq!(crate::web::result_count(&result.content), Some(1));
    tools.set_web_enabled(false);
    assert!(tools.execute(&query).await.is_error);
    assert_eq!(server.paths(), ["/Firecrawl"]);
    tools.set_web_enabled(true);
    let second = tools.execute(&query).await;
    assert!(second.content.contains("Rust packages"), "{}", second.content);
    assert_eq!(server.paths(), ["/Firecrawl", "/Firecrawl", "/Mwmbl"]);
}
