//! Normalize untrusted provider data into the same bounded, numbered list.
use super::{decode_entities, html_to_text, parse_duckduckgo_html, SearchResult};
use super::search::{Engine, Failure};
use reqwest::Url;
use serde_json::Value;
use std::collections::HashSet;

pub(super) fn parse(engine: Engine, body: &str, limit: usize) -> Result<Vec<SearchResult>, Failure> {
    let body = body.trim_start_matches('\u{feff}').trim_start();
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |raw: &str, title: &str, snippet: &str| {
        let Some(url) = public_url(raw) else { return false };
        let mut key = url.clone();
        key.set_fragment(None);
        if !seen.insert(key) { return false; }
        let mut title = one_line(title, 200);
        if title.is_empty() { title = url.host_str().unwrap_or("(no title)").to_owned(); }
        let snippet = one_line(snippet, 540);
        found.push(SearchResult { url: url.into(), title, snippet });
        found.len() >= limit
    };

    if engine == Engine::DuckDuckGo {
        if !body.starts_with('<') { return Err(Failure::Invalid); }
        if super::challenge_page(body, true) { return Err(Failure::Challenge); }
        let raw = parse_duckduckgo_html(body, 100);
        if raw.is_empty() && super::says_there_is_nothing(body) { return Ok(Vec::new()); }
        for result in raw {
            if add(&result.url, &result.title, &result.snippet) { break; }
        }
    } else {
        if body.starts_with('<') && super::challenge_page(body, false) {
            return Err(Failure::Challenge);
        }
        let json: Value = serde_json::from_str(body).map_err(|_| Failure::Invalid)?;
        if json.get("error").is_some_and(|v| !v.is_null() && v != false)
            || json.get("success") == Some(&Value::Bool(false))
        {
            return Err(Failure::Invalid);
        }
        let (path, desc) = match engine {
            Engine::Brave => ("/web/results", "description"),
            Engine::Firecrawl => ("/data/web", "description"),
            Engine::Mwmbl => ("/results", "content"),
            Engine::DuckDuckGo => unreachable!(),
        };
        let rows = json.pointer(path).and_then(Value::as_array).ok_or(Failure::Invalid)?;
        if rows.is_empty() {
            if json.get("maxCreditsReached") == Some(&Value::Bool(true)) { return Err(Failure::Http(429)); }
            return Ok(Vec::new());
        }
        for row in rows.iter().take(100) {
            let Some(url) = row.get("url").and_then(Value::as_str) else { continue };
            let field = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or_default();
            if add(url, field("title"), field(desc)) { break; }
        }
    }

    // A nonempty provider response without a single usable link is a
    // format failure. Let the next search service try the same query.
    if found.is_empty() { return Err(Failure::Invalid); }
    Ok(found)
}

fn public_url(raw: &str) -> Option<Url> {
    let raw = raw.trim();
    if raw.len() > 2048 || raw.chars().any(char::is_control) { return None; }
    let url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some()
        || flashagent_core::is_local_host(url.host_str()?) || url.as_str().len() > 2048
    {
        return None;
    }
    Some(url)
}

fn one_line(value: &str, max: usize) -> String {
    let plain = if ["<strong", "<b>", "<em>", "<mark", "<script", "<span", "<br", "<a "]
        .iter().any(|tag| value.contains(tag)) {
        html_to_text(value)
    } else {
        decode_entities(value)
    };
    let clean: String = plain.chars().map(|c| {
        if c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') { ' ' } else { c }
    }).collect();
    let mut out = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((at, _)) = out.char_indices().nth(max) {
        out.truncate(at);
        out.push('…');
    }
    out
}

/// Read the numbered result format from a tool record, including replays.
/// A partial record is not evidence of a zero-result search.
pub fn result_count(text: &str) -> Option<usize> {
    if text.trim() == "no results" { return Some(0); }
    let mut count = 0usize;
    for group in text.trim().split("\n\n").map(str::trim).filter(|s| !s.is_empty()) {
        let mut lines = group.lines();
        let (number, _) = lines.next()?.split_once(". ")?;
        if number.parse::<usize>().ok()? != count + 1 { return None; }
        let link = lines.next()?;
        if !link.starts_with("https://") && !link.starts_with("http://") { return None; }
        count += 1;
    }
    (count > 0).then_some(count)
}

pub(super) fn format(found: &[SearchResult], count: usize) -> String {
    if found.is_empty() { return "no results".into(); }
    let mut out = String::new();
    let mut remaining = crate::MAX_OUTPUT_CHARS;
    for (index, result) in found.iter().take(count).enumerate() {
        let row = format!("{}. {}\n{}\n{}\n\n", index + 1, result.title, result.url, result.snippet);
        let Some(rest) = remaining.checked_sub(row.chars().count()) else { break };
        remaining = rest;
        out.push_str(&row);
    }
    out
}
