//! `web_fetch` (URL as plain text) and `web_search` (Brave API or DuckDuckGo).

use serde_json::Value;

use crate::ToolError;

fn truncate_body(body: &str, max: usize) -> &str {
    if body.len() <= max {
        body
    } else {
        let mut end = max;
        while !body.is_char_boundary(end) {
            end += 1;
        }
        &body[..end]
    }
}

fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let hay = hay.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || n.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - n.len()).find(|&i| hay[i..i + n.len()].eq_ignore_ascii_case(n))
}

fn starts_ci(hay: &str, needle: &str) -> bool {
    hay.as_bytes()
        .get(..needle.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Finds the closing `>` of a tag starting at `s[0] == '<'`, ignoring `>`
/// inside single- or double-quoted attribute values.
fn find_tag_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote: Option<u8> = None;
    for (idx, &b) in bytes.iter().enumerate().skip(1) {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(idx),
            None => {}
        }
    }
    s.find('>')
}

/// Extracts structured readable text from HTML: skips comments, script/style/
/// noscript/svg, preserves newlines, headings, lists, links, and code blocks,
/// and decodes common entities.
pub(crate) fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut in_pre: usize = 0;
    let mut pending_newlines: usize = 0;
    let mut pending_space = false;
    let mut active_link: Option<(String, usize)> = None;

    let flush_ws = |out: &mut String, pending_newlines: &mut usize, pending_space: &mut bool| {
        if out.is_empty() {
            *pending_newlines = 0;
            *pending_space = false;
            return;
        }
        if *pending_newlines > 0 {
            let count = (*pending_newlines).min(2);
            for _ in 0..count {
                out.push('\n');
            }
            *pending_newlines = 0;
            *pending_space = false;
        } else if *pending_space {
            out.push(' ');
            *pending_space = false;
        }
    };

    let mut i = 0;
    while i < html.len() {
        if html.as_bytes()[i] == b'<' {
            let rest = &html[i..];
            if let Some(after_open) = rest.strip_prefix("<!--") {
                match after_open.find("-->") {
                    Some(end) => {
                        i += 4 + end + 3;
                        continue;
                    }
                    None => break,
                }
            }
            let skip_block = if starts_ci(rest, "<script") {
                Some("</script>")
            } else if starts_ci(rest, "<style") {
                Some("</style>")
            } else if starts_ci(rest, "<noscript") {
                Some("</noscript>")
            } else if starts_ci(rest, "<svg") {
                Some("</svg>")
            } else {
                None
            };
            if let Some(close_tag) = skip_block {
                match find_ci(rest, close_tag) {
                    Some(p) => {
                        i += p + close_tag.len();
                        continue;
                    }
                    None => break,
                }
            }
            let Some(end) = find_tag_end(rest) else {
                break;
            };
            let raw_tag = &rest[1..end];
            let trimmed_tag = raw_tag.trim();
            let is_closing = trimmed_tag.starts_with('/');
            let name_src = trimmed_tag.trim_start_matches('/').trim_start();
            let tag_name: String = name_src
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect();

            match tag_name.as_str() {
                "pre" => {
                    if !is_closing {
                        if in_pre == 0 {
                            if !out.is_empty() {
                                if !out.ends_with('\n') {
                                    out.push('\n');
                                }
                                if !out.ends_with("\n\n") {
                                    out.push('\n');
                                }
                            }
                            out.push_str("```\n");
                            pending_newlines = 0;
                            pending_space = false;
                        }
                        in_pre += 1;
                    } else if in_pre > 0 {
                        in_pre -= 1;
                        if in_pre == 0 {
                            if !out.ends_with('\n') {
                                out.push('\n');
                            }
                            out.push_str("```");
                            pending_newlines = 2;
                            pending_space = false;
                        }
                    }
                }
                "code" if in_pre == 0 => {
                    if !is_closing {
                        flush_ws(&mut out, &mut pending_newlines, &mut pending_space);
                        out.push('`');
                    } else {
                        out.push('`');
                    }
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" if in_pre == 0 => {
                    if !is_closing {
                        let level = (tag_name.as_bytes()[1] - b'0') as usize;
                        pending_newlines = pending_newlines.max(2);
                        flush_ws(&mut out, &mut pending_newlines, &mut pending_space);
                        for _ in 0..level {
                            out.push('#');
                        }
                        out.push(' ');
                    } else {
                        pending_newlines = pending_newlines.max(2);
                        pending_space = false;
                    }
                }
                "a" if in_pre == 0 => {
                    if !is_closing {
                        if let Some(raw_href) = attribute(html, i, "href") {
                            let href = decode_entities(raw_href.trim());
                            let usable = href.starts_with("http://")
                                || href.starts_with("https://")
                                || href.starts_with('/');
                            if usable && active_link.is_none() {
                                flush_ws(&mut out, &mut pending_newlines, &mut pending_space);
                                out.push('[');
                                active_link = Some((href, out.len()));
                            }
                        }
                    } else if let Some((href, start)) = active_link.take() {
                        let label = out[start..].trim().to_string();
                        if label.is_empty() {
                            out.truncate(start.saturating_sub(1));
                        } else if label == href {
                            out.remove(start - 1);
                        } else {
                            out.truncate(start);
                            out.push_str(&label);
                            out.push_str("](");
                            out.push_str(&href);
                            out.push(')');
                        }
                    }
                }
                "li" if in_pre == 0 => {
                    if !is_closing {
                        pending_newlines = pending_newlines.max(1);
                        flush_ws(&mut out, &mut pending_newlines, &mut pending_space);
                        out.push_str("- ");
                    } else {
                        pending_newlines = pending_newlines.max(1);
                        pending_space = false;
                    }
                }
                "br" | "hr" if in_pre == 0 => {
                    if !out.is_empty() {
                        pending_newlines = pending_newlines.max(1);
                        pending_space = false;
                    }
                }
                "td" | "th" if in_pre == 0 => {
                    if is_closing && !out.is_empty() && pending_newlines == 0 {
                        pending_space = true;
                    }
                }
                "p" | "div" | "section" | "article" | "header" | "footer" | "main" | "nav"
                | "blockquote" | "tr" | "table" | "ul" | "ol" | "dl" | "dt" | "dd"
                | "figcaption" | "figure" | "aside" | "address" | "details" | "summary"
                    if in_pre == 0 =>
                {
                    pending_newlines = pending_newlines.max(1);
                    pending_space = false;
                }
                _ => {}
            }
            i += end + 1;
        } else {
            let next = html[i..].find('<').map_or(html.len(), |p| i + p);
            let decoded = decode_entities(&html[i..next]);
            if in_pre > 0 {
                out.push_str(&decoded);
            } else {
                for ch in decoded.chars() {
                    if ch.is_whitespace() {
                        if pending_newlines == 0
                            && !out.is_empty()
                            && !out.ends_with(['\n', '[', '`'])
                            && !out.ends_with("# ")
                            && !out.ends_with("- ")
                        {
                            pending_space = true;
                        }
                    } else {
                        flush_ws(&mut out, &mut pending_newlines, &mut pending_space);
                        out.push(ch);
                    }
                }
            }
            i = next;
        }
    }
    if let Some((_, start)) = active_link.take() {
        // Unclosed <a>: drop the synthetic '[' we added.
        if start > 0 && out.as_bytes().get(start - 1) == Some(&b'[') {
            out.remove(start - 1);
        }
    }
    out.trim_end().to_string()
}

/// Named entities common in running text, and any numeric one (`&#39;`,
/// `&#x27;`), which pages use in titles.
fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        // Twelve characters, not bytes: `&amp;привет` must not be cut inside a letter.
        let window = rest.char_indices().nth(12).map_or(rest.len(), |(i, _)| i);
        let Some(semi) = rest[..window].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..semi];
        let decoded = match entity {
            "nbsp" => Some(' '),
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            "hellip" => Some('…'),
            "lsquo" => Some('‘'),
            "rsquo" => Some('’'),
            "ldquo" => Some('“'),
            "rdquo" => Some('”'),
            "middot" => Some('·'),
            "bull" => Some('•'),
            "laquo" => Some('«'),
            "raquo" => Some('»'),
            "copy" => Some('©'),
            "reg" => Some('®'),
            "trade" => Some('™'),
            "deg" => Some('°'),
            "times" => Some('×'),
            "euro" => Some('€'),
            "pound" => Some('£'),
            _ => entity.strip_prefix('#').and_then(|number| match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => number.parse().ok(),
            }).and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

const MAX_REDIRECTS: usize = 5;

/// HTML responses are reduced to plain text.
///
/// A local address (this machine, the LAN, cloud metadata) is fetched only if
/// the URL names it outright, since only then did the permission layer ask the
/// user: host and port both, because `127.0.0.1:8080` and `127.0.0.1:9090`
/// are two different programs. A DNS name resolving locally, an odd IP
/// spelling (`127.1`) or a redirect to a local address is refused. The
/// checked address is the one connected to, and every redirect is checked
/// before it is followed. A redirect that takes the fetch down from https to
/// http is refused too: what was approved was a secure address.
pub async fn fetch_text(url: &str) -> Result<String, ToolError> {
    let approved_local = approved_local(url);
    let mut current =
        reqwest::Url::parse(url).map_err(|e| ToolError::Other(format!("fetch: bad URL {url}: {e}")))?;
    // The scheme the fetch started with. A redirect that takes it down to
    // plain http is refused: the owner approved a secure address.
    let mut scheme = current.scheme().to_string();
    let mut redirects = 0usize;
    loop {
        let (client, _pin) = checked_client(&current, approved_local.as_ref()).await?;
        let resp = client.get(current.clone()).send().await.map_err(|e| ToolError::Other(format!("fetch: {e}")))?;
        if resp.status().is_redirection() {
            let location = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| ToolError::Other(format!("fetch: HTTP {} without a location", resp.status())))?;
            let next = current.join(location).map_err(|e| ToolError::Other(format!("fetch: bad redirect {location}: {e}")))?;
            // A redirect that takes the fetch down from https to http is
            // refused: what was approved was a secure address.
            if downgrades(&scheme, &next) {
                return Err(ToolError::Other(format!(
                    "fetch: refusing to follow a redirect from https to http ({next})"
                )));
            }
            redirects += 1;
            if redirects > MAX_REDIRECTS {
                return Err(ToolError::Other(format!("fetch: more than {MAX_REDIRECTS} redirects")));
            }
            scheme = next.scheme().to_string();
            current = next;
            continue;
        }
        return read_fetched(resp).await;
    }
}

/// One request to the same checked address a fetch uses. Redirects are not
/// followed: a POST that turns into a GET is not the request the model asked
/// for, and a redirect is a new address that has not been approved.
pub async fn request_text(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&str>,
) -> Result<String, ToolError> {
    let method = reqwest::Method::from_bytes(method.trim().to_ascii_uppercase().as_bytes())
        .map_err(|e| ToolError::Other(format!("web request: bad method {method}: {e}")))?;
    if headers.len() > 32 {
        return Err(ToolError::Other("web request: at most 32 headers".into()));
    }
    if body.is_some_and(|b| b.len() > 1024 * 1024) {
        return Err(ToolError::Other("web request: the body is larger than 1 MiB".into()));
    }
    let approved_local = approved_local(url);
    let current =
        reqwest::Url::parse(url).map_err(|e| ToolError::Other(format!("web request: bad URL {url}: {e}")))?;
    let (client, _pin) = checked_client(&current, approved_local.as_ref()).await?;
    let mut request = client.request(method, current.clone());
    for (name, value) in headers {
        request = request.header(name.as_str(), value.as_str());
    }
    if let Some(body) = body {
        request = request.body(body.to_string());
    }
    let resp = request
        .send()
        .await
        .map_err(|e| ToolError::Other(format!("web request: {e}")))?;
    if resp.status().is_redirection() {
        let location = resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("(no location)");
        return Err(ToolError::Other(format!(
            "web request: HTTP {} redirects to {location}; redirects are not followed, call again with the final URL",
            resp.status()
        )));
    }
    read_fetched(resp).await
}

struct GuardedResolver {
    pinned: parking_lot::Mutex<Vec<(u64, String, Vec<std::net::SocketAddr>)>>,
    next_token: std::sync::atomic::AtomicU64,
}

impl GuardedResolver {
    fn new() -> Self {
        Self {
            pinned: parking_lot::Mutex::new(Vec::new()),
            next_token: std::sync::atomic::AtomicU64::new(1),
        }
    }

    fn pin(self: &std::sync::Arc<Self>, host: &str, addrs: Vec<std::net::SocketAddr>) -> PinGuard {
        let token = self.next_token.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.pinned.lock().push((token, host.to_ascii_lowercase(), addrs));
        PinGuard { resolver: self.clone(), token }
    }
}

struct PinGuard {
    resolver: std::sync::Arc<GuardedResolver>,
    token: u64,
}

impl Drop for PinGuard {
    fn drop(&mut self) {
        self.resolver.pinned.lock().retain(|(t, _, _)| *t != self.token);
    }
}

impl reqwest::dns::Resolve for GuardedResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_ascii_lowercase();
        let found = self
            .pinned
            .lock()
            .iter()
            .rev()
            .find(|(_, h, _)| *h == host)
            .map(|(_, _, addrs)| addrs.clone());
        Box::pin(async move {
            match found {
                Some(addrs) => Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs),
                None => Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("unverified host: {host}"),
                )) as Box<dyn std::error::Error + Send + Sync>),
            }
        })
    }
}

struct SharedGuarded {
    client: reqwest::Client,
    resolver: std::sync::Arc<GuardedResolver>,
}

/// Shared HTTP client for guarded fetches/requests so rustls root stores and
/// connection pools are initialized once instead of per request/redirect hop.
fn shared_guarded() -> Result<&'static SharedGuarded, ToolError> {
    static SHARED: std::sync::OnceLock<Result<SharedGuarded, String>> = std::sync::OnceLock::new();
    match SHARED.get_or_init(|| {
        let resolver = std::sync::Arc::new(GuardedResolver::new());
        let client = guarded_client_builder(reqwest::Client::builder())
            .dns_resolver(resolver.clone())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(SharedGuarded { client, resolver })
    }) {
        Ok(s) => Ok(s),
        Err(e) => Err(ToolError::Other(format!("fetch: {e}"))),
    }
}

/// Validates the target against the local-address policy, pins its resolved IP
/// on the shared guarded client's resolver (preventing DNS rebinding), and
/// returns the shared client with an RAII pin guard.
async fn checked_client(
    current: &reqwest::Url,
    approved_local: Option<&ApprovedLocal>,
) -> Result<(&'static reqwest::Client, Option<PinGuard>), ToolError> {
    if !matches!(current.scheme(), "http" | "https") {
        return Err(ToolError::Other(format!(
            "only http and https URLs can be fetched, not {}",
            current.scheme()
        )));
    }
    let host = current.host_str().ok_or_else(|| ToolError::Other(format!("{current} has no host")))?.to_string();
    let bare = host.trim_start_matches('[').trim_end_matches(']').to_string();
    let port = current.port_or_known_default().unwrap_or(80);
    let literal = bare.parse::<std::net::IpAddr>().ok();
    let addrs: Vec<std::net::SocketAddr> = match literal {
        Some(ip) => vec![std::net::SocketAddr::new(ip, port)],
        None => tokio::net::lookup_host((bare.as_str(), port))
            .await
            .map_err(|e| ToolError::Other(format!("cannot resolve {bare}: {e}")))?
            .collect(),
    };
    let Some(first) = addrs.first().copied() else {
        return Err(ToolError::Other(format!("{bare} has no address")));
    };
    let same_approved_local =
        approved_local.is_some_and(|approved| approved.host == bare && approved.port == port);
    if !same_approved_local && addrs.iter().any(|a| flashagent_core::is_local_ip(a.ip())) {
        return Err(ToolError::Other(format!(
            "{host} leads to a local address ({}); a local address is fetched only when the URL names it, so it can be approved",
            first.ip()
        )));
    }
    let shared = shared_guarded()?;
    let pin = if literal.is_none() {
        Some(shared.resolver.pin(&bare, vec![first]))
    } else {
        None
    };
    Ok((&shared.client, pin))
}

fn guarded_client_builder(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    builder
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        // A system proxy resolves the URL itself and bypasses the checked IP.
        .no_proxy()
}

/// The local address the permission layer approved: the host and the port.
///
/// The port is part of it: `http://127.0.0.1:8080` is the program on port
/// 8080, and `http://127.0.0.1:9090` is another one.
struct ApprovedLocal {
    host: String,
    port: u16,
}

/// The local address the URL named outright, if it named one.
fn approved_local(url: &str) -> Option<ApprovedLocal> {
    let host = flashagent_core::url_host(url).filter(|host| flashagent_core::is_local_host(host))?;
    let parsed = reqwest::Url::parse(url).ok()?;
    let port = parsed.port_or_known_default().unwrap_or(80);
    Some(ApprovedLocal { host, port })
}

/// Whether a redirect takes the fetch down from a secure address to a plain
/// one. What was approved was a secure address, so it is not followed.
fn downgrades(scheme: &str, next: &reqwest::Url) -> bool {
    scheme == "https" && next.scheme() == "http"
}

/// The text is cut to 32,000 characters anyway; a multi-gigabyte file must
/// not be held in memory whole first.
const MAX_FETCH_BYTES: usize = 2 * 1024 * 1024;

fn append_body(bytes: &mut Vec<u8>, chunk: &[u8]) -> bool {
    let keep = chunk.len().min(MAX_FETCH_BYTES.saturating_sub(bytes.len()));
    bytes.extend_from_slice(&chunk[..keep]);
    keep < chunk.len() || bytes.len() >= MAX_FETCH_BYTES
}

async fn read_body_capped(resp: &mut reqwest::Response, label: &str) -> Result<(String, bool), ToolError> {
    let mut bytes = Vec::new();
    let mut truncated = false;
    while let Some(chunk) = resp.chunk().await.map_err(|e| ToolError::Other(format!("{label}: {e}")))? {
        if append_body(&mut bytes, &chunk) {
            truncated = true;
            break;
        }
    }
    Ok((String::from_utf8_lossy(&bytes).into_owned(), truncated))
}

async fn read_fetched(mut resp: reqwest::Response) -> Result<String, ToolError> {
    let status = resp.status();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let (body, truncated) = read_body_capped(&mut resp, "read body").await?;
    if !status.is_success() {
        let note = if truncated { " [body truncated]" } else { "" };
        return Err(ToolError::Other(format!("HTTP {status}: {}{note}", truncate_body(&body, 500))));
    }
    let is_html = content_type.contains("html")
        || (content_type.is_empty() && body.trim_start().starts_with('<'));
    let mut text = if is_html { html_to_text(&body) } else { body };
    if truncated {
        text.push_str(&format!("\n...[truncated body at {MAX_FETCH_BYTES} bytes]"));
    }
    Ok(text)
}

pub async fn search(
    http: &reqwest::Client,
    api_key: &str,
    query: &str,
    count: u32,
) -> Result<String, ToolError> {
    let count_str = count.to_string();
    let mut resp = http
        .get("https://api.search.brave.com/res/v1/web/search")
        .header("X-Subscription-Token", api_key)
        .query(&[("q", query), ("count", count_str.as_str())])
        .send()
        .await
        .map_err(|e| ToolError::Other(format!("search: {e}")))?;
    let status = resp.status();
    let (body, truncated) = read_body_capped(&mut resp, "read body").await?;
    if !status.is_success() {
        let note = if truncated { " [body truncated]" } else { "" };
        return Err(ToolError::Other(format!("HTTP {status}: {}{note}", truncate_body(&body, 500))));
    }
    if truncated {
        return Err(ToolError::Other(format!(
            "bad search response: response body exceeded {MAX_FETCH_BYTES} bytes"
        )));
    }
    let json: Value = serde_json::from_str(&body)
        .map_err(|e| ToolError::Other(format!("bad search response: {e}")))?;
    let Some(results) = json.pointer("/web/results").and_then(Value::as_array) else {
        return Ok("no results".into());
    };
    let mut out = String::new();
    for (i, r) in results.iter().enumerate() {
        let title = r.get("title").and_then(Value::as_str).unwrap_or("(no title)");
        let url = r.get("url").and_then(Value::as_str).unwrap_or("");
        let desc = r.get("description").and_then(Value::as_str).unwrap_or("");
        out.push_str(&format!("{}. {title}\n{url}\n{desc}\n\n", i + 1));
    }
    if out.is_empty() {
        // An empty list is an answer: without this the tool returned a blank
        // string, which reads as a broken tool rather than as no matches.
        return Ok("no results".into());
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

/// The full page (`html.duckduckgo.com`) and the lite one differ in markup and
/// change it from time to time; these class names are what both have kept.
const LINK_CLASSES: [&str; 2] = ["result__a", "result-link"];
const SNIPPET_CLASSES: [&str; 2] = ["result__snippet", "result-snippet"];

/// Anchored on the class names, not the page structure: each result is a link,
/// and the first snippet after it belongs to it.
pub fn parse_duckduckgo_html(html: &str, limit: usize) -> Vec<SearchResult> {
    // ASCII only: offsets found in it slice `html`, and a full lowercase
    // changes the length of letters such as `İ`.
    let lower = html.to_ascii_lowercase();
    let mut marks: Vec<(usize, bool)> = tags_with_class(&lower, &LINK_CLASSES)
        .into_iter()
        .map(|at| (at, true))
        .chain(tags_with_class(&lower, &SNIPPET_CLASSES).into_iter().map(|at| (at, false)))
        .collect();
    marks.sort_unstable();
    marks.dedup();

    let mut results: Vec<SearchResult> = Vec::new();
    for (tag, is_link) in marks {
        if is_link {
            let Some(href) = attribute(html, tag, "href") else { continue };
            let Some(url) = result_url(&href) else { continue };
            let mut title = inner_text(html, tag);
            if title.is_empty() {
                title = "(no title)".to_string();
            }
            results.push(SearchResult { title, url, snippet: String::new() });
        } else if let Some(last) = results.last_mut() {
            if last.snippet.is_empty() {
                last.snippet = inner_text(html, tag);
            }
        }
    }
    results.truncate(limit);
    results
}

/// The class must be a whole name in the attribute, not a prefix of a longer one.
fn tags_with_class(lower: &str, classes: &[&str; 2]) -> Vec<usize> {
    let mut out = Vec::new();
    for class in classes {
        let mut from = 0;
        while let Some(found) = lower[from..].find(class) {
            let at = from + found;
            from = at + class.len();
            let part_of_a_longer_name = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
            if lower[..at].ends_with(part_of_a_longer_name) || lower[from..].starts_with(part_of_a_longer_name) {
                continue;
            }
            if let Some(tag) = lower[..at].rfind('<') {
                out.push(tag);
            }
        }
    }
    out
}

fn tag_text(html: &str, tag: usize) -> Option<&str> {
    let rest = html.get(tag..)?;
    let end = rest.find('>')?;
    Some(&rest[..end])
}

/// Either kind of quotes. Entities are left as written.
fn attribute(html: &str, tag: usize, name: &str) -> Option<String> {
    let text = tag_text(html, tag)?;
    // ASCII only, as in parse_duckduckgo_html: offsets in `lower` slice `text`.
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let before_is_space = lower[..at].ends_with(char::is_whitespace);
        let rest = lower[from..].trim_start();
        if !before_is_space || !rest.starts_with('=') {
            continue;
        }
        let value = text[from..].trim_start().strip_prefix('=')?.trim_start();
        let quote = value.chars().next()?;
        return match quote {
            '"' | '\'' => value[1..].split(quote).next().map(str::to_string),
            _ => value.split_whitespace().next().map(str::to_string),
        };
    }
    None
}

fn inner_text(html: &str, tag: usize) -> String {
    let Some(text) = tag_text(html, tag) else { return String::new() };
    let name: String = text
        .trim_start_matches('<')
        .chars()
        .take_while(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase();
    let body_at = tag + text.len() + 1;
    let Some(body) = html.get(body_at..) else { return String::new() };
    let end = find_ci(body, &format!("</{name}")).unwrap_or(body.len());
    html_to_text(&body[..end])
}

/// DuckDuckGo wraps the target in its own redirect (`/l/?uddg=...`); its ads
/// and own pages are not results.
fn result_url(href: &str) -> Option<String> {
    let href = href.replace("&amp;", "&");
    if let Some(target) = href.split("uddg=").nth(1) {
        let encoded = target.split('&').next().unwrap_or(target);
        let url = urlencoding_decode(encoded);
        return url.starts_with("http").then_some(url);
    }
    let bare = href.trim_start_matches("https:").trim_start_matches("http:");
    // `//host` is the absolute link itself; a single `/` is one of DuckDuckGo's pages.
    if bare.starts_with("//duckduckgo.com") || bare.starts_with("//ad.") || (bare.starts_with('/') && !bare.starts_with("//")) {
        return None;
    }
    href.starts_with("http").then_some(href)
}

fn urlencoding_decode(input: &str) -> String {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Tried in order; the lite page is the fallback when the first returns
/// something that is not a results page.
const FREE_ENDPOINTS: [&str; 2] =
    ["https://html.duckduckgo.com/html/", "https://lite.duckduckgo.com/lite/"];

/// The gap between two free searches. The wall is not about speed — a single
/// query after minutes of silence is challenged too — but a request every
/// second is what the free endpoint asks people not to do.
const FREE_SEARCH_INTERVAL: std::time::Duration = std::time::Duration::from_millis(1_200);
static FREE_SEARCH_GATE: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// How long a request has to wait so that two free searches never leave at
/// once. The caller keeps the slot it reserved, so parallel searches queue up
/// instead of all waiting out the same interval.
pub(crate) fn search_wait(last: Option<std::time::Instant>, now: std::time::Instant) -> std::time::Duration {
    last.map(|at| (at + FREE_SEARCH_INTERVAL).saturating_duration_since(now))
        .unwrap_or_default()
}

async fn wait_for_the_search_window() {
    let wait = {
        let mut gate = FREE_SEARCH_GATE.lock().unwrap_or_else(|p| p.into_inner());
        let now = std::time::Instant::now();
        let wait = search_wait(*gate, now);
        *gate = Some(now + wait);
        wait
    };
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
}

/// No API key. A query that matches nothing says so. A page that is not a
/// results page (rate limit, bot check, redesign) is an error, not an empty
/// answer: the model can act on the first, not the second.
///
/// The wait between requests is what makes the retry real, and a challenge is
/// retried once after it.
pub async fn search_free(http: &reqwest::Client, query: &str, count: u32) -> Result<String, ToolError> {
    let mut trouble = String::new();
    // The token first: without it the html endpoint answers every request with
    // the bot wall, which is what made search fail however slowly it was asked.
    wait_for_the_search_window().await;
    let vqd = vqd_token(http, query).await;
    for endpoint in FREE_ENDPOINTS {
        // Two passes on the same endpoint: the second one is the retry the
        // challenge page asks for, now that the wait above has happened.
        for _attempt in 0..2 {
            wait_for_the_search_window().await;
            let body = match fetch_results_page(http, endpoint, query, vqd.as_deref()).await {
                Ok(body) => body,
                Err(e) => {
                    // A network error is not a rate limit: the other endpoint
                    // may answer, so do not spend the retry on this one.
                    trouble = e.to_string();
                    break;
                }
            };
            let results = parse_duckduckgo_html(&body, count as usize);
            if !results.is_empty() {
                let mut out = String::new();
                for (i, r) in results.iter().enumerate() {
                    out.push_str(&format!("{}. {}\n{}\n{}\n\n", i + 1, r.title, r.url, r.snippet));
                }
                return Ok(out);
            }
            if says_there_is_nothing(&body) {
                return Ok("no results".into());
            }
            trouble = describe_unusable_page(&body);
            // The common case is a bot check, and it clears after a pause: one
            // more try on this endpoint is what the message always claimed.
        }
    }
    Err(ToolError::Other(format!(
        "search: DuckDuckGo did not return results ({trouble}). The free endpoint puts a bot wall \
         in front of some networks; set BRAVE_API_KEY in the environment to search with a key instead."
    )))
}

async fn fetch_results_page(http: &reqwest::Client, endpoint: &str, query: &str, vqd: Option<&str>) -> Result<String, ToolError> {
    let request = match vqd {
        // The html endpoint answers a bare GET with a 202 and a bot wall; the
        // same query as a POST with the token from the search page is served.
        Some(token) => http.post(endpoint).form(&[("q", query), ("vqd", token)]),
        None => http.get(endpoint).query(&[("q", query)]),
    };
    let mut resp = request
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0")
        .header("Accept", "text/html,application/xhtml+xml")
        .header("Accept-Language", "en-US,en;q=0.9")
        .send()
        .await
        .map_err(|e| ToolError::Other(format!("search: {e}")))?;
    let status = resp.status();
    let (body, _) = read_body_capped(&mut resp, "read search body").await?;
    if !status.is_success() {
        return Err(ToolError::Other(format!("HTTP {status}: {}", truncate_body(&body, 500))));
    }
    Ok(body)
}

/// The token DuckDuckGo puts in its search page for the next request. Without
/// it the html endpoint only ever answers the bot wall, which is why a search
/// failed no matter how slowly it was asked.
pub(crate) fn find_vqd(html: &str) -> Option<String> {
    for marker in ["vqd=\"", "vqd=", "vqd':"] {
        if let Some(at) = html.find(marker) {
            let rest = &html[at + marker.len()..];
            let token: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '-')
                .collect();
            if token.len() >= 5 {
                return Some(token);
            }
        }
    }
    None
}

async fn vqd_token(http: &reqwest::Client, query: &str) -> Option<String> {
    let mut resp = http
        .get("https://duckduckgo.com/")
        .query(&[("q", query), ("ia", "web")])
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let (body, _) = read_body_capped(&mut resp, "read vqd").await.ok()?;
    find_vqd(&body)
}

fn says_there_is_nothing(body: &str) -> bool {
    let text = html_to_text(body).to_lowercase();
    text.contains("no results") || text.contains("not match any documents")
}

/// Usually a bot check; otherwise markup the parser does not expect.
fn describe_unusable_page(body: &str) -> String {
    let text = html_to_text(body).to_lowercase();
    // The wordings DuckDuckGo's own pages use, checked against the pages it
    // sends: a challenge page is the common case, and calling it "a page with
    // no results" hides the one fact the person can act on (try again, or set
    // BRAVE_API_KEY).
    let bot_check = [
        "anomaly",
        "unusual traffic",
        "are you a robot",
        "bots use duckduckgo too",
        "complete the following challenge",
        "confirm this search was made by a human",
    ]
    .iter()
    .any(|needle| text.contains(needle));
    if bot_check {
        "it asked for a bot check instead".to_string()
    } else {
        format!("the page it sent holds no results ({} characters)", body.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_token_is_read_in_the_shapes_duckduckgo_writes_it() {
        // Seen from a real page: a quote around the token. The bare form and
        // the script-object form are the same value in other builds.
        assert_eq!(find_vqd(r#"<input vqd="4-1431730018501639665165126700113421" name="vqd">"#).as_deref(), Some("4-1431730018501639665165126700113421"));
        assert_eq!(find_vqd("href=\"/html/?q=x&vqd=4-55555&ia=web\"").as_deref(), Some("4-55555"));
        assert_eq!(find_vqd("no token here"), None);
        assert_eq!(find_vqd("vqd="), None, "an empty token is not a token");
    }

    #[test]
    fn two_searches_leave_at_least_one_gap_apart() {
        // The bug this pins: ten searches in a row left as one burst, so
        // DuckDuckGo challenged everything after the first.
        let now = std::time::Instant::now();
        assert!(search_wait(None, now).is_zero(), "the first search waits for nothing");
        let just_now = now - std::time::Duration::from_millis(200);
        assert_eq!(search_wait(Some(just_now), now), std::time::Duration::from_millis(1_000));
        let long_ago = now - std::time::Duration::from_secs(5);
        assert!(search_wait(Some(long_ago), now).is_zero(), "an idle search need not wait");
    }

    #[tokio::test]
    async fn the_guarded_client_bypasses_an_implicit_proxy_and_uses_the_pinned_ip() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // A reqwest proxy has a private custom matcher; a closure models the
        // system proxy without changing process-wide environment in parallel tests.
        let proxy = reqwest::Proxy::custom(|_: &reqwest::Url| Some("http://127.0.0.1:9"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = socket.read(&mut request).await;
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\npinned").await.unwrap();
        });
        let client = guarded_client_builder(reqwest::Client::builder().proxy(proxy)).resolve("pinned.invalid", address).build().unwrap();
        let result = client.get(format!("http://pinned.invalid:{}/", address.port())).send().await;
        if result.is_err() {
            server.abort();
        }
        let body = result.expect("a proxy must not replace the checked endpoint").text().await.unwrap();
        server.await.unwrap();
        assert_eq!(body, "pinned");
        assert!(!format!("{:?}", guarded_client_builder(reqwest::Client::builder()).build().unwrap()).contains("proxies:"), "guarded fetch inherited system proxies");
    }

    #[test]
    fn a_body_chunk_is_cut_before_extending_the_buffer() {
        let mut bytes = vec![b'a'; MAX_FETCH_BYTES - 3];
        assert!(append_body(&mut bytes, b"0123456789"));
        assert_eq!(bytes.len(), MAX_FETCH_BYTES);
        assert!(bytes.ends_with(b"012"));
    }

    #[tokio::test]
    async fn only_http_is_fetched() {
        let err = fetch_text("file:///etc/passwd").await.unwrap_err().to_string();
        assert!(err.contains("only http and https"), "{err}");
    }

    #[tokio::test]
    async fn a_local_address_the_url_does_not_name_outright_is_refused() {
        // Both are 127.0.0.1 once parsed, but neither looks local as written, so the
        // permission layer never asked.
        for url in ["http://127.1:9/", "http://0x7f.0.0.1:9/"] {
            let err = fetch_text(url).await.unwrap_err().to_string();
            assert!(err.contains("local address"), "{url}: {err}");
        }
    }

    #[tokio::test]
    async fn a_local_address_named_outright_is_left_to_the_permission_layer() {
        // Nothing listens on port 9: the error is the connection's, not the guard's.
        let err = fetch_text("http://127.0.0.1:9/").await.unwrap_err().to_string();
        assert!(!err.contains("leads to a local address"), "{err}");
    }

    #[tokio::test]
    async fn redirects_are_followed_one_checked_hop_at_a_time() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap();
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let reply = if request.starts_with("GET /start") {
                    "HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello".to_string()
                };
                sock.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let body = fetch_text(&format!("http://127.0.0.1:{port}/start")).await.unwrap();
        assert_eq!(body, "hello");
    }

    #[tokio::test]
    async fn approval_for_one_local_host_does_not_cover_a_redirect_to_another() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            sock.write_all(
                b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.2:9/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        });

        let err = fetch_text(&format!("http://127.0.0.1:{port}/start")).await.unwrap_err().to_string();
        assert!(err.contains("local address"), "got: {err}");
    }

    /// The port is part of what was approved: the same host on another port is
    /// another program, and it was not approved.
    #[tokio::test]
    async fn approval_for_one_local_port_does_not_cover_another() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        // Another local port, with nothing listening on it.
        let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let other_port = other.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            sock.write_all(
                format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{other_port}/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .unwrap();
        });

        let err = fetch_text(&format!("http://127.0.0.1:{port}/start")).await.unwrap_err().to_string();
        assert!(err.contains("local address"), "the other port was fetched unapproved: {err}");
    }

    /// The redirect count is the number of redirects that are followed: five
    /// of them, and the sixth one is refused.
    #[tokio::test]
    async fn a_redirect_loop_is_stopped_at_the_declared_number() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = requests.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                sock.write_all(
                    b"HTTP/1.1 302 Found\r\nLocation: /again\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
            }
        });

        let err = fetch_text(&format!("http://127.0.0.1:{port}/start")).await.unwrap_err().to_string();
        assert!(err.contains("more than 5 redirects"), "{err}");
        assert_eq!(requests.load(std::sync::atomic::Ordering::Relaxed), 6, "the number of requests must match the limit");
    }

    /// A redirect that takes the fetch down from https to http is refused; one
    /// that goes the other way is not.
    #[test]
    fn a_scheme_is_never_lowered_by_a_redirect() {
        let https = reqwest::Url::parse("https://example.com/a").unwrap();
        let http = reqwest::Url::parse("http://example.com/a").unwrap();
        assert!(downgrades("https", &http));
        assert!(!downgrades("https", &https));
        assert!(!downgrades("http", &http));
        assert!(!downgrades("http", &https), "http to https is an upgrade, not a downgrade");
    }

    #[tokio::test]
    async fn a_redirect_that_goes_to_https_is_not_a_downgrade() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            sock.write_all(
                b"HTTP/1.1 302 Found\r\nLocation: https://example.com/secure\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        });

        let err = fetch_text(&format!("http://127.0.0.1:{port}/start")).await.unwrap_err().to_string();
        assert!(!err.contains("refusing to follow a redirect"), "{err}");
    }

    #[test]
    fn html_to_text_extracts_visible_text() {
        let html = r#"<html><head><style>.x{color:red}</style></head><body><h1>Heading</h1><p>Hello &amp; goodbye</p><script>evil()</script></body></html>"#;
        let text = html_to_text(html);
        assert!(text.contains("Heading"), "got: {text}");
        assert!(text.contains("Hello & goodbye"));
        assert!(!text.contains("evil"));
        assert!(!text.contains("color:red"));
    }

    #[test]
    fn html_to_text_ignores_script_and_style_tags_case_insensitively() {
        let html = "<STYLE>.secret { display: block }</STYLE><p>Visible</p><SCRIPT>alert('secret')</SCRIPT>";
        let text = html_to_text(html);
        assert_eq!(text, "Visible");
    }

    #[test]
    fn truncate_body_is_char_safe() {
        let s = "✨hello".repeat(100);
        assert!(truncate_body(&s, 7).is_char_boundary(0));
    }

    /// As `html.duckduckgo.com` writes it: extra class names, and the link is
    /// DuckDuckGo's redirect.
    const FULL_PAGE: &str = r##"
    <div class="result results_links results_links_deep web-result ">
      <div class="links_main links_deep result__body">
        <h2 class="result__title">
          <a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust%2Dlang.org%2F&amp;rut=13d8">Rust Programming Language</a>
        </h2>
        <div class="result__extras"><a class="result__url" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust%2Dlang.org%2F&amp;rut=13d8">rust-lang.org</a></div>
        <a class="result__snippet" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust%2Dlang.org%2F&amp;rut=13d8"><b>Rust</b> is fast and it&#x27;s reliable.</a>
      </div>
    </div>
    "##;

    /// As `lite.duckduckgo.com` writes it: a table, single quotes, the snippet in
    /// a later row.
    const LITE_PAGE: &str = r##"
    <table>
      <tr><td class='result-snippet'>Not this one, it belongs to nothing.</td></tr>
      <tr><td>
        <a rel="nofollow" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust%2Dlang.org%2F&amp;rut=13d8" class='result-link'>Rust Programming Language</a>
      </td></tr>
      <tr><td class='result-snippet'><b>Rust</b> is fast and it&#x27;s reliable.</td></tr>
    </table>
    "##;

    #[test]
    fn a_result_is_read_from_the_page_duckduckgo_actually_serves() {
        for (name, page) in [("full", FULL_PAGE), ("lite", LITE_PAGE)] {
            let results = parse_duckduckgo_html(page, 5);
            assert_eq!(results.len(), 1, "{name}: {results:?}");
            assert_eq!(results[0].title, "Rust Programming Language", "{name}");
            assert_eq!(results[0].url, "https://rust-lang.org/", "{name}");
            assert_eq!(results[0].snippet, "Rust is fast and it's reliable.", "{name}");
        }
    }

    #[test]
    fn a_snippet_belongs_to_the_link_above_it() {
        let two = format!("{FULL_PAGE}{FULL_PAGE}");
        let results = parse_duckduckgo_html(&two, 5);
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|r| r.snippet == "Rust is fast and it's reliable."), "{results:?}");
        assert_eq!(parse_duckduckgo_html(&two, 1).len(), 1, "the limit is kept");
    }

    #[test]
    fn duckduckgos_own_links_and_ads_are_not_results() {
        let page = r##"
        <a class="result__a" href="//duckduckgo.com/y.js?ad_provider=bing">An advert</a>
        <a class="result__a" href="/settings">Settings</a>
        <a class="result__a-different" href="https://example.com/">Not a result link at all</a>
        "##;
        assert_eq!(parse_duckduckgo_html(page, 5), Vec::new());
    }

    #[test]
    fn a_page_without_results_is_told_apart_from_one_that_found_nothing() {
        assert!(says_there_is_nothing("<div>No results.</div>"));
        assert!(!says_there_is_nothing("<div>Our servers are busy</div>"));
        assert!(describe_unusable_page("<p>If this error persists, please let us know: this error was reported as an anomaly.</p>")
            .contains("bot check"));
        // The page DuckDuckGo sent on 2026-10-24, word for word in its parts
        // that matter: a challenge is a challenge, not a page with no results.
        assert!(describe_unusable_page(
            "<p>Unfortunately, bots use DuckDuckGo too. Please complete the following challenge \
             to confirm this search was made by a human. Select all squares containing a duck:</p>"
        )
        .contains("bot check"));
        assert!(describe_unusable_page("<p>Something new</p>").contains("no results"));
    }

    #[test]
    fn entities_become_the_characters_they_stand_for() {
        assert_eq!(html_to_text("<p>a &amp; b &#39;c&#39; &#x27;d&#x27; &mdash; e&nbsp;f</p>"), "a & b 'c' 'd' — e f");
        assert_eq!(html_to_text("<p>Fish &amp chips &#zz; R&D</p>"), "Fish &amp chips &#zz; R&D");
    }

    #[test]
    fn text_around_an_ampersand_in_any_script_decodes_without_a_panic() {
        assert_eq!(html_to_text("<p>Q&привет мир</p>"), "Q&привет мир");
        assert_eq!(html_to_text("<p>&laquo;Ёлка&raquo; 東京&amp;大阪</p>"), "«Ёлка» 東京&大阪");
        let page = r#"<a class="result__a" href="https://example.com/">Q&amp;привет мир</a>"#;
        assert_eq!(parse_duckduckgo_html(page, 5)[0].title, "Q&привет мир");
    }

    #[test]
    fn an_attribute_after_one_with_letters_that_change_length_is_still_read() {
        // Lowercased, `İ` takes three bytes instead of two: every offset after it
        // pointed one byte too far into the tag, and the link was lost.
        let page = r#"<a title="İİ İstanbul" class="result__a" href="https://example.com/">Title</a><a class="result__snippet">The snippet</a>"#;
        let results = parse_duckduckgo_html(page, 5);
        assert_eq!(results.len(), 1, "{results:?}");
        assert_eq!(results[0].url, "https://example.com/");
        assert_eq!(attribute(r#"<a data-x="ǅİ" HREF='/l/?uddg=x'>"#, 0, "href").as_deref(), Some("/l/?uddg=x"));
    }

    #[test]
    fn html_to_text_preserves_structure_links_code_and_skips_comments() {
        let html = r#"<html><body><!-- secret comment --><h1>Title</h1><p>First para with <a href="https://example.com">Docs</a> and <code>foo()</code>.</p><p>Second para</p><pre>fn main() {
    println!("hi");
}</pre></body></html>"#;
        let text = html_to_text(html);
        assert!(!text.contains("secret comment"), "{text}");
        assert!(text.contains("# Title\n"), "{text}");
        assert!(text.contains("[Docs](https://example.com)"), "{text}");
        assert!(text.contains("`foo()`"), "{text}");
        assert!(text.contains("First para") && text.contains("\nSecond para"), "{text}");
        assert!(text.contains("```\nfn main() {\n    println!(\"hi\");\n}\n```"), "{text}");
    }

    #[test]
    fn urlencoding_decode_decodes_plus_as_space() {
        assert_eq!(urlencoding_decode("hello+world%21"), "hello world!");
    }

    #[test]
    fn a_direct_link_and_letters_that_change_length_keep_results_intact() {
        let page = r#"<p>İstanbul İzmir İ</p><a class="result__a" href="https://example.com/">Title</a><a class="result__snippet">The snippet</a>"#;
        let results = parse_duckduckgo_html(page, 5);
        assert_eq!(results.len(), 1, "{results:?}");
        assert_eq!(results[0].url, "https://example.com/");
        assert_eq!(results[0].snippet, "The snippet");
    }
}
