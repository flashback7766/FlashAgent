//! Which wire protocol a server speaks, and where its requests go.

use serde::{Deserialize, Serialize};

/// Chosen with the provider, never guessed per request: the same address can
/// speak two protocols (Ollama answers both `/api/chat` and `/v1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApiProtocol {
    /// `/chat/completions`: LM Studio, llama.cpp, vLLM, OpenRouter, OpenAI,
    /// DeepSeek, Mistral, Groq and anything else that copies it.
    #[default]
    #[serde(alias = "openai-compatible", alias = "openai_compatible", alias = "open_ai")]
    OpenAi,
    /// Anthropic's `/v1/messages`.
    Anthropic,
    /// Google's `generateContent`.
    #[serde(alias = "google")]
    Gemini,
    /// Ollama's own `/api/chat`.
    Ollama,
}

impl ApiProtocol {
    pub const ALL: [ApiProtocol; 4] = [ApiProtocol::OpenAi, ApiProtocol::Anthropic, ApiProtocol::Gemini, ApiProtocol::Ollama];

    /// Short and stable: stored in the config and shown in the footer.
    pub fn id(self) -> &'static str {
        match self {
            ApiProtocol::OpenAi => "openai",
            ApiProtocol::Anthropic => "anthropic",
            ApiProtocol::Gemini => "gemini",
            ApiProtocol::Ollama => "ollama",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ApiProtocol::OpenAi => "OpenAI-compatible",
            ApiProtocol::Anthropic => "Anthropic",
            ApiProtocol::Gemini => "Google Gemini",
            ApiProtocol::Ollama => "Ollama",
        }
    }

    /// For an address typed without saying what speaks there. Only hosts
    /// that speak one protocol and nothing else are recognised; anything
    /// else is taken as OpenAI-compatible, which is what most servers copy.
    pub fn detect(url: &str) -> Self {
        let Some(parsed) = parse_url(url) else {
            return ApiProtocol::OpenAi;
        };
        let host = parsed.host_str().unwrap_or_default().trim_matches(['[', ']']).trim_end_matches('.');
        let path = parsed.path().trim_end_matches('/');
        if host.eq_ignore_ascii_case("api.anthropic.com") {
            ApiProtocol::Anthropic
        } else if host.eq_ignore_ascii_case("generativelanguage.googleapis.com")
            && !path.to_ascii_lowercase().ends_with("/openai")
        {
            ApiProtocol::Gemini
        } else if parsed.port() == Some(11434) && !path.split('/').any(|seg| seg.eq_ignore_ascii_case("v1")) {
            ApiProtocol::Ollama
        } else {
            ApiProtocol::OpenAi
        }
    }
}

/// Parses an endpoint URL, tolerating bare `host[:port][/path]` strings without a scheme.
pub(crate) fn parse_url(raw: &str) -> Option<reqwest::Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    reqwest::Url::parse(trimmed).ok().or_else(|| {
        (!trimmed.contains("://"))
            .then(|| reqwest::Url::parse(&format!("http://{trimmed}")).ok())
            .flatten()
    })
}

/// Lowercase host without brackets (for IPv6) or trailing dot.
pub(crate) fn url_host(raw: &str) -> Option<String> {
    let parsed = parse_url(raw)?;
    let host = parsed.host_str()?.trim_matches(['[', ']']).trim_end_matches('.');
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// `scheme://host[:port]` without credentials, path, query, or fragment.
pub(crate) fn url_origin(raw: &str) -> String {
    if let Some(parsed) = parse_url(raw) {
        let scheme = parsed.scheme();
        if let Some(host) = parsed.host_str() {
            return match parsed.port() {
                Some(port) => format!("{scheme}://{host}:{port}"),
                None => format!("{scheme}://{host}"),
            };
        }
    }
    raw.trim().trim_end_matches('/').to_string()
}

/// Whether `raw` points at `domain` or one of its subdomains.
pub(crate) fn host_matches(raw: &str, domain: &str) -> bool {
    url_host(raw).is_some_and(|host| host == domain || host.strip_suffix(domain).is_some_and(|p| p.ends_with('.')))
}

/// Whether `host` names this machine or its private/link-local network.
pub(crate) fn is_local_host(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']).trim_end_matches('.');
    if host.eq_ignore_ascii_case("localhost")
        || host.to_ascii_lowercase().ends_with(".localhost")
        || host.to_ascii_lowercase().ends_with(".local")
    {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified(),
            std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
        };
    }
    false
}

/// Whether `raw` targets a local/private server.
pub(crate) fn is_local_url(raw: &str) -> bool {
    url_host(raw).is_some_and(|h| is_local_host(&h))
}

/// Whether `raw` has a non-empty path beyond `/`.
pub(crate) fn has_non_empty_path(raw: &str) -> bool {
    parse_url(raw).is_some_and(|u| u.path().len() > 1)
}

impl std::fmt::Display for ApiProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// A server and how to talk to it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Endpoint {
    pub protocol: ApiProtocol,
    /// Without a trailing slash.
    pub url: String,
    /// `None` for a server that needs none; a blank key is `None`.
    pub api_key: Option<String>,
    /// The context window to run models with, where the server lets the
    /// client choose (Ollama's `num_ctx`). `None` leaves it to the client.
    pub context_window: Option<usize>,
    /// A User-Agent of the provider's own choosing: some gateways serve only
    /// the clients they know and refuse the rest before the key. It rides
    /// every request as a header, over the agent's own name.
    pub user_agent: Option<String>,
}

impl Endpoint {
    pub fn new(protocol: ApiProtocol, url: impl Into<String>, api_key: Option<String>) -> Self {
        let url: String = url.into();
        Self {
            protocol,
            url: url.trim().trim_end_matches('/').to_string(),
            api_key: api_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()),
            context_window: None,
            user_agent: None,
        }
    }

    pub fn with_context_window(mut self, tokens: Option<usize>) -> Self {
        self.context_window = tokens.filter(|&n| n > 0);
        self
    }

    pub fn with_user_agent(mut self, agent: Option<String>) -> Self {
        self.user_agent = agent.map(|a| a.trim().to_string()).filter(|a| !a.is_empty());
        self
    }

    /// The protocol read from the address; see [`ApiProtocol::detect`].
    pub fn detect(url: impl Into<String>, api_key: Option<String>) -> Self {
        let url: String = url.into();
        Self::new(ApiProtocol::detect(&url), url, api_key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hosts_that_speak_one_protocol_are_recognised() {
        assert_eq!(ApiProtocol::detect("https://api.anthropic.com/v1"), ApiProtocol::Anthropic);
        assert_eq!(ApiProtocol::detect("https://generativelanguage.googleapis.com/v1beta"), ApiProtocol::Gemini);
        assert_eq!(
            ApiProtocol::detect("https://generativelanguage.googleapis.com/v1beta/openai/"),
            ApiProtocol::OpenAi,
            "Google's OpenAI-compatible gateway"
        );
        assert_eq!(ApiProtocol::detect("http://localhost:11434"), ApiProtocol::Ollama);
        assert_eq!(ApiProtocol::detect("http://localhost:11434/v1"), ApiProtocol::OpenAi, "Ollama's /v1 copies OpenAI");
        assert_eq!(ApiProtocol::detect("http://localhost:1234/v1"), ApiProtocol::OpenAi);
        assert_eq!(ApiProtocol::detect("https://openrouter.ai/api/v1"), ApiProtocol::OpenAi);
        assert_eq!(ApiProtocol::detect(""), ApiProtocol::OpenAi);
    }

    #[test]
    fn the_stored_name_reads_back_in_any_common_spelling() {
        for (text, want) in [
            ("\"openai\"", ApiProtocol::OpenAi),
            ("\"openai-compatible\"", ApiProtocol::OpenAi),
            ("\"anthropic\"", ApiProtocol::Anthropic),
            ("\"gemini\"", ApiProtocol::Gemini),
            ("\"google\"", ApiProtocol::Gemini),
            ("\"ollama\"", ApiProtocol::Ollama),
        ] {
            assert_eq!(serde_json::from_str::<ApiProtocol>(text).unwrap(), want, "{text}");
        }
        assert_eq!(serde_json::to_string(&ApiProtocol::OpenAi).unwrap(), "\"openai\"");
        for p in ApiProtocol::ALL {
            assert_eq!(serde_json::to_string(&p).unwrap(), format!("\"{}\"", p.id()));
        }
    }

    #[test]
    fn an_endpoint_has_no_trailing_slash_and_no_blank_key() {
        let e = Endpoint::new(ApiProtocol::OpenAi, " http://x/v1/ ", Some("  ".into()));
        assert_eq!(e.url, "http://x/v1");
        assert_eq!(e.api_key, None);
        assert_eq!(Endpoint::new(ApiProtocol::OpenAi, "http://x", Some(" k ".into())).api_key.as_deref(), Some("k"));
    }
}
