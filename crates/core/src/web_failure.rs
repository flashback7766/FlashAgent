//! Tool failures are retained as text in both live and restored turns.
//! A web service refusing a call cannot be fixed by correcting its arguments.
//! Keep that distinction identical for the retry prompt and the compact row.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebFailure {
    Settings,
    Disabled,
    Cancelled,
    Busy,
    TimeLimit,
    Challenge,
    RateLimit,
    Unavailable,
}

impl WebFailure {
    pub fn from_tool_error(tool: &str, result: &str) -> Option<Self> {
        if !matches!(tool, "web" | "web_search" | "web_fetch") {
            return None;
        }
        let line = result.lines().next()?.trim();
        let reason = line.strip_prefix("error: ").unwrap_or(line);
        if reason.starts_with("search: check FLASHAGENT_SEARCH_PROVIDERS") {
            Some(Self::Settings)
        } else if reason.starts_with("web is turned off") || reason.starts_with("the tool 'web' is switched off") {
            Some(Self::Disabled)
        } else if reason == "search cancelled" {
            Some(Self::Cancelled)
        } else if reason == "search: too many simultaneous queries" {
            Some(Self::Busy)
        } else if reason.starts_with("search: time limit reached") || reason.starts_with("fetch: page timed out") {
            Some(Self::TimeLimit)
        } else if reason.starts_with("search unavailable (") {
            // This list contains client diagnostics only, never a provider body.
            if reason.contains("HTTP 429") {
                Some(Self::RateLimit)
            } else if reason.contains("bot check") {
                Some(Self::Challenge)
            } else {
                Some(Self::Unavailable)
            }
        } else if reason.starts_with("HTTP 429:") {
            Some(Self::RateLimit)
        } else if reason.starts_with("HTTP ") && reason.ends_with(": page requires a bot check. Use another source.") {
            Some(Self::Challenge)
        } else {
            None
        }
    }
}
