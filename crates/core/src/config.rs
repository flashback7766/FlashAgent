//! Stored in `~/.flashagent/config.json`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use flashagent_llm::{ApiProtocol, Endpoint};
use serde::{Deserialize, Serialize};
use crate::permissions::PermissionMode;

/// Shared sampling and reasoning options for terminal and mobile sessions.
pub fn build_turn_options(
    app_config: &AppConfig,
    effort: &str,
) -> flashagent_llm::TurnOptions {
    let mut opts = flashagent_llm::TurnOptions {
        temperature: Some(app_config.temperature),
        top_p: app_config.top_p,
        top_k: app_config.top_k,
        repeat_penalty: app_config.repeat_penalty,
        presence_penalty: app_config.presence_penalty,
        min_p: app_config.min_p,
        // How much the model may write, and the seed of the sampling. Both
        // are `None` until the owner sets them, and then the server's own
        // limits and its own choice stand.
        max_tokens: app_config.max_tokens,
        seed: app_config.seed,
        ..Default::default()
    };
    apply_effort(&mut opts, effort);
    if app_config.persistent_mode {
        opts.task = Some(flashagent_llm::TaskWindow::new(None));
    }
    opts
}

pub fn apply_effort(opts: &mut flashagent_llm::TurnOptions, effort: &str) {
    if effort == "auto" || effort.is_empty() {
        opts.thinking = flashagent_llm::ThinkingEffort::Auto;
        opts.custom_effort = None;
    } else if matches!(effort.to_ascii_lowercase().as_str(), "tgbot-auto" | "tgbot_auto") {
        opts.thinking = flashagent_llm::ThinkingEffort::TgbotAuto;
        opts.custom_effort = None;
    } else if effort == "default" {
        // The server's advertised default preset.
        opts.thinking = flashagent_llm::ThinkingEffort::Default;
        opts.custom_effort = None;
    } else {
        opts.custom_effort = Some(effort.to_string());
        match effort.to_lowercase().as_str() {
            "off" => opts.thinking = flashagent_llm::ThinkingEffort::Off,
            "low" => opts.thinking = flashagent_llm::ThinkingEffort::Low,
            "medium" => opts.thinking = flashagent_llm::ThinkingEffort::Medium,
            "high" => opts.thinking = flashagent_llm::ThinkingEffort::High,
            // A level this build never heard of. `custom_effort` is what the
            // request carries, so the typed intent must not contradict it:
            // leaving it `Auto` would let any path reading `thinking` alone
            // quietly override the user's level.
            _ => opts.thinking = flashagent_llm::ThinkingEffort::Default,
        }
    }
}

/// A known server: picking it fills in the address and how to talk to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackendPreset {
    pub name: &'static str,
    pub protocol: ApiProtocol,
    pub url: &'static str,
    pub description: &'static str,
    /// Where a key is looked for when the provider has none saved, in order.
    /// Empty for a server on this computer, which needs none.
    pub key_env: &'static [&'static str],
    /// The User-Agent the preset presents, when the gateway behind it serves
    /// only the coding agents it knows and refuses the rest before the key.
    /// The provider editor can change it afterwards.
    pub user_agent: Option<&'static str>,
}

/// Local servers first: FlashAgent is built for them. Two local servers can
/// share a default port (llama.cpp and LocalAI both take 8080). OpenCode Go
/// leads the cloud ones.
const PRESETS: &[BackendPreset] = &[
    BackendPreset { name: "LM Studio", protocol: ApiProtocol::OpenAi, url: "http://localhost:1234/v1", description: "LM Studio's server; it reports the loaded model, its context and reasoning settings", key_env: &[], user_agent: None },
    BackendPreset { name: "Ollama", protocol: ApiProtocol::Ollama, url: "http://localhost:11434", description: "Local Ollama (native API: sets the context window)", key_env: &[], user_agent: None },
    BackendPreset { name: "llama.cpp", protocol: ApiProtocol::OpenAi, url: "http://localhost:8080/v1", description: "llama-server; start it with --jinja for tool calls", key_env: &[], user_agent: None },
    BackendPreset { name: "vLLM", protocol: ApiProtocol::OpenAi, url: "http://localhost:8000/v1", description: "vLLM's OpenAI-compatible server", key_env: &[], user_agent: None },
    BackendPreset { name: "Jan", protocol: ApiProtocol::OpenAi, url: "http://localhost:1337/v1", description: "Jan's local API server", key_env: &[], user_agent: None },
    BackendPreset { name: "KoboldCpp", protocol: ApiProtocol::OpenAi, url: "http://localhost:5001/v1", description: "KoboldCpp's OpenAI-compatible API", key_env: &[], user_agent: None },
    BackendPreset { name: "text-generation-webui", protocol: ApiProtocol::OpenAi, url: "http://localhost:5000/v1", description: "The oobabooga web UI, started with --api", key_env: &[], user_agent: None },
    BackendPreset { name: "LocalAI", protocol: ApiProtocol::OpenAi, url: "http://localhost:8080/v1", description: "LocalAI's OpenAI-compatible API", key_env: &[], user_agent: None },
    BackendPreset { name: "OpenCode Go", protocol: ApiProtocol::OpenAi, url: "https://opencode.ai/inference/go/v1", description: "OpenCode's coding-model subscription: Kimi, GLM, DeepSeek, MiniMax and Claude Haiku behind one key; the session header it routes by is sent on its own", key_env: &["OPENCODE_API_KEY"], user_agent: None },
    BackendPreset { name: "AgentRouter", protocol: ApiProtocol::OpenAi, url: "https://agentrouter.org/v1", description: "an LLM gateway for known coding agents; the preset presents itself as one it accepts", key_env: &["AGENTROUTER_API_KEY"], user_agent: Some("opencode/1.0.0") },
    BackendPreset { name: "Anthropic", protocol: ApiProtocol::Anthropic, url: "https://api.anthropic.com", description: "Claude models through Anthropic's own API", key_env: &["ANTHROPIC_API_KEY"], user_agent: None },
    BackendPreset { name: "OpenAI", protocol: ApiProtocol::OpenAi, url: "https://api.openai.com/v1", description: "OpenAI's API", key_env: &["OPENAI_API_KEY"], user_agent: None },
    BackendPreset { name: "Gemini", protocol: ApiProtocol::Gemini, url: "https://generativelanguage.googleapis.com/v1beta", description: "Google Gemini through Google's own API", key_env: &["GEMINI_API_KEY", "GOOGLE_API_KEY"], user_agent: None },
    BackendPreset { name: "OpenRouter", protocol: ApiProtocol::OpenAi, url: "https://openrouter.ai/api/v1", description: "Open and proprietary models behind one key", key_env: &["OPENROUTER_API_KEY"], user_agent: None },
    BackendPreset { name: "DeepSeek", protocol: ApiProtocol::OpenAi, url: "https://api.deepseek.com/v1", description: "DeepSeek's API", key_env: &["DEEPSEEK_API_KEY"], user_agent: None },
    BackendPreset { name: "Mistral", protocol: ApiProtocol::OpenAi, url: "https://api.mistral.ai/v1", description: "Mistral's API", key_env: &["MISTRAL_API_KEY"], user_agent: None },
    BackendPreset { name: "Groq", protocol: ApiProtocol::OpenAi, url: "https://api.groq.com/openai/v1", description: "Groq's API", key_env: &["GROQ_API_KEY"], user_agent: None },
    BackendPreset { name: "xAI", protocol: ApiProtocol::OpenAi, url: "https://api.x.ai/v1", description: "Grok models through xAI's API", key_env: &["XAI_API_KEY"], user_agent: None },
    BackendPreset { name: "Together", protocol: ApiProtocol::OpenAi, url: "https://api.together.xyz/v1", description: "Open models on Together AI", key_env: &["TOGETHER_API_KEY"], user_agent: None },
    BackendPreset { name: "Fireworks", protocol: ApiProtocol::OpenAi, url: "https://api.fireworks.ai/inference/v1", description: "Open models on Fireworks AI", key_env: &["FIREWORKS_API_KEY"], user_agent: None },
    BackendPreset { name: "Cerebras", protocol: ApiProtocol::OpenAi, url: "https://api.cerebras.ai/v1", description: "Cerebras' API", key_env: &["CEREBRAS_API_KEY"], user_agent: None },
];

/// Wherever a key is missing, the last place it is looked for.
pub const GENERAL_KEY_ENV: &str = "FLASHAGENT_API_KEY";

impl BackendPreset {
    pub fn all() -> &'static [BackendPreset] {
        PRESETS
    }

    /// A server on this computer; it needs no key.
    pub fn is_local(&self) -> bool {
        self.key_env.is_empty()
    }

    /// The preset at exactly this address, the first where two share it.
    pub fn for_url(url: &str) -> Option<&'static BackendPreset> {
        let url = normalize_url(url);
        PRESETS.iter().find(|p| p.url == url)
    }

    /// The preset of the same server, at this address or elsewhere on its
    /// host: Ollama's `/v1` is still Ollama.
    pub fn same_server(url: &str) -> Option<&'static BackendPreset> {
        Self::for_url(url).or_else(|| {
            let host = host_of(url)?;
            PRESETS.iter().find(|p| host_of(p.url).as_deref() == Some(host.as_str()))
        })
    }
}

/// Scheme and host lower-cased, no trailing slash: two spellings of one
/// address compare equal.
pub fn normalize_url(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
            let path = if path.is_empty() { String::new() } else { format!("/{path}") };
            format!("{}://{}{path}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase())
        }
        None => url.to_string(),
    }
}

/// `host:port`, lower-cased.
fn host_of(url: &str) -> Option<String> {
    let url = normalize_url(url);
    let host = url.split_once("://")?.1.split('/').next()?;
    // A URL may carry credentials. They are not part of the host, and this name
    // is shown in the provider menu and written to the config.
    let host = host.rsplit_once('@').map_or(host, |(_, after)| after);
    (!host.is_empty()).then(|| host.to_string())
}

/// Where a provider's key was found, for screens that say so without showing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    /// Saved with the provider.
    Saved,
    /// Read from this environment variable.
    Env(&'static str),
    None,
}

/// An MCP server the owner allowed to run from a project's `.mcp.json`.
///
/// The command it runs is remembered with it: a config that changes what it
/// runs is a different program, and it is asked about again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedMcpServer {
    /// The folder the server was allowed in.
    pub directory: PathBuf,
    /// The name it has in the config.
    pub name: String,
    /// What it runs, as it was when it was allowed.
    pub command: String,
}

/// A saved provider: a server, how to talk to it, its key and the model to
/// start with there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProviderProfile {
    pub name: String,
    pub protocol: ApiProtocol,
    pub url: String,
    /// `None` looks in the provider's usual environment variable, then in
    /// `FLASHAGENT_API_KEY`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// Empty: whichever the server has loaded, else its first.
    pub model: String,
    /// Tokens of context to run models with, where the server lets the
    /// client choose (Ollama). `None`: FlashAgent's own choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<usize>,
    /// A User-Agent of the provider's own choosing: some gateways serve only
    /// the clients they know and refuse the rest before the key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
}

impl ProviderProfile {
    pub fn new(name: impl Into<String>, protocol: ApiProtocol, url: impl Into<String>) -> Self {
        let url: String = url.into();
        Self {
            name: name.into(),
            protocol,
            url: url.trim().trim_end_matches('/').to_string(),
            api_key: None,
            model: String::new(),
            context_window: None,
            user_agent: None,
        }
    }

    pub fn from_preset(preset: &BackendPreset) -> Self {
        let mut profile = Self::new(preset.name, preset.protocol, preset.url);
        profile.user_agent = preset.user_agent.map(String::from);
        profile
    }

    /// An address typed by hand: named after the server it belongs to, else
    /// its host, and spoken to as `ApiProtocol::detect` reads it.
    pub fn from_url(url: &str) -> Self {
        let name = BackendPreset::same_server(url)
            .map(|p| p.name.to_string())
            .or_else(|| host_of(url))
            .unwrap_or_else(|| "Custom".to_string());
        Self::new(name, ApiProtocol::detect(url), url)
    }

    /// The variables its key may be in besides `FLASHAGENT_API_KEY`: those of
    /// the preset for its host, else those of its protocol.
    pub fn key_env(&self) -> &'static [&'static str] {
        let host = host_of(&self.url);
        if let Some(p) = PRESETS.iter().find(|p| !p.key_env.is_empty() && host.is_some() && host_of(p.url) == host) {
            return p.key_env;
        }
        match self.protocol {
            ApiProtocol::Anthropic => &["ANTHROPIC_API_KEY"],
            ApiProtocol::Gemini => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
            ApiProtocol::OpenAi | ApiProtocol::Ollama => &[],
        }
    }

    /// The saved key, else the provider's variable, else `FLASHAGENT_API_KEY`.
    /// `env` reads a variable, so tests need not touch the real environment.
    pub fn resolve_key(&self, env: impl Fn(&str) -> Option<String>) -> (Option<String>, KeySource) {
        if let Some(key) = self.api_key.clone().filter(|k| !k.trim().is_empty()) {
            return (Some(key), KeySource::Saved);
        }
        for var in self.key_env().iter().copied().chain([GENERAL_KEY_ENV]) {
            if let Some(key) = env(var).filter(|k| !k.trim().is_empty()) {
                return (Some(key), KeySource::Env(var));
            }
        }
        (None, KeySource::None)
    }

    pub fn key_source(&self) -> KeySource {
        self.resolve_key(|var| std::env::var(var).ok()).1
    }

    /// Where requests go and with which key.
    pub fn endpoint(&self) -> Endpoint {
        let (key, _) = self.resolve_key(|var| std::env::var(var).ok());
        Endpoint::new(self.protocol, &self.url, key)
            .with_context_window(self.context_window)
            .with_user_agent(self.user_agent.clone())
    }

    /// The same server, however the address is written.
    ///
    /// By scheme and host, not by the whole address, the way a preset is
    /// found: an address says what speaks there, so `http://localhost:11434`
    /// and `http://localhost:11434/v1` are one Ollama (the first its own
    /// dialect, the second the OpenAI-compatible side) and saving it twice
    /// must not leave two providers behind. Everything after the host must
    /// then match too, apart from that pair: a gateway that routes by path
    /// (`/v1/team-a`, `/v1/team-b`) is several providers on one host, and a
    /// server that moved behind TLS is a different address to save.
    ///
    /// A profile whose protocol is not what its address speaks is a choice the
    /// owner made, and that makes it a provider of its own.
    pub fn same_server(&self, other: &ProviderProfile) -> bool {
        let parts = |p: &ProviderProfile| -> Option<(String, String, String)> {
            let url = normalize_url(&p.url);
            let (scheme, rest) = url.split_once("://")?;
            let (host, path) = match rest.split_once('/') {
                Some((h, tail)) => (h, format!("/{tail}")),
                None => (rest, String::new()),
            };
            (!host.is_empty()).then(|| (scheme.to_ascii_lowercase(), host.to_ascii_lowercase(), path))
        };
        let speaks_two_dialects = |a: &str, b: &str| {
            let root = |p: &str| p.is_empty() || p == "/";
            (root(a) && b == "/v1") || (root(b) && a == "/v1")
        };
        match (parts(self), parts(other)) {
            (Some((scheme_a, host_a, path_a)), Some((scheme_b, host_b, path_b))) => {
                scheme_a == scheme_b
                    && host_a == host_b
                    && (path_a == path_b || speaks_two_dialects(&path_a, &path_b))
                    && (self.protocol == other.protocol
                        || (self.speaks_its_own_dialect() && other.speaks_its_own_dialect()))
            }
            _ => normalize_url(&self.url) == normalize_url(&other.url),
        }
    }

    /// Whether the address says what this profile says speaks there.
    fn speaks_its_own_dialect(&self) -> bool {
        ApiProtocol::detect(&self.url) == self.protocol
    }
}

/// Hand-edited files spell the protocol many ways.
fn parse_protocol(text: &str) -> Option<ApiProtocol> {
    let key: String = text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    match key.as_str() {
        "openai" | "openaicompatible" | "oai" | "chatcompletions" => Some(ApiProtocol::OpenAi),
        "anthropic" | "claude" | "messages" => Some(ApiProtocol::Anthropic),
        "gemini" | "google" | "googlegemini" => Some(ApiProtocol::Gemini),
        "ollama" => Some(ApiProtocol::Ollama),
        _ => None,
    }
}

impl<'de> Deserialize<'de> for ProviderProfile {
    /// Field by field: a wrongly typed model or an unknown protocol (read from
    /// the address instead) must not cost the provider. Only one without an
    /// address is refused.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(d)?;
        let text = |key: &str| value.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
        let url = text("url").ok_or_else(|| serde::de::Error::custom("a provider without a url"))?;
        let protocol = text("protocol").and_then(parse_protocol).unwrap_or_else(|| ApiProtocol::detect(url));
        let name = text("name").map_or_else(|| ProviderProfile::from_url(url).name, str::to_string);
        let mut profile = ProviderProfile::new(name, protocol, url);
        profile.api_key = text("api_key").map(str::to_string);
        profile.model = text("model").unwrap_or_default().to_string();
        profile.user_agent = text("user_agent").map(str::to_string);
        profile.context_window = value.get("context_window").and_then(|v| v.as_u64()).filter(|&n| n > 0).map(|n| n as usize);
        Ok(profile)
    }
}

/// Entries that are not a provider are left out; the others are kept.
fn lenient_providers<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<ProviderProfile>, D::Error> {
    let items = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(items.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// With nothing saved: LM Studio, where FlashAgent looked before there were
/// providers.
fn default_profile() -> &'static ProviderProfile {
    static DEFAULT: std::sync::LazyLock<ProviderProfile> = std::sync::LazyLock::new(|| ProviderProfile::from_preset(&PRESETS[0]));
    &DEFAULT
}

fn default_top_p() -> Option<f32> { Some(0.95) }
fn default_top_k() -> Option<u32> { Some(20) }
fn default_repeat_penalty() -> Option<f32> { Some(1.0) }
fn default_presence_penalty() -> Option<f32> { Some(0.0) }
fn default_min_p() -> Option<f32> { Some(0.0) }

/// UTF-8 with or without a BOM, or UTF-16 with one: Windows PowerShell 5.1
/// writes both, and a hand-edited config must not lose every setting to it.
fn decode_text(bytes: &[u8]) -> Option<String> {
    let utf16 = |little: bool| {
        let units: Vec<u16> = (2..bytes.len().saturating_sub(1))
            .step_by(2)
            .map(|i| [bytes[i], bytes[i + 1]])
            .map(|pair| if little { u16::from_le_bytes(pair) } else { u16::from_be_bytes(pair) })
            .collect();
        String::from_utf16(&units).ok()
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        [0xFF, 0xFE, ..] => utf16(true),
        [0xFE, 0xFF, ..] => utf16(false),
        _ => String::from_utf8(bytes.to_vec()).ok(),
    }
}

/// Accepts any case or separators (`"Beta"`, `"accept_edits"`,
/// `"AcceptEdits"`): configs are edited by hand, and a strict spelling would
/// cost the user their settings.
macro_rules! lenient_enum {
    ($ty:ty, $name:expr, { $($text:literal => $variant:expr),+ $(,)? }) => {
        impl<'de> serde::Deserialize<'de> for $ty {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let raw = String::deserialize(d)?;
                let key: String = raw
                    .chars()
                    .filter(|c| c.is_alphanumeric())
                    .flat_map(char::to_lowercase)
                    .collect();
                match key.as_str() {
                    $($text => Ok($variant),)+
                    _ => Err(serde::de::Error::custom(format!(
                        "unknown {} {raw:?}", $name
                    ))),
                }
            }
        }
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum SamplingPreset {
    #[default]
    Coding,
    MtpCoding,
    Mtp,
    Chatting,
    MtpChatting,
    Precise,
    Gemma,
    Custom,
}

impl SamplingPreset {
    pub fn all() -> &'static [SamplingPreset] {
        &[
            SamplingPreset::Coding,
            SamplingPreset::MtpCoding,
            SamplingPreset::Mtp,
            SamplingPreset::Chatting,
            SamplingPreset::MtpChatting,
            SamplingPreset::Precise,
            SamplingPreset::Gemma,
            SamplingPreset::Custom,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Coding => "Default Coding",
            Self::MtpCoding => "MTP Coding",
            Self::Mtp => "Multi Token Prediction (MTP)",
            Self::Chatting => "Chatting",
            Self::MtpChatting => "MTP Chatting",
            Self::Precise => "Precise",
            Self::Gemma => "Gemma",
            Self::Custom => "Custom",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Coding => Self::MtpCoding,
            Self::MtpCoding => Self::Mtp,
            Self::Mtp => Self::Chatting,
            Self::Chatting => Self::MtpChatting,
            Self::MtpChatting => Self::Precise,
            Self::Precise => Self::Gemma,
            Self::Gemma => Self::Custom,
            Self::Custom => Self::Coding,
        }
    }

    pub fn values(self) -> (f32, f32, u32, f32, f32, f32) {
        match self {
            Self::Coding => (0.60, 0.95, 20, 1.00, 0.00, 0.00),
            Self::MtpCoding => (0.30, 0.90, 40, 1.00, 0.00, 0.05),
            Self::Mtp => (0.50, 0.92, 30, 1.02, 0.00, 0.03),
            Self::Chatting => (0.80, 0.95, 50, 1.10, 0.10, 0.00),
            Self::MtpChatting => (0.65, 0.88, 40, 1.05, 0.05, 0.02),
            Self::Precise => (0.10, 0.75, 10, 1.00, 0.00, 0.00),
            Self::Gemma => (1.00, 0.95, 64, 1.08, 0.02, 0.03),
            Self::Custom => (0.60, 0.95, 20, 1.00, 0.00, 0.00),
        }
    }

    pub fn apply_to_config(self, cfg: &mut AppConfig) {
        cfg.sampling_preset = self;
        if self != Self::Custom {
            let (temp, top_p, top_k, rep, pres, min_p) = self.values();
            cfg.temperature = temp;
            cfg.top_p = Some(top_p);
            cfg.top_k = Some(top_k);
            cfg.repeat_penalty = Some(rep);
            cfg.presence_penalty = Some(pres);
            cfg.min_p = Some(min_p);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Every saved provider. Empty until setup saves one; until then the
    /// active provider is LM Studio's default.
    #[serde(deserialize_with = "lenient_providers")]
    pub providers: Vec<ProviderProfile>,
    /// The name of the provider in use; the first one when it names none.
    pub active_provider: String,
    /// The mode the user was in last time; Accept Edits on the first run.
    pub permission_mode: PermissionMode,
    /// How much of the system prompt a model gets: auto, compact, standard or
    /// full. Auto follows the backend and its context window.
    #[serde(default = "default_prompt_detail")]
    pub prompt_detail: String,
    /// YOLO is armed: Shift+Tab gains its fifth step, and `/mode yolo` is
    /// accepted. Off by default, so the mode is never one keystroke away on a
    /// machine where nobody turned it on. Turning it off while YOLO is active
    /// falls back to Accept Edits.
    #[serde(default)]
    pub yolo_mode: bool,
    /// "default", "off", "low", "medium", "high".
    pub thinking_effort: String,
    /// A foreground task budget, independent of the provider's native level.
    #[serde(default)]
    pub persistent_mode: bool,
    #[serde(default)]
    pub sampling_preset: SamplingPreset,
    pub temperature: f32,
    #[serde(default = "default_top_p")]
    pub top_p: Option<f32>,
    #[serde(default = "default_top_k")]
    pub top_k: Option<u32>,
    #[serde(default = "default_repeat_penalty")]
    pub repeat_penalty: Option<f32>,
    #[serde(default = "default_presence_penalty")]
    pub presence_penalty: Option<f32>,
    #[serde(default = "default_min_p")]
    pub min_p: Option<f32>,
    /// The most the model may write in one answer. `None`: the server's own
    /// limit, which is what it was before.
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// The seed of the sampling. The same seed and the same request give the
    /// same answer, which is what makes a run repeatable. `None`: the server
    /// picks one.
    #[serde(default)]
    pub seed: Option<u64>,
    /// The standing permissions the owner gave with "Always". They are kept
    /// between the runs: a rule that is not written down has to be given
    /// again, and `/rules` shows what there is.
    #[serde(default)]
    pub always_rules: crate::permissions::RuleSet,
    /// `None` means unlimited.
    #[serde(default)]
    pub max_steps: Option<u32>,
    /// Token budget for memory injection.
    pub token_budget: usize,
    /// On by default. A new key, so the old `free_search: false` that every
    /// earlier config was saved with does not keep the web tools off.
    #[serde(default = "default_true")]
    pub web_tools: bool,
    /// `None` means unlimited.
    #[serde(default)]
    pub goal_max_steps: Option<u32>,
    /// Minutes; `None` means unlimited.
    #[serde(default)]
    pub goal_max_minutes: Option<u32>,
    /// Generated tokens; `None` means unlimited.
    #[serde(default)]
    pub goal_max_output_tokens: Option<i64>,
    pub setup_completed: bool,
    /// Tools the owner has switched off: the model is not offered them, and a
    /// call to one is refused. By name, so a tool that is not there any more
    /// does not keep a name alive.
    #[serde(default)]
    pub disabled_tools: Vec<String>,
    /// The safe mode: reading and editing inside the project, and nothing
    /// else. No shell, no network, no subagents.
    #[serde(default)]
    pub safe_mode: bool,
    /// The file exactly as this process read it. A save compares against it to
    /// tell its own changes from another instance's: two windows, or an old
    /// build still running after an update, each held a whole config in memory
    /// and the last one to write threw the other's settings away.
    #[serde(skip)]
    pub loaded_text: Option<String>,
    /// Write a crash report when the app falls over. Off by default: the
    /// report holds a backtrace and the paths of the machine.
    #[serde(default)]
    pub crash_reports: bool,
    /// The language of what the user reads: hints, /help, tips, notices. The
    /// model keeps English: the system prompt is not translated here.
    #[serde(default = "default_interface_language")]
    pub interface_language: String,
    /// Trust confirmation is skipped for these.
    #[serde(default)]
    pub trusted_directories: Vec<PathBuf>,
    /// MCP servers the owner allowed to run from a project's `.mcp.json`.
    ///
    /// A project config can start a program, so a cloned repository could run
    /// code before the person asked anything. The command that was allowed is
    /// remembered with the server, so a config that changes what it runs is
    /// asked about again.
    #[serde(default)]
    pub trusted_mcp_servers: Vec<TrustedMcpServer>,
    #[serde(default = "default_update_channel")]
    pub update_channel: UpdateChannel,
    /// Check, download and install in the background.
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default = "default_true")]
    pub show_mascot: bool,
    #[serde(default = "default_true")]
    pub show_tips: bool,
    #[serde(default = "default_true")]
    pub show_ttft: bool,
    #[serde(default = "default_true")]
    pub show_tokens: bool,
    #[serde(default = "default_true")]
    pub show_toasts: bool,
    /// Settings → Style.
    #[serde(default)]
    pub personality: crate::personality::Personality,
    /// `--url`: the provider for this run, never saved, so a one-off launch
    /// does not move later ones. Choosing a saved provider drops it.
    #[serde(skip)]
    pub run_provider: Option<ProviderProfile>,
    /// Off keeps spinners but nothing decorative.
    #[serde(default = "default_true")]
    pub animations: bool,
    /// Kept beside the custom selection so older builds can use its base theme.
    #[serde(default)]
    pub color_theme: ColorTheme,
    #[serde(default)]
    pub theme_palettes: BTreeMap<String, ThemePalette>,
    #[serde(default)]
    pub active_theme_palette: Option<String>,
    #[serde(default = "default_true")]
    pub auto_compact_context: bool,
    /// Warms the prompt cache before the first message, so the first request
    /// does not read the system prompt and the tool schemas from scratch. Off
    /// by default: it costs a request of its own, and only a server on this
    /// machine or network can profit from it.
    #[serde(default)]
    pub auto_warm_prompt_cache: bool,
    #[serde(default = "default_warn_threshold")]
    pub context_warn_threshold: usize,
    /// 0 chooses by window size.
    #[serde(default = "default_compact_threshold")]
    pub context_compact_threshold: usize,
    #[serde(default = "default_true")]
    pub auto_save_sessions: bool,
    /// $EDITOR, code, cursor, nvim.
    #[serde(default = "default_editor")]
    pub external_editor: String,
    #[serde(default = "default_retries")]
    pub network_retries: usize,
    /// So an update announces what arrived exactly once.
    #[serde(default)]
    pub last_seen_version: Option<String>,
    /// Virtual dual-model orchestrator (Planner + Executor) presets and policy.
    #[serde(default)]
    pub orchestrator: OrchestratorSettings,
    /// Name of the active orchestrator preset, or `None` for single-model mode.
    #[serde(default)]
    pub active_orchestrator: Option<String>,
    /// Custom or overridden subagent role profiles.
    #[serde(default)]
    pub subagents: Vec<SubagentProfile>,
}

/// Model & provider override for one role in an orchestrator or custom subagent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleModelSpec {
    pub provider: String,
    pub model: String,
    pub thinking_effort: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<usize>,
}

impl Default for RoleModelSpec {
    fn default() -> Self {
        Self {
            provider: String::new(),
            model: String::new(),
            thinking_effort: "auto".to_string(),
            context_window: None,
        }
    }
}

impl RoleModelSpec {
    fn normalised(mut self) -> Self {
        self.provider = self.provider.trim().to_string();
        self.model = self.model.trim().to_string();
        self.thinking_effort = self.thinking_effort.trim().to_string();
        if self.thinking_effort.is_empty() {
            self.thinking_effort = "auto".to_string();
        }
        self
    }
}

/// Named Planner + Executor preset shown in `/provider`, `/model`, `/orchestrator`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OrchestratorPreset {
    pub name: String,
    pub planner: RoleModelSpec,
    pub executor: RoleModelSpec,
    /// `"isolated"` (fresh focused context, default) or `"inline"` (shared history when within 75% window).
    pub default_mode: String,
}

impl Default for OrchestratorPreset {
    fn default() -> Self {
        Self {
            name: String::new(),
            planner: RoleModelSpec::default(),
            executor: RoleModelSpec::default(),
            default_mode: "isolated".to_string(),
        }
    }
}

impl OrchestratorPreset {
    pub fn normalize_mode(mode: &str) -> String {
        if mode.trim().eq_ignore_ascii_case("inline") {
            "inline".to_string()
        } else {
            "isolated".to_string()
        }
    }

    fn normalised(mut self) -> Self {
        self.name = self.name.trim().to_string();
        self.planner = self.planner.normalised();
        self.executor = self.executor.normalised();
        self.default_mode = Self::normalize_mode(&self.default_mode);
        self
    }
}

/// Global policy and saved presets for the dual-model orchestrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OrchestratorSettings {
    pub presets: Vec<OrchestratorPreset>,
    /// Consecutive Executor tool failures before auto-escalating back to Planner.
    pub escalation_error_threshold: u32,
    /// When false (default), an Executor LLM outage stops the turn with an explicit error.
    /// When true, hands control back to Planner so it can adapt or finish directly.
    pub fallback_to_planner_on_executor_error: bool,
    /// Optional cap on Planner ↔ Executor handoffs in `/goal` mode (`None` = unlimited).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal_max_planner_handoffs: Option<u32>,
}

impl Default for OrchestratorSettings {
    fn default() -> Self {
        Self {
            presets: Vec::new(),
            escalation_error_threshold: 4,
            fallback_to_planner_on_executor_error: false,
            goal_max_planner_handoffs: None,
        }
    }
}

/// Where a subagent resolves its model from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SubagentModelTarget {
    #[default]
    Inherit,
    Planner,
    Executor,
    Custom(RoleModelSpec),
}

impl SubagentModelTarget {
    fn normalised(self) -> Self {
        match self {
            Self::Custom(spec) => Self::Custom(spec.normalised()),
            other => other,
        }
    }
}

/// Customizable subagent role profile (overrides a built-in role or defines a new one).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubagentProfile {
    pub name: String,
    pub description: String,
    pub model_target: SubagentModelTarget,
    pub tools: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    pub system_prompt: String,
}

impl Default for SubagentProfile {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            model_target: SubagentModelTarget::Inherit,
            tools: Vec::new(),
            max_steps: None,
            timeout_secs: None,
            system_prompt: String::new(),
        }
    }
}

impl SubagentProfile {
    fn normalised(mut self) -> Self {
        self.name = self.name.trim().to_string();
        self.description = self.description.trim().to_string();
        self.model_target = self.model_target.normalised();
        self.tools = self
            .tools
            .into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        self.system_prompt = self.system_prompt.trim().to_string();
        self
    }
}

fn default_true() -> bool {
    true
}

fn default_warn_threshold() -> usize {
    70
}

fn default_compact_threshold() -> usize {
    // Zero means "choose by the window": 85% of 128k, 97% of a million, 75% of 32k.
    0
}

fn default_editor() -> String {
    "$EDITOR".to_string()
}

/// English until the interface says otherwise: `Lang::from_code` scopes what
/// the code accepts, a typo here reads as English, not as a failure.
fn default_interface_language() -> String {
    "en".to_string()
}

fn default_retries() -> usize {
    3
}

fn default_update_channel() -> UpdateChannel {
    let ver = option_env!("FLASHAGENT_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
    if ver.starts_with('b') {
        UpdateChannel::Beta
    } else {
        UpdateChannel::Stable
    }
}

/// Every card is written in the `Dark` palette; a theme transforms it at
/// print time, so new colours are themed without registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ColorTheme {
    /// Warm greys, gold accents.
    #[default]
    Dark,
    /// Cooled towards blue.
    Midnight,
    /// Pushed away from mid-grey, for bright rooms and weak screens.
    HighContrast,
    /// Greys only, for e-ink and print.
    Monochrome,
    /// The terminal's own 16 colours, for terminals without 24-bit colour.
    Ansi16,
    /// For a white or light terminal background.
    Light,
}

impl ColorTheme {
    pub fn all() -> &'static [ColorTheme] {
        &[
            ColorTheme::Dark,
            ColorTheme::Midnight,
            ColorTheme::HighContrast,
            ColorTheme::Monochrome,
            ColorTheme::Ansi16,
            ColorTheme::Light,
        ]
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Midnight => "midnight",
            Self::HighContrast => "high_contrast",
            Self::Monochrome => "monochrome",
            Self::Ansi16 => "ansi16",
            Self::Light => "light",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        let d = serde::de::value::StrDeserializer::<serde::de::value::Error>::new(name);
        Self::deserialize(d).ok()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Midnight => "Midnight",
            Self::HighContrast => "High contrast",
            Self::Monochrome => "Monochrome",
            Self::Ansi16 => "Terminal 16 colors",
            Self::Light => "Light background",
        }
    }

}

/// A terminal-independent colour; config files use only `#RRGGBB` strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RgbColor(pub u8, pub u8, pub u8);

impl Serialize for RgbColor {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2))
    }
}

impl<'de> Deserialize<'de> for RgbColor {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(d)?;
        let bytes = raw.as_bytes();
        if bytes.len() != 7 || bytes[0] != b'#' || !bytes[1..].iter().all(u8::is_ascii_hexdigit) {
            return Err(serde::de::Error::custom("expected a colour in #RRGGBB format"));
        }
        // Check ASCII before slicing: a hand-edited Unicode string must not panic.
        let channel = |start| u8::from_str_radix(&raw[start..start + 2], 16).unwrap();
        Ok(Self(channel(1), channel(3), channel(5)))
    }
}

/// Missing roles inherit the corresponding colour from the built-in base.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeColors {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<RgbColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted: Option<RgbColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<RgbColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<RgbColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<RgbColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info: Option<RgbColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub success: Option<RgbColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<RgbColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RgbColor>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemePalette {
    pub base: ColorTheme,
    pub colors: ThemeColors,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Beta,
    Stable,
}

impl UpdateChannel {
    pub fn toggle(self) -> Self {
        match self {
            Self::Beta => Self::Stable,
            Self::Stable => Self::Beta,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Beta => "Beta",
            Self::Stable => "Stable",
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            providers: Vec::new(),
            active_provider: String::new(),
            permission_mode: PermissionMode::AcceptEdits,
            prompt_detail: default_prompt_detail(),
            yolo_mode: false,
            persistent_mode: false,
            thinking_effort: "auto".to_string(),
            sampling_preset: SamplingPreset::Coding,
            temperature: 0.60,
            top_p: Some(0.95),
            top_k: Some(20),
            repeat_penalty: Some(1.00),
            presence_penalty: Some(0.00),
            min_p: Some(0.00),
            // The server's own limits and its own choice of seed stand until
            // the owner sets them.
            max_tokens: None,
            seed: None,
            always_rules: Default::default(),
            max_steps: None, // no step limit per turn
            token_budget: 2000,
            web_tools: true,
            goal_max_steps: None,
            goal_max_minutes: None,
            goal_max_output_tokens: None,
            setup_completed: false,
            disabled_tools: Vec::new(),
            safe_mode: false,
            loaded_text: None,
            crash_reports: false,
            interface_language: default_interface_language(),
            trusted_directories: Vec::new(),
            trusted_mcp_servers: Vec::new(),
            update_channel: default_update_channel(),
            auto_check_updates: true,
            show_mascot: true,
            show_tips: true,
            show_ttft: true,
            show_tokens: true,
            show_toasts: true,
            animations: true,
            run_provider: None,
            personality: Default::default(),
            color_theme: ColorTheme::default(),
            theme_palettes: BTreeMap::new(),
            active_theme_palette: None,
            auto_compact_context: true,
            auto_warm_prompt_cache: false,
            context_warn_threshold: 70,
            context_compact_threshold: 0,
            auto_save_sessions: true,
            external_editor: "$EDITOR".to_string(),
            network_retries: 3,
            last_seen_version: None,
            orchestrator: OrchestratorSettings::default(),
            active_orchestrator: None,
            subagents: Vec::new(),
        }
    }
}

/// Before providers there was one server: `backend_url`, `api_key` and
/// `model`. They become the one saved provider, named after the server's
/// preset. Where `providers` is already there, they are left behind unread.
fn migrate_single_backend(user: &mut serde_json::Map<String, serde_json::Value>) {
    let [url, key, model] = ["backend_url", "api_key", "model"].map(|k| user.remove(k));
    if user.get("providers").is_some_and(|p| p.is_array()) || (url.is_none() && key.is_none() && model.is_none()) {
        return;
    }
    let text = |v: Option<serde_json::Value>| v.and_then(|v| v.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty());
    let url = text(url).unwrap_or_else(|| default_profile().url.clone());
    let name = BackendPreset::same_server(&url).map_or("Default", |p| p.name);
    let mut profile = ProviderProfile::new(name, ApiProtocol::detect(&url), url);
    profile.api_key = text(key);
    profile.model = text(model).unwrap_or_default();
    if let Ok(value) = serde_json::to_value(&profile) {
        user.insert("providers".to_string(), serde_json::Value::Array(vec![value]));
        user.insert("active_provider".to_string(), serde_json::Value::String(profile.name));
    }
}

fn valid_theme_palette_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes[0].is_ascii_alphanumeric()
        && bytes.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
}

/// Validate siblings separately before the field-level loader sees the map.
fn check_theme_palettes(user: &mut serde_json::Map<String, serde_json::Value>, rejected: &mut Vec<String>) {
    let Some(serde_json::Value::Object(palettes)) = user.get_mut("theme_palettes") else {
        return;
    };
    // BTreeMap order also makes the winner of a case-insensitive collision stable.
    let entries: BTreeMap<_, _> = std::mem::take(palettes).into_iter().collect();
    let mut names = BTreeSet::new();
    for (name, value) in entries {
        if !valid_theme_palette_name(&name)
            || ColorTheme::from_name(&name).is_some()
            || !value.is_object()
            || value.get("colors").is_some_and(|colors| !colors.is_object())
            || serde_json::from_value::<ThemePalette>(value.clone()).is_err()
            || !names.insert(name.to_ascii_lowercase())
        {
            rejected.push(format!("theme_palettes.{name}"));
            continue;
        }
        palettes.insert(name, value);
    }
}

/// What this process changed, laid over the file as it is now.
///
/// A second window, or a build older than the one that wrote the file, changes
/// settings while this process holds its own copy. Writing the whole struct
/// would put every one of them back; only the keys whose value differs from
/// what this process read are written.
fn merge_onto_disk(mine: serde_json::Value, loaded_text: Option<&str>, path: &Path) -> serde_json::Value {
    let Some(loaded_text) = loaded_text else { return mine };
    let Ok(current_text) = std::fs::read_to_string(path) else { return mine };
    if current_text == loaded_text {
        return mine;
    }
    let (Ok(serde_json::Value::Object(loaded)), Ok(serde_json::Value::Object(mut disk))) = (
        serde_json::from_str::<serde_json::Value>(loaded_text),
        serde_json::from_str::<serde_json::Value>(&current_text),
    ) else {
        return mine;
    };
    let serde_json::Value::Object(mine) = mine else { return mine };
    for (key, value) in &mine {
        if loaded.get(key) != Some(value) {
            disk.insert(key.clone(), value.clone());
        }
    }
    serde_json::Value::Object(disk)
}

impl AppConfig {
    pub fn active_palette(&self) -> Option<&ThemePalette> {
        self.active_theme_palette.as_ref().and_then(|name| self.theme_palettes.get(name))
    }

    pub fn theme_name(&self) -> &str {
        self.active_theme_palette.as_deref()
            .filter(|name| self.theme_palettes.contains_key(*name))
            .unwrap_or_else(|| self.color_theme.id())
    }

    /// Unknown names leave both the current selection and its fallback untouched.
    pub fn select_theme(&mut self, name: &str) -> bool {
        if let Some(theme) = ColorTheme::from_name(name) {
            self.color_theme = theme;
            self.active_theme_palette = None;
            return true;
        }
        let Some((name, palette)) = self.theme_palettes.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)) else {
            return false;
        };
        self.color_theme = palette.base;
        self.active_theme_palette = Some(name.clone());
        true
    }

    /// The provider turns go to: the one `--url` gave this run, else the
    /// saved active one, else LM Studio's default.
    pub fn active_profile(&self) -> &ProviderProfile {
        if let Some(run) = &self.run_provider {
            return run;
        }
        self.providers
            .iter()
            .find(|p| p.name == self.active_provider)
            .or_else(|| self.providers.first())
            .unwrap_or_else(|| default_profile())
    }

    /// Whether the run can already start on its own: a server to talk to and a
    /// model named. Used to skip the setup wizard: someone who passed
    /// `--url` and `--model`, or who has both in the environment, has already
    /// answered every question the wizard would ask, and being asked them again
    /// is the wizard insisting on being noticed rather than on being needed.
    pub fn is_ready_to_run(&self, env: impl Fn(&str) -> Option<String>) -> bool {
        let profile = self.active_profile();
        if profile.url.trim().is_empty() || profile.model.trim().is_empty() {
            return false;
        }
        // A local server needs no key at all; anything else needs one.
        if !crate::permissions::url_host(&profile.url).is_some_and(|h| crate::permissions::is_local_host(&h)) {
            return profile.resolve_key(env).0.is_some();
        }
        true
    }

    /// Where a new model or key goes. With nothing saved yet, the default
    /// provider is saved first, as the one they belong to.
    pub fn active_profile_mut(&mut self) -> &mut ProviderProfile {
        match self.run_provider {
            Some(ref mut run) => run,
            None => {
                if self.providers.is_empty() {
                    self.providers.push(default_profile().clone());
                }
                let i = self.providers.iter().position(|p| p.name == self.active_provider).unwrap_or(0);
                self.active_provider = self.providers[i].name.clone();
                &mut self.providers[i]
            }
        }
    }

    /// The active provider's server, protocol and key.
    pub fn endpoint(&self) -> Endpoint {
        self.active_profile().endpoint()
    }

    pub fn profile(&self, name: &str) -> Option<&ProviderProfile> {
        self.providers.iter().find(|p| p.name == name)
    }

    /// Makes a saved provider the active one; `false` when none has that name.
    pub fn activate(&mut self, name: &str) -> bool {
        if self.profile(name).is_none() {
            return false;
        }
        self.active_provider = name.to_string();
        self.run_provider = None;
        true
    }

    /// `base`, or `base 2`, `base 3`… if a saved provider already has it.
    pub fn unique_name(&self, base: &str) -> String {
        let base = base.trim();
        let base = if base.is_empty() { "Provider" } else { base };
        (1..)
            .map(|n| if n == 1 { base.to_string() } else { format!("{base} {n}") })
            .find(|name| self.profile(name).is_none())
            .unwrap_or_else(|| base.to_string())
    }

    /// Saved over the provider for the same server, whose name it keeps, or
    /// beside the others under a name of its own. Either way it becomes the
    /// active one. Returns its name.
    pub fn save_provider(&mut self, mut profile: ProviderProfile) -> String {
        let name = match self.providers.iter_mut().find(|p| p.same_server(&profile)) {
            Some(existing) => {
                existing.protocol = profile.protocol;
                existing.url = profile.url;
                existing.api_key = profile.api_key;
                existing.model = profile.model;
                existing.context_window = profile.context_window;
                existing.user_agent = profile.user_agent;
                existing.name.clone()
            }
            None => {
                profile.name = self.unique_name(&profile.name);
                let name = profile.name.clone();
                self.providers.push(profile);
                name
            }
        };
        self.activate(&name);
        name
    }

    /// Puts `profile` where `original` was. Refused when its name is taken
    /// by another provider or blank.
    pub fn replace_provider(&mut self, original: &str, profile: ProviderProfile) -> Result<(), String> {
        let name = profile.name.trim().to_string();
        if name.is_empty() {
            return Err("A provider needs a name".to_string());
        }
        if name != original && self.profile(&name).is_some() {
            return Err(format!("There is already a provider called {name}"));
        }
        if profile.url.trim().is_empty() {
            return Err("A provider needs an address".to_string());
        }
        let Some(i) = self.providers.iter().position(|p| p.name == original) else {
            return Err(format!("No provider called {original}"));
        };
        if self.active_provider == original {
            self.active_provider = name.clone();
        }
        self.providers[i] = ProviderProfile { name, ..profile };
        Ok(())
    }

    /// The active one hands over to the first that remains.
    pub fn remove_provider(&mut self, name: &str) -> bool {
        let before = self.providers.len();
        self.providers.retain(|p| p.name != name);
        if self.active_provider == name {
            self.active_provider = self.providers.first().map(|p| p.name.clone()).unwrap_or_default();
        }
        self.providers.len() != before
    }

    /// `--url`: this run talks to `url` and saves nothing about it. A saved
    /// provider at that address lends its name, key and model.
    pub fn use_url_for_this_run(&mut self, url: &str) {
        let wanted = ProviderProfile::from_url(url);
        let saved = self.providers.iter().find(|p| normalize_url(&p.url) == normalize_url(&wanted.url)).cloned();
        self.run_provider = Some(saved.unwrap_or(wanted));
    }

    pub fn default_path() -> Option<PathBuf> {
        if let Ok(custom) = std::env::var("FLASHAGENT_CONFIG_PATH") {
            if !custom.trim().is_empty() {
                return Some(PathBuf::from(custom));
            }
        }
        // Test binaries must never read or overwrite the real config.
        if crate::paths::is_test_runner() {
            return Some(std::env::temp_dir().join(format!(
                "flashagent_test_runner_config_{}.json",
                std::process::id()
            )));
        }
        std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .ok()
            .map(|h| PathBuf::from(h).join(".flashagent").join("config.json"))
    }

    /// Default when missing or invalid; a file that is not text is said so.
    pub fn load() -> Self {
        match Self::default_path() {
            Some(path) if path.exists() => Self::load_file(&path),
            _ => Self::default(),
        }
    }

    /// Reads one file, and keeps a copy of it as it was when it cannot be read
    /// as a config: the first save writes a default over it, and a typo is
    /// cheaper to fix in the original than to reconstruct by hand.
    fn load_file(path: &std::path::Path) -> Self {
        if let Some(content) = std::fs::read(path).ok().and_then(|bytes| decode_text(&bytes)) {
            let (cfg, rejected) = Self::from_json_str(&content);
            let mut cfg = cfg;
            cfg.loaded_text = Some(content.clone());
            if rejected.iter().any(|field| field == "the file (it is not valid JSON)") {
                Self::keep_a_copy_of(path);
            }
            for field in &rejected {
                eprintln!(
                    "Warning: {} in {} is not valid; using the default for it. \
                     Every other setting was kept.",
                    field,
                    path.display()
                );
            }
            return cfg;
        }
        Self::keep_a_copy_of(path);
        eprintln!("Warning: {} could not be read as text; using the default settings.", path.display());
        Self::default()
    }

    /// The file as it was, beside itself. Best effort: a copy that cannot be
    /// written must not stop the app from starting.
    fn keep_a_copy_of(path: &std::path::Path) {
        if let Ok(bytes) = std::fs::read(path) {
            let _ = crate::paths::write_atomic_private(&path.with_extension("json.broken"), &bytes);
        }
    }

    /// One bad field must not cost the other thirty: failing fields fall back to
    /// their default and are named in the returned list. Only a file that is not
    /// a JSON object is a total loss.
    pub fn from_json_str(content: &str) -> (Self, Vec<String>) {
        let Ok(serde_json::Value::Object(mut user)) = serde_json::from_str::<serde_json::Value>(content)
        else {
            return (Self::default(), vec!["the file (it is not valid JSON)".to_string()]);
        };
        migrate_single_backend(&mut user);
        let mut rejected = Vec::new();
        check_theme_palettes(&mut user, &mut rejected);
        if let Ok(cfg) = serde_json::from_value::<Self>(serde_json::Value::Object(user.clone())) {
            return (cfg.normalised(), rejected);
        }

        // Put fields back one at a time onto the defaults; whatever does not survive
        // a round-trip is broken.
        let mut base = match serde_json::to_value(Self::default()) {
            Ok(serde_json::Value::Object(map)) => map,
            _ => return (Self::default(), vec!["the file".to_string()]),
        };
        for (key, value) in user {
            // Unknown keys are dropped by serde; only known ones are worth reporting.
            if !base.contains_key(&key) {
                continue;
            }
            let previous = base.insert(key.clone(), value);
            if serde_json::from_value::<Self>(serde_json::Value::Object(base.clone())).is_err() {
                if let Some(old) = previous {
                    base.insert(key.clone(), old);
                }
                rejected.push(key);
            }
        }

        let cfg = serde_json::from_value::<Self>(serde_json::Value::Object(base))
            .unwrap_or_default();
        (cfg.normalised(), rejected)
    }

    fn normalised(mut self) -> Self {
        if self.thinking_effort == "default" || self.thinking_effort.is_empty() {
            self.thinking_effort = "auto".to_string();
        }
        // 90 was what every config shipped with, not a choice, and it is wrong at
        // both ends of the window range, so it becomes "choose by the window". Any
        // other number was picked by hand and is kept.
        if self.context_compact_threshold == 90 {
            self.context_compact_threshold = 0;
        }
        // A provider is chosen by its name, so two may not share one.
        for i in 1..self.providers.len() {
            if self.providers[..i].iter().any(|p| p.name == self.providers[i].name) {
                let base = self.providers[i].name.clone();
                let name = (2..).map(|n| format!("{base} {n}")).find(|n| !self.providers.iter().any(|p| p.name == *n)).unwrap_or(base);
                self.providers[i].name = name;
            }
        }
        if self.profile(&self.active_provider).is_none() {
            self.active_provider = self.providers.first().map(|p| p.name.clone()).unwrap_or_default();
        }
        if self.orchestrator.escalation_error_threshold == 0 {
            self.orchestrator.escalation_error_threshold = 4;
        }
        let mut seen_presets = std::collections::HashSet::new();
        self.orchestrator.presets = std::mem::take(&mut self.orchestrator.presets)
            .into_iter()
            .map(OrchestratorPreset::normalised)
            .filter(|p| !p.name.is_empty() && seen_presets.insert(p.name.to_ascii_lowercase()))
            .collect();
        self.active_orchestrator = self
            .active_orchestrator
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .and_then(|name| {
                self.orchestrator
                    .presets
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(name))
                    .map(|p| p.name.clone())
            });
        let mut seen_subagents = std::collections::HashSet::new();
        self.subagents = std::mem::take(&mut self.subagents)
            .into_iter()
            .map(SubagentProfile::normalised)
            .filter(|s| !s.name.is_empty() && seen_subagents.insert(s.name.to_ascii_lowercase()))
            .collect();
        if let Some(name) = self.active_theme_palette.take() {
            if let Some((name, palette)) = self.theme_palettes.iter().find(|(key, _)| key.eq_ignore_ascii_case(&name)) {
                self.color_theme = palette.base;
                self.active_theme_palette = Some(name.clone());
            }
        }
        self
    }

    pub fn orchestrator_preset(&self, name: &str) -> Option<&OrchestratorPreset> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return None;
        }
        self.orchestrator
            .presets
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(trimmed))
    }

    pub fn active_orchestrator_preset(&self) -> Option<&OrchestratorPreset> {
        self.active_orchestrator
            .as_deref()
            .and_then(|name| self.orchestrator_preset(name))
    }

    pub fn save_orchestrator_preset(&mut self, preset: OrchestratorPreset) {
        let preset = preset.normalised();
        if preset.name.is_empty() {
            return;
        }
        if let Some(existing) = self
            .orchestrator
            .presets
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(&preset.name))
        {
            *existing = preset;
        } else {
            self.orchestrator.presets.push(preset);
        }
    }

    pub fn delete_orchestrator_preset(&mut self, name: &str) -> bool {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return false;
        }
        let before = self.orchestrator.presets.len();
        self.orchestrator
            .presets
            .retain(|p| !p.name.eq_ignore_ascii_case(trimmed));
        let removed = self.orchestrator.presets.len() != before;
        if removed
            && self
                .active_orchestrator
                .as_deref()
                .is_some_and(|active| active.eq_ignore_ascii_case(trimmed))
        {
            self.active_orchestrator = None;
        }
        removed
    }

    pub fn subagent_profile(&self, name: &str) -> Option<&SubagentProfile> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return None;
        }
        self.subagents
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(trimmed))
    }

    pub fn save_subagent_profile(&mut self, profile: SubagentProfile) {
        let profile = profile.normalised();
        if profile.name.is_empty() {
            return;
        }
        if let Some(existing) = self
            .subagents
            .iter_mut()
            .find(|s| s.name.eq_ignore_ascii_case(&profile.name))
        {
            *existing = profile;
        } else {
            self.subagents.push(profile);
        }
    }

    pub fn delete_subagent_profile(&mut self, name: &str) -> bool {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return false;
        }
        let before = self.subagents.len();
        self.subagents
            .retain(|s| !s.name.eq_ignore_ascii_case(trimmed));
        self.subagents.len() != before
    }

    /// Resolves a provider profile and `Endpoint` for a role/custom model spec.
    /// Empty `role.provider` falls back to `self.active_profile()`.
    pub fn endpoint_for_role(&self, role: &RoleModelSpec) -> Option<(ProviderProfile, Endpoint)> {
        let provider_name = role.provider.trim();
        let mut profile = if provider_name.is_empty()
            || self.active_profile().name.eq_ignore_ascii_case(provider_name)
        {
            self.active_profile().clone()
        } else {
            self.providers
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(provider_name))?
                .clone()
        };
        let model = role.model.trim();
        if !model.is_empty() {
            profile.model = model.to_string();
        }
        if role.context_window.is_some() {
            profile.context_window = role.context_window;
        }
        let endpoint = profile.endpoint();
        Some((profile, endpoint))
    }

    pub fn is_directory_trusted(&self, dir: &Path) -> bool {
        let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        self.trusted_directories.iter().any(|d| {
            let d_canon = std::fs::canonicalize(d).unwrap_or_else(|_| d.clone());
            d_canon == canon
        })
    }

    /// Whether the owner already allowed this server, in this folder, to run
    /// this command.
    ///
    /// The command is part of the answer: a config that changed what it runs
    /// is a different program, and it is asked about again.
    pub fn is_mcp_server_trusted(&self, dir: &Path, name: &str, command: &str) -> bool {
        let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        self.trusted_mcp_servers.iter().any(|t| {
            let d_canon = std::fs::canonicalize(&t.directory).unwrap_or_else(|_| t.directory.clone());
            d_canon == canon && t.name == name && t.command == command
        })
    }

    /// Remembers that the owner allowed this server to run.
    pub fn trust_mcp_server(&mut self, dir: &Path, name: &str, command: &str) {
        let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        if self.is_mcp_server_trusted(&canon, name, command) {
            return;
        }
        self.trusted_mcp_servers.push(TrustedMcpServer {
            directory: canon,
            name: name.to_string(),
            command: command.to_string(),
        });
    }

    /// Forgets an allowed server: the folder it was allowed in is given, and
    /// the server may be left running for this session.
    ///
    /// Returns whether there was anything to take back, so that a panel can
    /// say so instead of pretending it worked.
    pub fn forget_mcp_server(&mut self, dir: &Path, name: &str) -> bool {
        let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let before = self.trusted_mcp_servers.len();
        self.trusted_mcp_servers.retain(|t| {
            let d_canon = std::fs::canonicalize(&t.directory).unwrap_or_else(|_| t.directory.clone());
            !(d_canon == canon && t.name == name)
        });
        self.trusted_mcp_servers.len() != before
    }

    /// The servers the owner has allowed in this folder, with the command each
    /// was allowed to run.
    ///
    /// A panel that shows what is trusted needs this: an owner who trusted a
    /// server can only take the trust back if the trusted servers can be
    /// listed.
    pub fn mcp_servers_trusted_in(&self, dir: &Path) -> Vec<&TrustedMcpServer> {
        let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        self.trusted_mcp_servers
            .iter()
            .filter(|t| {
                let d_canon = std::fs::canonicalize(&t.directory).unwrap_or_else(|_| t.directory.clone());
                d_canon == canon
            })
            .collect()
    }

    pub fn trust_directory(&mut self, dir: &Path) {
        let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        if !self.is_directory_trusted(&canon) {
            self.trusted_directories.push(canon);
        }
    }

    pub fn save(&mut self) -> Result<(), std::io::Error> {
        match Self::default_path() {
            Some(path) => self.save_to(&path),
            // Reported as a failure: a caller that ignores the error would
            // otherwise believe a setting was kept when no file was written.
            None => Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no home directory, so there is nowhere to save the config",
            )),
        }
    }

    pub fn save_to(&mut self, path: &Path) -> Result<(), std::io::Error> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let invalid = |e: serde_json::Error| std::io::Error::new(std::io::ErrorKind::InvalidData, e);
        let mut value = serde_json::to_value(&*self).map_err(invalid)?;
        if let (Some(map), Some((url, key, model))) = (value.as_object_mut(), self.legacy_backend()) {
            map.insert("backend_url".into(), url.into());
            map.insert("model".into(), model.into());
            if let Some(key) = key {
                map.insert("api_key".into(), key.into());
            }
        }
        // Remember this instance's own serialized baseline before merging disk
        // changes so subsequent saves only diff fields this instance modified
        // and never clobber concurrent edits from another window.
        let baseline = serde_json::to_string_pretty(&value).map_err(invalid)?;
        value = merge_onto_disk(value, self.loaded_text.as_deref(), path);
        let json = serde_json::to_string_pretty(&value).map_err(invalid)?;
        // Written beside the file and renamed over it: a half-written config reads
        // as no config and sends the user back through the setup wizard.
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        // The file holds API keys: another account on the machine must not read
        // it. Set on the temp file, so it is never briefly readable at the
        // final name.
        let written = crate::paths::write_private(&tmp, json.as_bytes());
        let result = written.and_then(|_| std::fs::rename(&tmp, path));
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
            return result;
        }
        // The rename is only durable once the folder has taken it: a crash in
        // between leaves the previous config, which silently loses the setting
        // the user just changed.
        if let Some(parent) = path.parent() {
            if let Ok(dir) = std::fs::File::open(if parent.as_os_str().is_empty() { Path::new(".") } else { parent }) {
                let _ = dir.sync_all();
            }
        }
        self.loaded_text = Some(baseline);
        Ok(())
    }

    /// What a build from before providers reads (`backend_url`, `api_key`,
    /// `model`), written beside `providers` so going back to one keeps a
    /// working server. It spoke only the OpenAI protocol: the saved provider
    /// in use if that can be reached through it, else the first that can.
    /// Never read back: `providers` wins.
    fn legacy_backend(&self) -> Option<(String, Option<String>, String)> {
        let openai_url = |p: &ProviderProfile| match p.protocol {
            ApiProtocol::OpenAi => Some(p.url.clone()),
            ApiProtocol::Ollama => Some(format!("{}/v1", p.url.trim_end_matches("/api"))),
            ApiProtocol::Gemini => Some(format!("{}/openai", p.url)),
            ApiProtocol::Anthropic => None,
        };
        let active = self.providers.iter().find(|p| p.name == self.active_provider);
        active
            .into_iter()
            .chain(&self.providers)
            .find_map(|p| openai_url(p).map(|url| (url, p.api_key.clone(), p.model.clone())))
    }

    pub fn load_from(path: &Path) -> Result<Self, std::io::Error> {
        let content = std::fs::read_to_string(path)?;
        if !matches!(serde_json::from_str(&content), Ok(serde_json::Value::Object(_))) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "not a JSON object"));
        }
        let mut cfg = Self::from_json_str(&content).0;
        cfg.loaded_text = Some(content);
        Ok(cfg)
    }
}

fn default_prompt_detail() -> String {
    "auto".to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn saving_replaces_the_config_whole_and_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = AppConfig::default();
        cfg.save_to(&path).unwrap();
        cfg.active_profile_mut().url = "http://second/v1".into();
        cfg.save_to(&path).unwrap();
        assert_eq!(AppConfig::load_from(&path).unwrap().active_profile().url, "http://second/v1");
        let files: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(files.len(), 1, "a temporary file was left behind: {files:?}");
    }

    #[cfg(unix)]
    #[test]
    fn the_config_holding_api_keys_is_not_readable_by_another_account() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        // A file that was already there with open permissions: replacing its
        // contents must not leave them.
        std::fs::write(&path, "{}").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        two_providers().save_to(&path).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let files: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(files.len(), 1, "a temporary file was left behind: {files:?}");
    }

    /// A save that goes nowhere must say so, not report success: the callers that
    /// ignore the error would otherwise leave the user believing a setting was kept.
    #[test]
    fn a_config_that_cannot_be_written_reports_why() {
        let dir = tempfile::tempdir().unwrap();
        // A file where the folder should be.
        let blocked = dir.path().join("home");
        std::fs::write(&blocked, "").unwrap();
        let err = AppConfig::default().save_to(&blocked.join("config.json")).unwrap_err();
        assert!(matches!(err.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::AlreadyExists), "{err}");
        let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 1, "a temporary file was left behind: {left:?}");
    }

    fn two_providers() -> AppConfig {
        let mut cfg = AppConfig::default();
        let mut local = ProviderProfile::new("Home", ApiProtocol::OpenAi, "http://on-disk/v1");
        local.model = "local-model".into();
        cfg.save_provider(local);
        let mut cloud = ProviderProfile::new("Cloud", ApiProtocol::Anthropic, "https://api.anthropic.com");
        cloud.api_key = Some("sk-ant-saved".into());
        cfg.save_provider(cloud);
        cfg.activate("Home");
        cfg
    }

    #[test]
    fn the_agent_router_preset_presents_itself_as_a_client_the_gateway_accepts() {
        // The gateway refuses every client it does not know, before the key;
        // the preset carries the name of one it does.
        let preset = BackendPreset::all().iter().find(|p| p.name == "AgentRouter").unwrap();
        assert_eq!(preset.user_agent, Some("opencode/1.0.0"));
        let profile = ProviderProfile::from_preset(preset);
        assert_eq!(profile.user_agent.as_deref(), Some("opencode/1.0.0"));
        assert_eq!(profile.endpoint().user_agent.as_deref(), Some("opencode/1.0.0"));
    }

    #[test]
    fn a_run_that_already_knows_where_to_go_is_not_asked_again() {
        fn no_env(_: &str) -> Option<String> {
            None
        }
        let none = no_env;
        let with = |url: &str, model: &str| AppConfig {
            setup_completed: false,
            providers: vec![ProviderProfile {
                name: "P".into(),
                protocol: ApiProtocol::OpenAi,
                url: url.into(),
                api_key: None,
                model: model.into(),
                context_window: None,
                user_agent: Some("opencode/1.0.0".into()),
            }],
            ..AppConfig::default()
        };
        // The provider's User-Agent rides its endpoint, wherever the key came from.
        assert_eq!(with("http://x", "m").endpoint().user_agent.as_deref(), Some("opencode/1.0.0"));
        let cfg = with("", "");
        assert!(!cfg.is_ready_to_run(none), "nothing is known yet: the wizard has a job");

        // --url plus a key from the environment: every question already answered.
        let ready = with("https://openrouter.ai/api/v1", "stealth/space-bunny-alpha");
        assert!(!ready.is_ready_to_run(none), "a cloud run with no key anywhere is not ready");
        assert!(
            ready.is_ready_to_run(|k| (k == "OPENROUTER_API_KEY").then(|| "sk".into())),
            "--url, --model and the key: nothing left to ask"
        );

        // A local server needs no key, only a model.
        assert!(with("http://localhost:1234/v1", "qwen3").is_ready_to_run(none), "a local model is served without a key");
        assert!(
            !with("http://localhost:1234/v1", "").is_ready_to_run(none),
            "a server with no model named still needs a choice"
        );
    }

    #[test]
    fn a_url_given_for_one_run_is_not_saved_but_one_chosen_later_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = two_providers();
        cfg.use_url_for_this_run("http://cli:9000/v1");
        assert_eq!(cfg.active_profile().url, "http://cli:9000/v1");
        assert_eq!(cfg.active_profile().model, "", "the run's server picks its own model");
        cfg.active_profile_mut().model = "cli-model".into();
        cfg.save_to(&path).unwrap();
        let loaded = AppConfig::load_from(&path).unwrap();
        assert_eq!(loaded.providers, two_providers().providers, "nothing about the one-run server was saved");
        assert_eq!(loaded.active_profile().name, "Home");

        assert!(cfg.activate("Cloud"));
        cfg.save_to(&path).unwrap();
        assert_eq!(AppConfig::load_from(&path).unwrap().active_profile().name, "Cloud");
        assert!(cfg.run_provider.is_none(), "choosing a saved provider ends the one-run server");
    }

    #[test]
    fn a_url_given_for_one_run_at_a_saved_providers_address_borrows_its_key_and_model() {
        let mut cfg = two_providers();
        cfg.use_url_for_this_run("HTTPS://API.ANTHROPIC.COM/");
        let run = cfg.active_profile();
        assert_eq!((run.name.as_str(), run.protocol, run.api_key.as_deref()), ("Cloud", ApiProtocol::Anthropic, Some("sk-ant-saved")));
    }

    #[test]
    fn every_single_server_config_of_an_older_build_becomes_one_provider_named_after_its_preset() {
        for preset in BackendPreset::all() {
            let old = serde_json::json!({ "backend_url": preset.url, "api_key": "sk-old", "model": "old-model", "setup_completed": true });
            let (cfg, rejected) = AppConfig::from_json_str(&old.to_string());
            assert!(rejected.is_empty(), "{}: {rejected:?}", preset.name);
            assert_eq!(cfg.providers.len(), 1, "{}", preset.name);
            let p = cfg.active_profile();
            // Two presets can share an address; the first one names it.
            assert_eq!(p.name, BackendPreset::for_url(preset.url).unwrap().name);
            assert_eq!((p.url.as_str(), p.protocol), (preset.url, preset.protocol), "{}", preset.name);
            assert_eq!((p.api_key.as_deref(), p.model.as_str()), (Some("sk-old"), "old-model"), "{}", preset.name);
            assert_eq!(cfg.active_provider, p.name);
            assert!(cfg.setup_completed);
        }
    }

    #[test]
    fn an_older_config_keeps_the_protocol_its_address_was_spoken_to_with() {
        for (url, name, protocol) in [
            ("http://localhost:11434/v1", "Ollama", ApiProtocol::OpenAi),
            ("https://generativelanguage.googleapis.com/v1beta/openai", "Gemini", ApiProtocol::OpenAi),
            ("http://192.168.1.50:5000/v1/", "Default", ApiProtocol::OpenAi),
            ("http://gpu-box:1234/v1", "Default", ApiProtocol::OpenAi),
        ] {
            let (cfg, rejected) = AppConfig::from_json_str(&serde_json::json!({ "backend_url": url, "model": "m" }).to_string());
            assert!(rejected.is_empty(), "{url}: {rejected:?}");
            let p = cfg.active_profile();
            assert_eq!((p.name.as_str(), p.protocol, p.url.as_str()), (name, protocol, url.trim_end_matches('/')), "{url}");
            assert_eq!(p.api_key, None);
        }
    }

    #[test]
    fn an_older_config_that_named_only_a_model_keeps_it_on_the_default_server() {
        let (cfg, _) = AppConfig::from_json_str(r#"{"model":"kept"}"#);
        assert_eq!(cfg.active_profile().name, "LM Studio");
        assert_eq!(cfg.active_profile().model, "kept");
        let (fresh, _) = AppConfig::from_json_str("{}");
        assert!(fresh.providers.is_empty(), "nothing was chosen, so nothing is saved");
        assert_eq!(fresh.active_profile().url, "http://localhost:1234/v1");
    }

    #[test]
    fn an_older_build_gets_a_server_it_can_speak_to() {
        let mut cfg = AppConfig::default();
        let mut claude = ProviderProfile::new("Anthropic", ApiProtocol::Anthropic, "https://api.anthropic.com");
        claude.api_key = Some("sk-ant".into());
        let mut ollama = ProviderProfile::new("Ollama", ApiProtocol::Ollama, "http://localhost:11434");
        ollama.model = "qwen3".into();
        cfg.providers = vec![claude, ollama];
        cfg.active_provider = "Anthropic".into();
        assert_eq!(
            cfg.legacy_backend(),
            Some(("http://localhost:11434/v1".into(), None, "qwen3".into())),
            "Anthropic's own API meant nothing to it; Ollama's /v1 did"
        );
        cfg.providers.push(ProviderProfile::new("Gemini", ApiProtocol::Gemini, "https://generativelanguage.googleapis.com/v1beta"));
        cfg.active_provider = "Gemini".into();
        assert_eq!(cfg.legacy_backend().unwrap().0, "https://generativelanguage.googleapis.com/v1beta/openai");
        cfg.providers.retain(|p| p.protocol == ApiProtocol::Anthropic);
        assert_eq!(cfg.legacy_backend(), None);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut ollama = ProviderProfile::new("Ollama", ApiProtocol::Ollama, "http://localhost:11434");
        ollama.context_window = Some(65_536);
        cfg.providers = vec![ollama];
        cfg.active_provider = "Ollama".into();
        cfg.save_to(&path).unwrap();
        let loaded = AppConfig::load_from(&path).unwrap();
        assert_eq!(loaded.providers, cfg.providers, "the old fields are not read back: providers win");
        assert_eq!(loaded.active_profile().endpoint().context_window, Some(65_536));
    }

    #[test]
    fn the_old_fields_are_not_read_once_there_are_providers() {
        let json = serde_json::json!({
            "backend_url": "http://stale/v1",
            "model": "stale",
            "providers": [ { "name": "Home", "protocol": "openai", "url": "http://home/v1", "model": "fresh" } ],
            "active_provider": "Home"
        });
        let (cfg, rejected) = AppConfig::from_json_str(&json.to_string());
        assert!(rejected.is_empty(), "{rejected:?}");
        assert_eq!(cfg.providers.len(), 1);
        assert_eq!(cfg.active_profile().model, "fresh");
    }

    #[test]
    fn providers_survive_a_save_and_load_and_keys_stay_where_they_were_put() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = two_providers();
        cfg.providers[0].user_agent = Some("flashagent/test-provider".into());
        cfg.save_to(&path).unwrap();
        let loaded = AppConfig::load_from(&path).unwrap();
        assert_eq!(loaded.providers, cfg.providers);
        assert_eq!(loaded.active_provider, "Home");
        let text = std::fs::read_to_string(&path).unwrap();
        let on_disk: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(on_disk["backend_url"], "http://on-disk/v1", "an older build finds the server in use: {text}");
        assert_eq!(on_disk["model"], cfg.active_profile().model.as_str());
        assert_eq!(text.matches("\"api_key\"").count(), 1, "only the provider that has a key saves one: {text}");
        assert!(text.contains("\"protocol\": \"anthropic\""), "{text}");
    }

    #[test]
    fn a_garbled_provider_costs_only_itself() {
        let json = serde_json::json!({
            "model": "ignored, providers are there",
            "providers": [
                { "name": "Good", "protocol": "openai", "url": "http://good/v1" },
                { "name": "No address" },
                "not a provider",
                { "name": "Odd", "protocol": "Open AI-compatible", "url": "http://odd/v1", "model": 5, "api_key": "  " },
                { "url": "https://api.anthropic.com", "protocol": "klingon" }
            ],
            "active_provider": 7,
            "temperature": 0.25
        });
        let (cfg, rejected) = AppConfig::from_json_str(&json.to_string());
        assert_eq!(rejected, ["active_provider"]);
        assert_eq!(cfg.temperature, 0.25);
        let names: Vec<&str> = cfg.providers.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Good", "Odd", "Anthropic"]);
        assert_eq!((cfg.providers[1].protocol, cfg.providers[1].model.as_str(), cfg.providers[1].api_key.as_deref()), (ApiProtocol::OpenAi, "", None));
        assert_eq!(cfg.providers[2].protocol, ApiProtocol::Anthropic, "an unreadable protocol is read from the address");
        assert_eq!(cfg.active_profile().name, "Good", "the first when the active one names none");
    }

    #[test]
    fn two_providers_never_share_a_name() {
        let json = r#"{"providers":[{"name":"Box","url":"http://a/v1"},{"name":"Box","url":"http://b/v1"}],"active_provider":"Box"}"#;
        let (cfg, _) = AppConfig::from_json_str(json);
        let names: Vec<&str> = cfg.providers.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Box", "Box 2"]);
        assert_eq!(cfg.active_profile().url, "http://a/v1");
    }

    #[test]
    fn saving_a_provider_for_a_saved_server_updates_it_instead_of_adding_another() {
        let mut cfg = two_providers();
        let mut again = ProviderProfile::from_preset(BackendPreset::for_url("https://api.anthropic.com").unwrap());
        again.url = "https://API.anthropic.com/".into();
        again.model = "claude-new".into();
        assert_eq!(cfg.save_provider(again), "Cloud", "it keeps the name it was saved under");
        assert_eq!(cfg.providers.len(), 2);
        assert_eq!(cfg.active_profile().model, "claude-new");
        assert_eq!(cfg.active_profile().api_key, None, "the key given now replaces the old one");

        let other = ProviderProfile::new("Home", ApiProtocol::Ollama, "http://on-disk/v1");
        assert_eq!(cfg.save_provider(other), "Home 2", "another protocol at the same address is another provider");
        assert_eq!(cfg.providers.len(), 3);
    }

    #[test]
    fn a_provider_is_renamed_only_to_a_free_name_and_removing_the_active_one_hands_over() {
        let mut cfg = two_providers();
        let mut renamed = cfg.profile("Home").unwrap().clone();
        renamed.name = "Cloud".into();
        assert!(cfg.replace_provider("Home", renamed.clone()).is_err());
        renamed.name = "  ".into();
        assert!(cfg.replace_provider("Home", renamed.clone()).is_err());
        renamed.name = "Desk".into();
        cfg.replace_provider("Home", renamed).unwrap();
        assert_eq!(cfg.active_provider, "Desk", "the active one follows its new name");

        assert!(cfg.remove_provider("Desk"));
        assert_eq!(cfg.active_profile().name, "Cloud");
        assert!(!cfg.remove_provider("Desk"));
    }

    #[test]
    fn a_key_comes_from_the_provider_then_its_variable_then_flashagent_api_key() {
        let env = |vars: &'static [(&'static str, &'static str)]| move |name: &str| vars.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string());
        let all: &[(&str, &str)] = &[
            ("ANTHROPIC_API_KEY", "from-anthropic"),
            ("GEMINI_API_KEY", "from-gemini"),
            ("GOOGLE_API_KEY", "from-google"),
            ("OPENROUTER_API_KEY", "from-openrouter"),
            ("FLASHAGENT_API_KEY", "from-flashagent"),
        ];
        let preset = |name: &str| ProviderProfile::from_preset(BackendPreset::all().iter().find(|p| p.name == name).unwrap());

        let mut saved = preset("Anthropic");
        saved.api_key = Some("from-profile".into());
        assert_eq!(saved.resolve_key(env(all)), (Some("from-profile".into()), KeySource::Saved));
        saved.api_key = Some("   ".into());
        assert_eq!(saved.resolve_key(env(all)), (Some("from-anthropic".into()), KeySource::Env("ANTHROPIC_API_KEY")), "a blank key is no key");

        assert_eq!(preset("Gemini").resolve_key(env(all)).1, KeySource::Env("GEMINI_API_KEY"));
        assert_eq!(preset("Gemini").resolve_key(env(&[("GOOGLE_API_KEY", "g"), ("FLASHAGENT_API_KEY", "f")])).1, KeySource::Env("GOOGLE_API_KEY"));
        assert_eq!(preset("OpenRouter").resolve_key(env(all)).1, KeySource::Env("OPENROUTER_API_KEY"));
        assert_eq!(preset("OpenAI").resolve_key(env(all)).1, KeySource::Env("FLASHAGENT_API_KEY"), "no OPENAI_API_KEY set");
        assert_eq!(preset("LM Studio").resolve_key(env(all)).1, KeySource::Env("FLASHAGENT_API_KEY"));
        assert_eq!(preset("LM Studio").resolve_key(env(&[("ANTHROPIC_API_KEY", "a")])), (None, KeySource::None));
        assert_eq!(preset("DeepSeek").resolve_key(env(&[("DEEPSEEK_API_KEY", " ")])), (None, KeySource::None), "a blank variable is no key");

        // A hand-typed address of a known host, and a protocol alone, still find theirs.
        let typed = ProviderProfile::from_url("https://openrouter.ai/api/v1/");
        assert_eq!(typed.key_env(), ["OPENROUTER_API_KEY"]);
        let proxy = ProviderProfile::new("Proxy", ApiProtocol::Anthropic, "http://claude-proxy:8080");
        assert_eq!(proxy.resolve_key(env(all)).1, KeySource::Env("ANTHROPIC_API_KEY"));
    }

    #[test]
    fn every_preset_has_an_address_that_parses_and_the_protocol_that_address_implies() {
        let mut names = std::collections::HashSet::new();
        for p in BackendPreset::all() {
            assert!(names.insert(p.name), "{} is listed twice", p.name);
            let (scheme, rest) = p.url.split_once("://").unwrap_or_else(|| panic!("{}: {}", p.name, p.url));
            let host = rest.split('/').next().unwrap_or_default();
            assert!(!host.is_empty() && !host.contains(' '), "{}: {}", p.name, p.url);
            assert_eq!(normalize_url(p.url), p.url, "{}: written as it is compared", p.name);
            assert_eq!(ApiProtocol::detect(p.url), p.protocol, "{}: a custom address typed the same way would speak another protocol", p.name);
            if p.is_local() {
                assert!(scheme == "http" && host.starts_with("localhost:"), "{}: {}", p.name, p.url);
            } else {
                assert!(scheme == "https", "{}: a key must not travel in the clear", p.name);
                assert_eq!(ProviderProfile::from_preset(p).key_env(), p.key_env, "{}", p.name);
            }
            assert_eq!(ProviderProfile::from_url(p.url).name, BackendPreset::for_url(p.url).unwrap().name);
        }
        let protocols: std::collections::HashSet<_> = BackendPreset::all().iter().map(|p| p.protocol).collect();
        assert_eq!(protocols.len(), ApiProtocol::ALL.len(), "every protocol is one pick away");
    }

    #[test]
    fn a_hand_typed_address_is_named_after_its_server_or_its_host() {
        assert_eq!(ProviderProfile::from_url("http://localhost:11434/v1").name, "Ollama");
        assert_eq!(ProviderProfile::from_url("http://localhost:11434/v1").protocol, ApiProtocol::OpenAi);
        assert_eq!(ProviderProfile::from_url("http://192.168.1.50:8000/v1").name, "192.168.1.50:8000");
        assert_eq!(ProviderProfile::from_url("  ").name, "Custom");
    }

    /// The trust given to an MCP server can be taken back: the owner said yes
    /// once and may say no again.
    ///
    /// The panel that offers this needs the list of what is trusted and a way
    /// to take it back, and both live here.
    #[test]
    fn the_trust_given_to_an_mcp_server_can_be_taken_back() {
        let mut cfg = AppConfig::default();
        let dir = std::env::temp_dir();
        cfg.trust_mcp_server(&dir, "sqlite", "uvx mcp-server-sqlite");
        let trusted = cfg.mcp_servers_trusted_in(&dir);
        assert_eq!(trusted.len(), 1, "the panel has to be able to show what is trusted");
        assert_eq!(trusted[0].name, "sqlite");
        assert!(cfg.forget_mcp_server(&dir, "sqlite"), "there was something to take back");
        assert!(!cfg.is_mcp_server_trusted(&dir, "sqlite", "uvx mcp-server-sqlite"));
        assert!(cfg.mcp_servers_trusted_in(&dir).is_empty());
        assert!(!cfg.forget_mcp_server(&dir, "sqlite"), "there was nothing left to take back");
    }

    /// The channel is spelled once: in the label the owner reads and in the
    /// file it is written to. A second spelling of it, which nobody calls, is
    /// a place for the two to drift apart.
    #[test]
    fn the_update_channel_is_spelled_once() {
        let source = include_str!("config.rs");
        let second = ["fn ", "as_str"].concat();
        assert!(!source.contains(&second), "the channel has a second spelling that nobody calls");
        assert_eq!(serde_json::to_string(&UpdateChannel::Beta).unwrap(), "\"beta\"");
        assert_eq!(serde_json::to_string(&UpdateChannel::Stable).unwrap(), "\"stable\"");
    }

    /// One server, one provider: the same host under two spellings is the
    /// same server, the way a preset is found by its host.
    #[test]
    fn the_same_server_under_two_addresses_is_one_provider() {
        let native = ProviderProfile::new("Ollama", ApiProtocol::Ollama, "http://localhost:11434");
        let openai = ProviderProfile::new("Ollama", ApiProtocol::OpenAi, "http://localhost:11434/v1");
        assert!(native.same_server(&openai), "one Ollama, two spellings of its address");
        assert!(openai.same_server(&native));
        // Another server is another server, whatever it speaks.
        let other = ProviderProfile::new("LM Studio", ApiProtocol::OpenAi, "http://localhost:1234/v1");
        assert!(!native.same_server(&other));
        // And a protocol the address does not speak is the owner's own choice:
        // it makes the profile a provider of its own.
        let anthropic = ProviderProfile::new("Anthropic", ApiProtocol::Anthropic, "https://api.anthropic.com");
        let as_openai = ProviderProfile::new("Anthropic", ApiProtocol::OpenAi, "https://api.anthropic.com");
        assert!(!anthropic.same_server(&as_openai));
    }

    /// A server that moved behind TLS is a different address: saving it again
    /// must keep the https one, not quietly keep talking to the http one.
    #[test]
    fn a_server_that_moved_behind_tls_is_not_the_saved_http_one() {
        let http = ProviderProfile::new("Box", ApiProtocol::OpenAi, "http://192.168.1.10:8000/v1");
        let https = ProviderProfile::new("Box", ApiProtocol::OpenAi, "https://192.168.1.10:8000/v1");
        assert!(!http.same_server(&https), "the same host on another scheme is another address to save");
        assert!(!https.same_server(&http));
    }

    /// A gateway that routes by path serves several providers on one host:
    /// saving the second must not overwrite the first one's key and model.
    #[test]
    fn a_gateway_that_routes_by_path_is_providers_of_its_own() {
        let team_a = ProviderProfile::new("GW", ApiProtocol::OpenAi, "https://gw.example.com/v1/team-a/openai");
        let team_b = ProviderProfile::new("GW", ApiProtocol::OpenAi, "https://gw.example.com/v1/team-b/openai");
        assert!(!team_a.same_server(&team_b), "one host, two endpoints");
        // The same path still is the same provider, however it is spelled.
        let again = ProviderProfile::new("GW", ApiProtocol::OpenAi, "https://gw.example.com/v1/team-a/openai/");
        assert!(team_a.same_server(&again));
    }

    /// The provider that is saved over another one is the one for the same
    /// server: saving the same Ollama twice under two spellings leaves one
    /// provider, not two.
    #[test]
    fn saving_the_same_server_twice_leaves_one_provider() {
        let mut cfg = AppConfig::default();
        cfg.providers.clear();
        let name = cfg.save_provider(ProviderProfile::new("Ollama", ApiProtocol::Ollama, "http://localhost:11434"));
        assert_eq!(cfg.providers.len(), 1);
        let again = cfg.save_provider(ProviderProfile::new("Ollama", ApiProtocol::OpenAi, "http://localhost:11434/v1"));
        assert_eq!(again, name, "the same server keeps its name");
        assert_eq!(cfg.providers.len(), 1, "the same server was saved twice: {:?}", cfg.providers);
    }

    #[test]
    fn stored_values_are_read_whatever_their_case() {
        let (cfg, rejected) = AppConfig::from_json_str(
            r#"{"update_channel":"Beta","permission_mode":"Accept Edits","sampling_preset":"MTP_Coding","web_tools":true}"#,
        );
        assert!(rejected.is_empty(), "{rejected:?}");
        assert_eq!(cfg.update_channel, UpdateChannel::Beta);
        assert_eq!(cfg.permission_mode, crate::PermissionMode::AcceptEdits);
        assert_eq!(cfg.sampling_preset, SamplingPreset::MtpCoding);
    }

    #[test]
    fn web_tools_are_on_even_for_a_config_that_had_opted_out_by_default() {
        // Every earlier config was saved with the old flag set to false.
        let (cfg, rejected) = AppConfig::from_json_str(r#"{"model":"kept","free_search":false}"#);
        assert!(rejected.is_empty(), "{rejected:?}");
        assert!(cfg.web_tools);
        assert!(AppConfig::default().web_tools);
        let (off, _) = AppConfig::from_json_str(r#"{"web_tools":false}"#);
        assert!(!off.web_tools);
    }

    #[test]
    fn goal_limits_are_unlimited_unless_set() {
        let cfg = AppConfig::default();
        assert_eq!((cfg.goal_max_steps, cfg.goal_max_minutes, cfg.goal_max_output_tokens), (None, None, None));
        let (set, rejected) = AppConfig::from_json_str(
            r#"{"goal_max_steps":40,"goal_max_minutes":30,"goal_max_output_tokens":200000}"#,
        );
        assert!(rejected.is_empty(), "{rejected:?}");
        assert_eq!((set.goal_max_steps, set.goal_max_minutes, set.goal_max_output_tokens), (Some(40), Some(30), Some(200_000)));
    }

    #[test]
    fn the_old_shipped_threshold_becomes_the_automatic_one() {
        let (cfg, _) = AppConfig::from_json_str(r#"{"context_compact_threshold":90}"#);
        assert_eq!(cfg.context_compact_threshold, 0, "0 means choose by the window");

        let (chosen, _) = AppConfig::from_json_str(r#"{"context_compact_threshold":60}"#);
        assert_eq!(chosen.context_compact_threshold, 60);
        assert_eq!(AppConfig::default().context_compact_threshold, 0);
    }

    #[test]
    fn one_bad_field_does_not_cost_the_user_the_others() {
        // The old loader dropped the whole file on any error.
        let (cfg, rejected) = AppConfig::from_json_str(
            r#"{"backend_url":"http://localhost:9999/v1","model":"my-model","temperature":0.2,
                "update_channel":"purple","context_warn_threshold":55}"#,
        );
        assert_eq!(rejected, vec!["update_channel".to_string()]);
        assert_eq!(cfg.active_profile().url, "http://localhost:9999/v1");
        assert_eq!(cfg.active_profile().model, "my-model");
        assert_eq!(cfg.context_warn_threshold, 55);
        assert_eq!(
            cfg.update_channel,
            AppConfig::default().update_channel,
            "the broken field falls back to what a fresh config would have"
        );
    }

    #[test]
    fn a_wrongly_typed_field_is_reported_by_name() {
        let (cfg, rejected) = AppConfig::from_json_str(
            r#"{"model":"kept","auto_save_sessions":"yes please","token_budget":"lots"}"#,
        );
        assert_eq!(cfg.active_profile().model, "kept");
        assert!(rejected.contains(&"auto_save_sessions".to_string()), "{rejected:?}");
        assert!(rejected.contains(&"token_budget".to_string()), "{rejected:?}");
    }

    #[test]
    fn a_provider_name_never_carries_the_password_from_its_url() {
        assert_eq!(host_of("https://user:secret@api.openai.com/v1"), Some("api.openai.com".to_string()));
        assert_eq!(host_of("http://localhost:1234/v1"), Some("localhost:1234".to_string()));
    }

    #[test]
    fn a_file_that_is_not_json_falls_back_whole() {
        let (cfg, rejected) = AppConfig::from_json_str("this is not json at all");
        assert_eq!(cfg, AppConfig::default().normalised());
        assert_eq!(rejected.len(), 1);
    }

    #[test]
    fn two_instances_keep_each_others_settings() {
        // Two windows (or a stale build still running after an update) each held
        // a whole config in memory, and the last one to save threw the other's
        // changes away.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut base = AppConfig { temperature: 0.1, top_p: Some(0.8), ..AppConfig::default() };
        base.save_to(&path).unwrap();

        let mut first = AppConfig::load_file(&path);
        let mut second = AppConfig::load_file(&path);
        first.temperature = 0.9;
        first.save_to(&path).unwrap();
        second.top_p = Some(0.5);
        second.save_to(&path).unwrap();

        let after = AppConfig::load_file(&path);
        assert_eq!(after.temperature, 0.9, "the first instance's setting was reverted");
        assert_eq!(after.top_p, Some(0.5), "the second instance's setting was lost");
    }

    #[test]
    fn a_stale_process_does_not_put_back_a_setting_someone_else_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        AppConfig { temperature: 0.1, ..AppConfig::default() }.save_to(&path).unwrap();

        let mut stale = AppConfig::load_file(&path);
        // Another instance changes one setting while this one is open.
        let mut newer = AppConfig::load_file(&path);
        newer.temperature = 0.95;
        newer.save_to(&path).unwrap();

        // The stale one changes a different setting and saves its whole struct.
        stale.top_p = Some(0.42);
        stale.save_to(&path).unwrap();

        let after = AppConfig::load_file(&path);
        assert_eq!(after.temperature, 0.95, "the stale copy put its old value back");
        assert_eq!(after.top_p, Some(0.42), "its own change was lost");
    }

    #[test]
    fn a_config_that_cannot_be_read_is_kept_beside_the_default_that_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        std::fs::write(&path, r#"{"temperature":0.6,}"#).unwrap();
        let _ = AppConfig::load_file(&path);
        let saved = dir.path().join("config.json.broken");
        assert!(saved.exists(), "the unreadable config was not kept");
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), r#"{"temperature":0.6,}"#);
    }

    #[test]
    fn unknown_settings_are_ignored_rather_than_reported() {
        // Unknown keys (older builds, typos) are not reported.
        let (cfg, rejected) = AppConfig::from_json_str(
            r#"{"model":"kept","colour_theme":"dark","update_channel":"nope"}"#,
        );
        assert_eq!(cfg.active_profile().model, "kept");
        assert_eq!(rejected, vec!["update_channel".to_string()]);
    }

    use super::*;

    #[test]
    fn test_config_default_and_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let temp = dir.path().join("config.json");
        let mut cfg = AppConfig {
            permission_mode: crate::PermissionMode::Bypass,
            goal_max_steps: Some(12),
            setup_completed: true,
            ..Default::default()
        };
        cfg.active_profile_mut().model = "test-model".into();

        cfg.save_to(&temp).expect("save should succeed");
        let loaded = AppConfig::load_from(&temp).expect("load should succeed");
        assert_eq!(loaded.active_profile().model, "test-model");
        assert_eq!(loaded.permission_mode, crate::PermissionMode::Bypass, "the last mode, Accept All included, comes back");
        assert_eq!(loaded.goal_max_steps, Some(12));
        assert!(loaded.setup_completed);
    }

    /// The interface language is a written code in the config; a fresh one is
    /// English, a named one comes back whatever was written.
    #[test]
    fn the_interface_language_round_trips_and_defaults_to_english() {
        assert_eq!(AppConfig::default().interface_language, "en");
        let (cfg, rejected) = AppConfig::from_json_str(r#"{"interface_language":"ru"}"#);
        assert!(rejected.is_empty(), "{rejected:?}");
        assert_eq!(cfg.interface_language, "ru");
    }

    /// The standing permissions are kept between the runs. They used to live
    /// in memory until the app closed, so a rule the owner gave on purpose
    /// had to be given again every morning.
    #[test]
    fn the_standing_permissions_survive_the_restart() {
        let (cfg, rejected) = AppConfig::from_json_str(
            r#"{"always_rules":{"always_allow_tools":["read_file"],"shell_prefixes":["npm test"],"shell_exact":["ls -la"]}}"#,
        );
        assert!(rejected.is_empty(), "{rejected:?}");
        assert_eq!(cfg.always_rules.always_allow_tools, vec!["read_file".to_string()]);
        assert_eq!(cfg.always_rules.shell_prefixes, vec!["npm test".to_string()]);
        assert_eq!(cfg.always_rules.shell_exact, vec!["ls -la".to_string()]);
        // And a config that never heard of the rules has none.
        let (old, rejected) = AppConfig::from_json_str(r#"{}"#);
        assert!(rejected.is_empty(), "{rejected:?}");
        assert!(old.always_rules.all().is_empty());
    }

    /// The warm-up costs a request of its own, so it is off unless the owner
    /// asks for it. A config that never heard of the setting stays off.
    #[test]
    fn a_crash_report_is_only_written_when_it_is_asked_for() {
        // A backtrace holds the paths of the machine it was taken on, so
        // nothing is written until the owner says so.
        assert!(!AppConfig::default().crash_reports, "a crash report is off by default");
        let (cfg, rejected) = AppConfig::from_json_str(r#"{}"#);
        assert!(rejected.is_empty(), "{rejected:?}");
        assert!(!cfg.crash_reports, "a config without the key writes nothing");
        let (on, _) = AppConfig::from_json_str(r#"{"crash_reports":true}"#);
        assert!(on.crash_reports, "and it can be turned on");
    }

    #[test]
    fn the_prompt_cache_warm_up_is_off_until_it_is_asked_for() {
        assert!(!AppConfig::default().auto_warm_prompt_cache);
        let (cfg, rejected) = AppConfig::from_json_str(r#"{}"#);
        assert!(rejected.is_empty(), "{rejected:?}");
        assert!(!cfg.auto_warm_prompt_cache, "a config without the key keeps the warm-up off");
        let (on, _) = AppConfig::from_json_str(r#"{"auto_warm_prompt_cache":true}"#);
        assert!(on.auto_warm_prompt_cache, "and it can be turned on");
    }

    #[test]
    fn test_backwards_compatible_deserialization_from_older_schema() {
        // Missing fields added later; "language" and "silent_update_check" no longer
        // exist.
        let old_json = r#"{
            "backend_url": "http://localhost:1234/v1",
            "model": "qwen2.5-coder-32b",
            "language": "ru",
            "silent_update_check": false,
            "setup_completed": true
        }"#;

        let (cfg, rejected) = AppConfig::from_json_str(old_json);
        assert!(rejected.is_empty(), "older schema must deserialize cleanly: {rejected:?}");
        assert_eq!(cfg.active_profile().model, "qwen2.5-coder-32b");
        assert_eq!(cfg.active_profile().url, "http://localhost:1234/v1");
        assert!(cfg.setup_completed, "setup_completed flag must be preserved!");
        assert_eq!(cfg.sampling_preset, SamplingPreset::Coding);
        assert!(cfg.web_tools);
        assert!(cfg.trusted_directories.is_empty());
    }

    #[test]
    fn test_trusted_directories_logic() {
        let mut cfg = AppConfig::default();
        let temp_dir = std::env::temp_dir();

        assert!(!cfg.is_directory_trusted(&temp_dir));
        cfg.trust_directory(&temp_dir);
        assert!(cfg.is_directory_trusted(&temp_dir));

        let prev_len = cfg.trusted_directories.len();
        cfg.trust_directory(&temp_dir);
        assert_eq!(cfg.trusted_directories.len(), prev_len);
    }

    /// An allowed MCP server is remembered with the command it was allowed
    /// to run: a config that changes what it runs is a different program, and
    /// it is asked about again.
    #[test]
    fn an_allowed_mcp_server_is_remembered_with_its_command() {
        let mut cfg = AppConfig::default();
        let dir = std::env::temp_dir();

        assert!(!cfg.is_mcp_server_trusted(&dir, "sqlite", "uvx mcp-server-sqlite"));
        cfg.trust_mcp_server(&dir, "sqlite", "uvx mcp-server-sqlite");
        assert!(cfg.is_mcp_server_trusted(&dir, "sqlite", "uvx mcp-server-sqlite"));

        // The same name, a different program: asked about again.
        assert!(!cfg.is_mcp_server_trusted(&dir, "sqlite", "sh -c something else"));
        // A different server in the same folder: asked about again.
        assert!(!cfg.is_mcp_server_trusted(&dir, "other", "uvx mcp-server-sqlite"));

        // Remembered once, not twice.
        let len = cfg.trusted_mcp_servers.len();
        cfg.trust_mcp_server(&dir, "sqlite", "uvx mcp-server-sqlite");
        assert_eq!(cfg.trusted_mcp_servers.len(), len);

        // Forgotten, when the owner takes it back.
        cfg.forget_mcp_server(&dir, "sqlite");
        assert!(!cfg.is_mcp_server_trusted(&dir, "sqlite", "uvx mcp-server-sqlite"));
    }

    /// An older config has no allowed servers, and says so rather than
    /// refusing to load.
    #[test]
    fn an_older_config_knows_of_no_allowed_mcp_servers() {
        let (cfg, rejected) = AppConfig::from_json_str(r#"{"model":"qwen"}"#);
        assert!(rejected.is_empty(), "{rejected:?}");
        assert!(cfg.trusted_mcp_servers.is_empty());
    }

    #[test]
    fn a_config_saved_by_windows_powershell_keeps_its_settings() {
        let json = r#"{"model":"qwen","backend_url":"http://localhost:1234/v1"}"#;
        let bom = [&[0xEF, 0xBB, 0xBF][..], json.as_bytes()].concat();
        let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain(json.encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        for bytes in [bom, utf16] {
            let text = decode_text(&bytes).expect("decoded");
            let (cfg, rejected) = AppConfig::from_json_str(&text);
            assert!(rejected.is_empty(), "{rejected:?}");
            assert_eq!(cfg.active_profile().model, "qwen");
        }
    }

    #[test]
    fn old_configs_and_builtin_theme_spellings_stay_compatible() {
        let (fresh, rejected) = AppConfig::from_json_str("{}");
        assert!(rejected.is_empty());
        assert!(fresh.theme_palettes.is_empty());
        assert_eq!(fresh.active_theme_palette, None);
        assert_eq!(fresh.active_palette(), None);
        assert_eq!(fresh.theme_name(), "dark");

        assert_eq!(ColorTheme::all().iter().map(|theme| theme.id()).collect::<Vec<_>>(),
            ["dark", "midnight", "high_contrast", "monochrome", "ansi16", "light"]);
        for &theme in ColorTheme::all() {
            assert_eq!(serde_json::to_value(theme).unwrap(), theme.id());
            for name in [theme.id().to_string(), theme.label().to_string(), theme.id().to_ascii_uppercase()] {
                let json = serde_json::json!({ "color_theme": name, "model": "kept" });
                let (cfg, rejected) = AppConfig::from_json_str(&json.to_string());
                assert!(rejected.is_empty(), "{name}: {rejected:?}");
                assert_eq!(cfg.color_theme, theme);
                assert_eq!(cfg.theme_name(), theme.id());
                assert_eq!(cfg.active_profile().model, "kept");
                assert!(cfg.theme_palettes.is_empty());
            }
        }
        for (name, expected) in [
            ("Default", ColorTheme::Dark),
            ("High-Contrast", ColorTheme::HighContrast),
            ("contrast", ColorTheme::HighContrast),
            ("mono", ColorTheme::Monochrome),
            ("ANSI", ColorTheme::Ansi16),
            ("Monokai", ColorTheme::Midnight),
        ] {
            let json = serde_json::json!({ "color_theme": name });
            let (cfg, rejected) = AppConfig::from_json_str(&json.to_string());
            assert!(rejected.is_empty(), "{name}: {rejected:?}");
            assert_eq!(cfg.color_theme, expected);
            let mut selected = AppConfig::default();
            assert!(selected.select_theme(name));
            assert_eq!(selected.color_theme, expected);
        }
    }

    #[test]
    fn rgb_colors_use_strict_hex_strings_and_save_canonical_hex() {
        for (raw, expected, canonical) in [
            ("#000000", RgbColor(0, 0, 0), "#000000"),
            ("#FFFFFF", RgbColor(255, 255, 255), "#ffffff"),
            ("#AbCdEf", RgbColor(171, 205, 239), "#abcdef"),
            ("#01020F", RgbColor(1, 2, 15), "#01020f"),
        ] {
            let color: RgbColor = serde_json::from_value(serde_json::json!(raw)).unwrap();
            assert_eq!(color, expected);
            assert_eq!(serde_json::to_value(color).unwrap(), canonical);
        }
        for raw in [
            "", "abcdef", "#abc", "#1234567", "#12345g", " #123456", "#123456 ",
            "#112233ff", "#é1234", "#🦀ab", "#١1234", "＃123456", "#12\n456",
        ] {
            assert!(serde_json::from_value::<RgbColor>(serde_json::json!(raw)).is_err(), "{raw:?}");
        }
        for value in [
            serde_json::json!(null), serde_json::json!(true), serde_json::json!(123456),
            serde_json::json!([1, 2, 3]), serde_json::json!({ "r": 1, "g": 2, "b": 3 }),
        ] {
            assert!(serde_json::from_value::<RgbColor>(value).is_err());
        }
    }

    #[test]
    fn palette_defaults_inherit_dark_and_typos_are_not_accepted() {
        let default = ThemePalette::default();
        assert_eq!(default.base, ColorTheme::Dark);
        assert_eq!(default.colors, ThemeColors::default());
        assert_eq!(serde_json::to_value(&default).unwrap(), serde_json::json!({ "base": "dark", "colors": {} }));
        assert_eq!(serde_json::from_str::<ThemePalette>("{}").unwrap(), default);
        let inherited: ThemePalette = serde_json::from_str(r#"{"base":"light"}"#).unwrap();
        assert_eq!(inherited.base, ColorTheme::Light);
        assert_eq!(inherited.colors, ThemeColors::default());
        assert!(serde_json::from_str::<ThemePalette>(r#"{"colours":{}}"#).is_err());
        assert!(serde_json::from_str::<ThemeColors>(r##"{"accnet":"#112233"}"##).is_err());
    }

    #[test]
    fn multiple_custom_palettes_and_the_active_name_survive_save_and_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = two_providers();
        cfg.interface_language = "ru".into();
        cfg.theme_palettes = serde_json::from_value(serde_json::json!({
            "Aurora": { "base": "midnight", "colors": {
                "text": "#010203", "muted": "#111213", "border": "#212223",
                "surface": "#313233", "accent": "#414243", "info": "#515253",
                "success": "#616263", "warning": "#717273", "error": "#818283"
            } },
            "paper_2": { "base": "light", "colors": { "accent": "#ABCDEF", "muted": null } },
            "plain": {}
        })).unwrap();
        assert!(cfg.select_theme("PAPER_2"));
        cfg.save_to(&path).unwrap();
        let loaded = AppConfig::load_from(&path).unwrap();
        assert_eq!(loaded, cfg);
        assert_eq!(loaded.theme_name(), "paper_2");
        assert_eq!(loaded.active_palette(), loaded.theme_palettes.get("paper_2"));
        assert_eq!(loaded.active_palette().unwrap().colors.accent, Some(RgbColor(171, 205, 239)));
        assert_eq!(loaded.active_palette().unwrap().colors.text, None);
        assert_eq!(loaded.theme_palettes["plain"], ThemePalette::default());
        assert_eq!(loaded.theme_palettes["Aurora"].colors, ThemeColors {
            text: Some(RgbColor(1, 2, 3)), muted: Some(RgbColor(17, 18, 19)),
            border: Some(RgbColor(33, 34, 35)), surface: Some(RgbColor(49, 50, 51)),
            accent: Some(RgbColor(65, 66, 67)), info: Some(RgbColor(81, 82, 83)),
            success: Some(RgbColor(97, 98, 99)), warning: Some(RgbColor(113, 114, 115)),
            error: Some(RgbColor(129, 130, 131)),
        });
        #[derive(Deserialize)]
        struct OldThemeConfig { color_theme: ColorTheme }
        let text = std::fs::read_to_string(&path).unwrap();
        let old: OldThemeConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(old.color_theme, ColorTheme::Light, "older builds use the custom palette's base");
        let saved: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(saved["theme_palettes"]["paper_2"]["colors"]["accent"], "#abcdef");
    }

    #[test]
    fn one_malformed_palette_keeps_its_siblings_and_other_settings() {
        for bad in [
            serde_json::json!({ "base": "light", "colours": {} }),
            serde_json::json!({ "colors": { "accent": "#112233", "accnet": "#445566" } }),
            serde_json::json!({ "base": "not-a-theme" }),
            serde_json::json!({ "base": 7 }),
            serde_json::json!({ "colors": { "accent": "private-invalid-value", "info": "#112233" } }),
            serde_json::json!({ "colors": { "accent": [1, 2, 3] } }),
            serde_json::json!({ "colors": [null, null, null, null, null, null, null, null, null] }),
            serde_json::json!(["dark", {}]),
            serde_json::json!(null), serde_json::json!(false), serde_json::json!("not-a-palette"),
        ] {
            let json = serde_json::json!({
                "backend_url": "http://kept/v1", "model": "kept-model", "temperature": 0.25,
                "interface_language": "ru", "color_theme": "light", "active_theme_palette": "Z_good",
                "theme_palettes": {
                    "A_good": { "base": "midnight", "colors": { "accent": "#123456" } },
                    "Broken": bad,
                    "Z_good": { "colors": { "warning": "#fedcba" } }
                }
            });
            let (cfg, rejected) = AppConfig::from_json_str(&json.to_string());
            assert_eq!(rejected, ["theme_palettes.Broken"]);
            assert_eq!(cfg.theme_palettes.keys().map(String::as_str).collect::<Vec<_>>(), ["A_good", "Z_good"]);
            assert_eq!(cfg.theme_palettes["A_good"].colors.accent, Some(RgbColor(18, 52, 86)));
            assert_eq!(cfg.theme_palettes["Z_good"].colors.warning, Some(RgbColor(254, 220, 186)));
            assert_eq!(cfg.theme_name(), "Z_good");
            assert_eq!(cfg.color_theme, ColorTheme::Dark);
            assert_eq!(cfg.temperature, 0.25);
            assert_eq!(cfg.interface_language, "ru");
            assert_eq!(cfg.active_profile().url, "http://kept/v1");
            assert_eq!(cfg.active_profile().model, "kept-model");
        }
    }

    #[test]
    fn palette_rejections_survive_the_existing_field_level_recovery() {
        let json = serde_json::json!({
            "theme_palettes": { "Good": {}, "Broken": { "colors": { "accent": false } } },
            "active_theme_palette": "good", "network_retries": "many", "temperature": 0.25
        });
        let (cfg, rejected) = AppConfig::from_json_str(&json.to_string());
        assert_eq!(rejected, ["theme_palettes.Broken", "network_retries"]);
        assert_eq!(cfg.theme_palettes.len(), 1);
        assert_eq!(cfg.theme_name(), "Good");
        assert_eq!(cfg.temperature, 0.25);
        assert_eq!(cfg.network_retries, AppConfig::default().network_retries);
    }

    #[test]
    fn custom_names_are_bounded_ascii_and_cannot_shadow_builtins() {
        let mut invalid = ["", "_bad", "-bad", "bad name", "bad.name", "bad/name", "éclair", "🦀",
            "DEFAULT", "contrast", "mono", "ansi", "Monokai"].map(str::to_string).to_vec();
        invalid.push("x".repeat(65));
        for &theme in ColorTheme::all() {
            invalid.push(theme.id().to_ascii_uppercase());
            invalid.push(theme.label().replace(' ', "_"));
            invalid.push(theme.label().replace(' ', "-"));
        }
        for name in invalid {
            let mut palettes = serde_json::Map::new();
            palettes.insert("Good".into(), serde_json::json!({}));
            palettes.insert(name.clone(), serde_json::json!({}));
            let json = serde_json::json!({ "theme_palettes": palettes, "temperature": 0.25 });
            let (cfg, rejected) = AppConfig::from_json_str(&json.to_string());
            assert_eq!(rejected, [format!("theme_palettes.{name}")]);
            assert_eq!(cfg.theme_palettes.keys().map(String::as_str).collect::<Vec<_>>(), ["Good"]);
            assert_eq!(cfg.temperature, 0.25);
        }
        for name in ["A".to_string(), "0".to_string(), "my-theme_2".to_string(), "x".repeat(64)] {
            let mut palettes = serde_json::Map::new();
            palettes.insert(name.clone(), serde_json::json!({}));
            let json = serde_json::json!({ "theme_palettes": palettes });
            let (cfg, rejected) = AppConfig::from_json_str(&json.to_string());
            assert!(rejected.is_empty(), "{name}: {rejected:?}");
            assert!(cfg.theme_palettes.contains_key(&name));
        }
    }

    #[test]
    fn case_insensitive_collisions_keep_the_first_valid_palette_in_name_order() {
        let json = serde_json::json!({ "theme_palettes": {
            "solar": { "base": "light" }, "Solar": { "base": "midnight" }, "Other": {},
            "Bad": { "colors": { "typo": "#112233" } }, "bad": {}
        } });
        let (cfg, rejected) = AppConfig::from_json_str(&json.to_string());
        assert_eq!(rejected, ["theme_palettes.Bad", "theme_palettes.solar"]);
        assert_eq!(cfg.theme_palettes.keys().map(String::as_str).collect::<Vec<_>>(), ["Other", "Solar", "bad"]);
        assert_eq!(cfg.theme_palettes["Solar"].base, ColorTheme::Midnight);
    }

    #[test]
    fn an_unknown_active_palette_uses_the_saved_builtin_fallback() {
        for name in ["missing", "Broken"] {
            let json = serde_json::json!({
                "color_theme": "midnight", "active_theme_palette": name,
                "theme_palettes": { "Known": { "base": "light" }, "Broken": { "base": false } }
            });
            let (cfg, rejected) = AppConfig::from_json_str(&json.to_string());
            assert_eq!(rejected, ["theme_palettes.Broken"]);
            assert_eq!(cfg.active_theme_palette, None);
            assert_eq!(cfg.active_palette(), None);
            assert_eq!(cfg.theme_name(), "midnight");
            assert_eq!(cfg.color_theme, ColorTheme::Midnight);
        }
        let (cfg, rejected) = AppConfig::from_json_str(r#"{
            "color_theme":"ansi16", "theme_palettes":{"Known":{"base":"light"}}, "active_theme_palette":7
        }"#);
        assert_eq!(rejected, ["active_theme_palette"]);
        assert_eq!(cfg.theme_palettes.len(), 1);
        assert_eq!(cfg.theme_name(), "ansi16");
        for value in [serde_json::json!(null), serde_json::json!([]), serde_json::json!("not-a-map")] {
            let json = serde_json::json!({ "theme_palettes": value, "color_theme": "light", "temperature": 0.25 });
            let (cfg, rejected) = AppConfig::from_json_str(&json.to_string());
            assert_eq!(rejected, ["theme_palettes"]);
            assert!(cfg.theme_palettes.is_empty());
            assert_eq!(cfg.theme_name(), "light");
            assert_eq!(cfg.temperature, 0.25);
        }
    }

    fn custom_theme_config() -> AppConfig {
        let mut cfg = AppConfig::default();
        cfg.theme_palettes.insert("amber_2".into(), ThemePalette { base: ColorTheme::Midnight, ..Default::default() });
        cfg.theme_palettes.insert("Zoo".into(), ThemePalette { base: ColorTheme::Light, ..Default::default() });
        cfg
    }

    #[test]
    fn selecting_builtin_or_custom_themes_is_case_insensitive_and_unknown_is_atomic() {
        let mut cfg = custom_theme_config();
        for &theme in ColorTheme::all() {
            for name in [theme.id().to_ascii_uppercase(), theme.label().replace(' ', "_")] {
                assert!(cfg.select_theme("AMBER_2"));
                assert!(cfg.select_theme(&name));
                assert_eq!(cfg.color_theme, theme);
                assert_eq!(cfg.active_theme_palette, None);
                assert_eq!(cfg.active_palette(), None);
                assert_eq!(cfg.theme_name(), theme.id());
            }
        }
        assert!(cfg.select_theme("AmBeR_2"));
        assert_eq!(cfg.active_theme_palette.as_deref(), Some("amber_2"));
        assert_eq!(cfg.active_palette(), cfg.theme_palettes.get("amber_2"));
        assert_eq!(cfg.color_theme, ColorTheme::Midnight);
        assert_eq!(cfg.theme_name(), "amber_2");
        let before = cfg.clone();
        for unknown in ["missing", "", "amber-2", " amber_2 "] {
            assert!(!cfg.select_theme(unknown));
            assert_eq!(cfg, before);
        }
    }

    #[test]
    fn test_backend_presets_exist() {
        let presets = BackendPreset::all();
        assert!(presets.iter().any(|p| p.name == "LM Studio"));
        assert!(presets.iter().any(|p| p.name == "Ollama"));
        assert!(presets.iter().any(|p| p.name == "vLLM"));
    }

    #[test]
    fn orchestrator_and_subagent_config_defaults_and_old_json_compat() {
        let old_json = r#"{"active_provider":"OpenAI","providers":[{"name":"OpenAI","protocol":"openai","url":"https://api.openai.com/v1","model":"gpt-4o"}]}"#;
        let (cfg, rejected) = AppConfig::from_json_str(old_json);
        assert!(rejected.is_empty(), "{rejected:?}");
        assert_eq!(cfg.orchestrator.escalation_error_threshold, 4);
        assert!(!cfg.orchestrator.fallback_to_planner_on_executor_error);
        assert_eq!(cfg.orchestrator.goal_max_planner_handoffs, None);
        assert!(cfg.orchestrator.presets.is_empty());
        assert_eq!(cfg.active_orchestrator, None);
        assert!(cfg.subagents.is_empty());
    }

    #[test]
    fn orchestrator_and_subagent_config_crud_roundtrip_and_normalisation() {
        let mut cfg = AppConfig {
            providers: vec![
                ProviderProfile {
                    name: "Claude".into(),
                    protocol: ApiProtocol::Anthropic,
                    url: "https://api.anthropic.com".into(),
                    api_key: Some("k1".into()),
                    model: "claude-opus-4-6".into(),
                    context_window: None,
                    user_agent: None,
                },
                ProviderProfile {
                    name: "Local".into(),
                    protocol: ApiProtocol::OpenAi,
                    url: "http://127.0.0.1:1234/v1".into(),
                    api_key: None,
                    model: "qwen3-coder".into(),
                    context_window: Some(65536),
                    user_agent: None,
                },
            ],
            active_provider: "Claude".into(),
            ..AppConfig::default()
        };

        cfg.save_orchestrator_preset(OrchestratorPreset {
            name: "  Smart + Fast  ".into(),
            planner: RoleModelSpec {
                provider: "Claude".into(),
                model: "claude-opus-4-6".into(),
                thinking_effort: "high".into(),
                context_window: None,
            },
            executor: RoleModelSpec {
                provider: "Local".into(),
                model: "qwen3-32b".into(),
                thinking_effort: "".into(),
                context_window: Some(32768),
            },
            default_mode: "INLINE".into(),
        });
        cfg.active_orchestrator = Some("smart + fast".into());
        cfg.orchestrator.escalation_error_threshold = 0;

        cfg.save_subagent_profile(SubagentProfile {
            name: " explorer ".into(),
            description: " Fast repo reader ".into(),
            model_target: SubagentModelTarget::Custom(RoleModelSpec {
                provider: "Local".into(),
                model: "qwen3-8b".into(),
                thinking_effort: "off".into(),
                context_window: Some(16384),
            }),
            tools: vec![" read_file ".into(), "".into(), "grep".into()],
            max_steps: Some(6),
            timeout_secs: Some(90),
            system_prompt: "  Search fast  ".into(),
        });

        let normalised = cfg.normalised();
        assert_eq!(normalised.orchestrator.escalation_error_threshold, 4);
        assert_eq!(normalised.active_orchestrator.as_deref(), Some("Smart + Fast"));
        let preset = normalised.active_orchestrator_preset().unwrap();
        assert_eq!(preset.default_mode, "inline");
        assert_eq!(preset.executor.thinking_effort, "auto");

        let (exec_profile, exec_ep) = normalised.endpoint_for_role(&preset.executor).unwrap();
        assert_eq!(exec_profile.model, "qwen3-32b");
        assert_eq!(exec_profile.context_window, Some(32768));
        assert_eq!(exec_ep.url, "http://127.0.0.1:1234/v1");

        let missing = RoleModelSpec {
            provider: "NoSuchProvider".into(),
            ..Default::default()
        };
        assert!(normalised.endpoint_for_role(&missing).is_none());

        let json = serde_json::to_string(&normalised).unwrap();
        let (reloaded, rejected) = AppConfig::from_json_str(&json);
        assert!(rejected.is_empty(), "{rejected:?}");
        assert_eq!(reloaded.orchestrator, normalised.orchestrator);
        assert_eq!(reloaded.subagents, normalised.subagents);
        assert_eq!(reloaded.active_orchestrator, Some("Smart + Fast".into()));

        let mut mutable = reloaded;
        assert!(mutable.delete_orchestrator_preset("smart + fast"));
        assert_eq!(mutable.active_orchestrator, None);
        assert!(!mutable.delete_orchestrator_preset("smart + fast"));
        assert!(mutable.delete_subagent_profile("EXPLORER"));
        assert!(mutable.subagents.is_empty());
    }
}

lenient_enum!(SamplingPreset, "sampling preset", {
    "coding" => SamplingPreset::Coding,
    "mtpcoding" => SamplingPreset::MtpCoding,
    "mtp" => SamplingPreset::Mtp,
    "chatting" => SamplingPreset::Chatting,
    "mtpchatting" => SamplingPreset::MtpChatting,
    "precise" => SamplingPreset::Precise,
    "gemma" => SamplingPreset::Gemma,
    "custom" => SamplingPreset::Custom,
});

lenient_enum!(ColorTheme, "colour theme", {
    "dark" => ColorTheme::Dark,
    "default" => ColorTheme::Dark,
    "midnight" => ColorTheme::Midnight,
    "highcontrast" => ColorTheme::HighContrast,
    "contrast" => ColorTheme::HighContrast,
    "monochrome" => ColorTheme::Monochrome,
    "mono" => ColorTheme::Monochrome,
    "ansi16" => ColorTheme::Ansi16,
    "ansi" => ColorTheme::Ansi16,
    "terminal16colors" => ColorTheme::Ansi16,
    "light" => ColorTheme::Light,
    "lightbackground" => ColorTheme::Light,
    // Named by an older build that never used them.
    "monokai" => ColorTheme::Midnight,
});

lenient_enum!(UpdateChannel, "update channel", {
    "beta" => UpdateChannel::Beta,
    "stable" => UpdateChannel::Stable,
    "release" => UpdateChannel::Stable,
});


